//! Recordings and films. Each is a file and a stretch of time in it, and
//! nothing is read until somebody asks what it holds.

use super::temp::{self, Temp};
use super::{stills, Seen, Word};
use crate::host::{expand, reason};
use crate::machine::{check_interrupt, Machine};
use crate::text::general;
use crate::value::Object;
use crate::{Error, Result, Value};
use sha2::{Digest, Sha256};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

pub struct Track {
    pub name: String,
    path: PathBuf,
    /// The copy on disk of a file that a provider of `Fs` answered with.
    copy: Option<Temp>,
    digest: OnceCell<Rc<str>>,
}

impl Track {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn shown_path(&self) -> Option<PathBuf> {
        self.copy.is_none().then(|| self.path.clone())
    }

    pub fn digest(&self) -> Result<Rc<str>> {
        if let Some(d) = self.digest.get() {
            return Ok(d.clone());
        }
        let broken = |e: std::io::Error| Error::new(format!("could not read {}: {}", self.name, reason(&e)), 0);
        let mut file = std::fs::File::open(&self.path).map_err(broken)?;
        let (mut hash, mut chunk) = (Sha256::new(), vec![0; 1 << 20]);
        loop {
            check_interrupt()?;
            match file.read(&mut chunk).map_err(broken)? {
                0 => break,
                n => hash.update(&chunk[..n]),
            }
        }
        Ok(self.digest.get_or_init(|| format!("{:x}", hash.finalize()).into()).clone())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Audio,
    Video,
}

/// A recording, a film, or a stretch of one.
#[derive(Clone)]
pub struct Timed {
    pub what: What,
    pub of: Rc<Track>,
    /// Seconds from the start of the file.
    pub start: f64,
    /// None is the end of the file, which is not looked up before it matters.
    pub end: Option<f64>,
    pub seen: Option<Rc<Seen>>,
}

fn open(m: &mut Machine, a: &[Value], what: What) -> Result<Value> {
    let path = a[0].as_str()?;
    let kind = if what == What::Audio { "audio" } else { "video" };
    if !m.world("Fs", "exists", a)?.as_bool()? {
        return err(format!("no such {kind} file: {path}"));
    }
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let at = expand(path);
    let (path, copy) = if m.provides("Fs") {
        let bytes: Vec<u8> = m.world("Fs", "read_bytes", a)?.to_nums()?.into_iter().map(|b| b as u8).collect();
        let ending = at.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let copy = Temp::holding(&bytes, &ending)?;
        (copy.path().to_path_buf(), Some(copy))
    } else {
        // The program may move to another folder before it looks.
        (std::path::absolute(&at).unwrap_or(at), None)
    };
    let of = Rc::new(Track { name, path, copy, digest: OnceCell::new() });
    Ok(Value::object(Timed { what, of, start: 0.0, end: None, seen: None }))
}

pub fn audio(m: &mut Machine, a: &[Value]) -> Result<Value> {
    open(m, a, What::Audio)
}

pub fn video(m: &mut Machine, a: &[Value]) -> Result<Value> {
    open(m, a, What::Video)
}

impl Timed {
    /// A stretch of this one, counted from where this one starts. A stretch of
    /// a clip drops the label and the score, because neither was claimed about
    /// the smaller range.
    pub fn slice(&self, start: f64, stop: Option<f64>) -> Result<Timed> {
        if !(start >= 0.0) || stop.is_some_and(|s| !(s > start)) {
            return err("a media slice needs a valid time range");
        }
        let from = self.start + start;
        let to = stop.map_or(self.end, |s| Some(self.start + s));
        if self.end.is_some_and(|end| from >= end || to.is_none_or(|to| to > end)) {
            return err("a media slice must stay inside its parent");
        }
        Ok(Timed { start: from, end: to, seen: None, ..self.clone() })
    }

    pub fn is_whole(&self) -> bool {
        self.start == 0.0 && self.end.is_none()
    }

    /// The same stretch as a recording.
    pub fn heard(&self) -> Timed {
        Timed { what: What::Audio, seen: None, ..self.clone() }
    }

    /// How long it runs, in seconds.
    pub fn duration(&self) -> Result<f64> {
        let mut ask = Command::new("ffprobe");
        ask.args(["-v", "error", "-show_entries", "format=duration", "-of", "json"]).arg(self.of.path());
        let said = run(ask, "ffprobe")?;
        let whole = serde_json::from_slice::<serde_json::Value>(&said)
            .ok()
            .and_then(|j| j["format"]["duration"].as_str()?.parse::<f64>().ok());
        let Some(whole) = whole else { return err(format!("ffprobe found no length in {}", self.of.name)) };
        Ok((self.end.map_or(whole, |end| end.min(whole)) - self.start).max(0.0))
    }

    /// The stretch as a file of sound, for a model that takes whole files.
    pub fn cut(&self) -> Result<Temp> {
        let out = Temp::empty(".wav");
        let mut make = ffmpeg();
        make.arg("-i").arg(self.of.path()).args(["-ss", &self.start.to_string()]);
        if let Some(end) = self.end {
            make.args(["-t", &general(end - self.start, 15)]);
        }
        make.arg("-vn").arg(out.path());
        run(make, "ffmpeg")?;
        Ok(out)
    }

    /// One picture for every `step` seconds.
    pub fn frames(&self, step: f64) -> Result<Vec<Value>> {
        type Kept = (Rc<str>, f64, Option<f64>, f64, Vec<Value>);
        thread_local! {
            static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(vec![]) };
        }
        /// A program asks one film several questions. The pictures stay on
        /// disk, so what is kept is small.
        const FILMS: usize = 4;
        if !(step > 0.0) {
            return err("frames wants a positive frame interval");
        }
        let digest = self.of.digest()?;
        let same = |k: &&Kept| k.0 == digest && (k.1, k.2, k.3) == (self.start, self.end, step);
        if let Some(frames) = KEPT.with_borrow(|k| k.iter().find(same).map(|k| k.4.clone())) {
            return Ok(frames);
        }
        let folder = temp::path("");
        let broken = |e: std::io::Error| Error::new(format!("cannot write {}: {}", folder.display(), reason(&e)), 0);
        std::fs::create_dir(&folder).map_err(broken)?;
        let mut make = ffmpeg();
        make.args(["-ss", &self.start.to_string()]).arg("-i").arg(self.of.path());
        if let Some(end) = self.end {
            make.args(["-to", &(end - self.start).to_string()]);
        }
        make.args(["-vf", &format!("fps=1/{step}")]).arg(folder.join("f%05d.png"));
        // Taken over before the outcome is looked at, so that a failure
        // deletes the folder too.
        let made = run(make, "ffmpeg");
        let frames = stills(folder);
        made?;
        let frames = frames?;
        KEPT.with_borrow_mut(|k| {
            k.truncate(FILMS - 1);
            k.insert(0, (digest, self.start, self.end, step, frames.clone()));
        });
        Ok(frames)
    }

    /// Up to `most` pictures spread over the whole of it.
    pub fn sampled(&self, most: usize) -> Result<Vec<Value>> {
        let mut frames = self.frames((self.duration()? / most as f64).max(1.0))?;
        frames.truncate(most);
        Ok(frames)
    }
}

fn ffmpeg() -> Command {
    let mut c = Command::new("ffmpeg");
    c.args(["-y", "-nostdin", "-loglevel", "error"]);
    c
}

/// Runs a tool of ffmpeg's to its end and gives what it printed. An interrupt
/// stops it.
fn run(mut command: Command, name: &str) -> Result<Vec<u8>> {
    let started = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = started.map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::new(format!("{name} is not installed"), 0).hint("brew install ffmpeg"),
        _ => Error::new(format!("could not start {name}: {}", reason(&e)), 0),
    })?;
    // Both pipes are emptied as it runs, or it would stop when one is full.
    let gather = |from: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut all = vec![];
            from.into_iter().for_each(|mut f| _ = f.read_to_end(&mut all));
            all
        })
    };
    let out = gather(child.stdout.take().map(|o| Box::new(o) as _));
    let complaint = gather(child.stderr.take().map(|o| Box::new(o) as _));
    let status = loop {
        if let Err(e) = check_interrupt() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return err(format!("lost {name}: {}", reason(&e))),
        }
    };
    let complaint = complaint.join().unwrap_or_default();
    if !status.success() {
        let said = String::from_utf8_lossy(&complaint);
        return err(format!("{name} failed: {}", said.trim().chars().take(200).collect::<String>()));
    }
    Ok(out.join().unwrap_or_default())
}

impl Object for Timed {
    fn type_name(&self) -> &str {
        match (self.what, &self.seen) {
            (What::Audio, _) => "Audio",
            (What::Video, None) => "Video",
            (What::Video, Some(_)) => "Clip",
        }
    }

    fn present(&self) -> String {
        let time = |s: f64| format!("{}s", general(s, 6));
        if let Some(seen) = &self.seen {
            let end = self.end.map(time).unwrap_or_default();
            return format!("<clip {} {} to {end}> ~ {}", seen.label, time(self.start), seen.present());
        }
        let kind = if self.what == What::Audio { "audio" } else { "video" };
        if self.is_whole() {
            return format!("<{kind} {}>", self.of.name);
        }
        format!("<{kind} {}[{}:{}]>", self.of.name, time(self.start), self.end.map(time).unwrap_or_default())
    }

    fn attr(&self, name: &str) -> Option<Value> {
        match name {
            "start" => Some(Value::Dur(self.start)),
            _ => self.seen.as_ref()?.attr(name),
        }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        let other = other.as_any().downcast_ref::<Timed>();
        let same = |o: &Timed| Rc::ptr_eq(&o.of, &self.of) || o.of.path == self.of.path;
        other.is_some_and(|o| same(o) && (o.what, o.start, o.end) == (self.what, self.start, self.end))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// What was said, and when.
pub struct Transcript {
    pub text: String,
    /// Timed from the start of the file, whatever stretch was heard.
    pub words: Vec<Word>,
    pub via: Rc<str>,
    pub of: Timed,
}

impl Transcript {
    /// Every moment the phrase begins, whatever its case and punctuation.
    pub fn find(&self, phrase: &str) -> Result<Vec<f64>> {
        let wanted: Vec<String> = phrase.split_whitespace().map(plain).collect();
        if wanted.is_empty() {
            return err("a phrase to listen for has at least one word");
        }
        let said: Vec<String> = self.words.iter().map(|w| plain(&w.word)).collect();
        let hits = said.windows(wanted.len()).enumerate().filter(|(_, w)| *w == wanted);
        Ok(hits.map(|(i, _)| self.words[i].start).collect())
    }
}

fn plain(word: &str) -> String {
    word.trim_matches(|c: char| " .,!?;:\"'".contains(c)).to_lowercase()
}

impl Object for Transcript {
    fn type_name(&self) -> &str {
        "Transcript"
    }

    fn present(&self) -> String {
        let shown = if self.text.chars().count() > 80 {
            self.text.chars().take(77).collect::<String>() + "..."
        } else {
            self.text.clone()
        };
        format!("<transcript \"{shown}\" ({} words)>", self.words.len())
    }

    fn attr(&self, name: &str) -> Option<Value> {
        (name == "start").then_some(Value::Dur(self.of.start))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
