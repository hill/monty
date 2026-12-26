//! A child `monty` that answers a JSON line with a JSON line, and a way to
//! stop it whatever it is doing.

use crate::mentat::lines::{self, Line};
use serde_json::Value;
use std::io::{BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long one that was asked to stop has to say so.
const GRACE: Duration = Duration::from_secs(2);
/// How often a running call looks for a reason to stop.
const GLANCE: Duration = Duration::from_millis(20);
/// The longest reply, in bytes.
const LONGEST: usize = 64 << 20;

/// The process whose end is the end of a child's reason to run.
pub const OWNER: &str = "MONTY_MCP_OWNER";

pub enum Outcome {
    Reply(Value),
    /// It ran past its time and stopped when it was asked to, with this reply.
    Late(Value),
    /// It had to be killed, and what it knew went with it.
    Killed,
    /// It ended by itself.
    Died(String),
    Cancelled,
}

pub struct Job {
    pub request: Value,
    pub limit: Duration,
    pub cancelled: Arc<AtomicBool>,
    pub done: Box<dyn FnOnce(Outcome) + Send>,
}

/// Runs its jobs one after another, in the order they were sent. The child
/// starts with the first job, and dropping the worker ends it.
pub struct Worker {
    jobs: Sender<Job>,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    /// One with a `memory` is asked to stop before it is killed, since its
    /// next job rests on what it knows.
    pub fn new(arguments: &[&str], root: PathBuf, memory: bool) -> Worker {
        let (jobs, inbox) = channel::<Job>();
        let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
        let thread = thread::spawn(move || {
            let mut running: Option<Running> = None;
            for job in inbox {
                if job.cancelled.load(Ordering::Relaxed) {
                    (job.done)(Outcome::Cancelled);
                    continue;
                }
                let child = match running.take().map_or_else(|| Running::start(&arguments, &root), Ok) {
                    Ok(child) => child,
                    Err(e) => {
                        (job.done)(Outcome::Died(format!("cannot start: {}", crate::out::reason(&e))));
                        continue;
                    }
                };
                let (outcome, left) = child.answer(&job, memory);
                running = left;
                (job.done)(outcome);
            }
        });
        Worker { jobs, thread }
    }

    pub fn send(&self, job: Job) {
        if let Err(lost) = self.jobs.send(job) {
            (lost.0.done)(Outcome::Died("its thread has ended".to_string()));
        }
    }

    /// Takes no more jobs and waits for the child to end.
    pub fn close(self) {
        drop(self.jobs);
        let _ = self.thread.join();
    }
}

struct Running {
    child: Child,
    input: ChildStdin,
    /// Each line it writes. The end of these is the end of the child.
    replies: Receiver<Line>,
}

impl Running {
    fn start(arguments: &[String], root: &PathBuf) -> std::io::Result<Running> {
        let mut child = Command::new(std::env::current_exe()?)
            .args(arguments)
            .current_dir(root)
            .env(OWNER, std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Of its own, so that whatever it started stops when it does.
            .process_group(0)
            .spawn()?;
        let missing = || std::io::Error::other("a pipe to it is missing");
        let input = child.stdin.take().ok_or_else(missing)?;
        let mut output = BufReader::new(child.stdout.take().ok_or_else(missing)?);
        let (sender, replies) = channel();
        thread::spawn(move || {
            while let Ok(line) = lines::next(&mut output, LONGEST) {
                let last = matches!(line, Line::End);
                if last || sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Running { child, input, replies })
    }

    fn signal(&self, signal: i32) {
        // Safety: the group is the child's own, and it keeps its number until
        // `wait` has collected the child.
        unsafe { libc::kill(-(self.child.id() as i32), signal) };
    }

    /// Gives back the child as well, if it can take another.
    fn answer(mut self, job: &Job, memory: bool) -> (Outcome, Option<Running>) {
        // A write to one that has died fails, and the wait below says why.
        let _ = self.input.write_all((job.request.to_string() + "\n").as_bytes());
        let until = Instant::now() + job.limit;
        loop {
            match self.replies.recv_timeout(GLANCE) {
                Ok(line) => return self.heard(line, Outcome::Reply),
                Err(RecvTimeoutError::Disconnected) => return (self.died(), None),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let cancelled = job.cancelled.load(Ordering::Relaxed);
            if !cancelled && Instant::now() < until {
                continue;
            }
            let gone = if cancelled { Outcome::Cancelled } else { Outcome::Killed };
            if !memory {
                return (gone, None);
            }
            self.signal(libc::SIGINT);
            let outcome = if cancelled { |_| Outcome::Cancelled } else { Outcome::Late };
            return match self.replies.recv_timeout(GRACE) {
                Ok(line) => self.heard(line, outcome),
                Err(_) => (gone, None),
            };
        }
    }

    fn heard(self, line: Line, outcome: fn(Value) -> Outcome) -> (Outcome, Option<Running>) {
        match line {
            Line::Text(text) => match serde_json::from_slice(&text) {
                Ok(reply) => (outcome(reply), Some(self)),
                Err(_) => (Outcome::Died("it gave an answer that makes no sense".to_string()), None),
            },
            _ => (Outcome::Died(format!("its answer was longer than {} MiB", LONGEST >> 20)), None),
        }
    }

    fn died(&mut self) -> Outcome {
        Outcome::Died(match self.child.wait().map(|s| s.code()) {
            Ok(Some(status)) => format!("it ended with status {status}"),
            _ => "it crashed".to_string(),
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            self.signal(libc::SIGKILL);
            let _ = self.child.wait();
        }
    }
}

/// Ends this process when the server that started it has gone, which a
/// program in a loop would never notice.
pub fn follow_owner() {
    let Some(owner) = std::env::var(OWNER).ok().and_then(|o| o.parse::<i32>().ok()) else { return };
    thread::spawn(move || loop {
        // Safety: getppid has no preconditions, and the group is this
        // process's own, which `process_group` gave it.
        unsafe {
            if libc::getppid() != owner {
                libc::kill(0, libc::SIGKILL);
            }
        }
        thread::sleep(Duration::from_millis(500));
    });
}
