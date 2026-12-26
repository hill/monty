//! What a client can call, and how each answer reads.

use super::worker::{Job, Outcome, Worker};
use crate::doc;
use crate::guide::CARDS;
use monty_check::nearest::nearest;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// How long an entry may take unless its caller says otherwise, and the most
/// it can ask for, in seconds.
const PATIENCE: f64 = 30.0;
const MOST_PATIENCE: f64 = 600.0;
/// How long a question about a program may take.
const ANALYSIS: Duration = Duration::from_secs(60);
/// What a program's own limit leaves for its reply to arrive in.
const MARGIN: Duration = Duration::from_secs(1);
/// The most sessions at once. Each is a process.
const SESSIONS: usize = 16;
/// The most characters of output an answer carries, half from each end.
const MOST_TEXT: usize = 40_000;
/// The most stack a page of docs may use as it is parsed.
const STACK: usize = 64 << 20;

/// What a file is called when only its text was given.
const SNIPPET: &str = "snippet.mt";

const NAMES: &[&str] = &["monty_ask", "monty_check", "monty_docs", "monty_eval", "monty_reset", "monty_test"];

pub fn known(name: &str) -> bool {
    NAMES.contains(&name)
}

/// Always in the same order, so that a client can keep its copy.
pub fn list() -> Value {
    let tool = |name: &str, title: &str, description: String, properties: Value, required: &[&str], hints: Value| {
        json!({
            "name": name,
            "title": title,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            },
            "annotations": hints,
        })
    };
    let reads = json!({"readOnlyHint": true, "openWorldHint": false});
    let session = json!({"type": "string", "description": "Which session. The default is \"default\"."});
    json!([
        tool(
            "monty_ask",
            "Ask about a Monty program",
            "Answer a question about types without running anything. The request is an object such as \
             {\"ask\": \"fits\", \"path\": \"decay.mt\", \"at\": \"rate/body/0/value\"}. holes lists each ? and its address. \
             fits ranks expressions that check there. path composes calls. type-at gives the type and the names in scope. \
             surface lists a file's or a package's declarations. dependents finds uses across the project. \
             impact checks an edit before it is saved, and changed-since compares two texts. describe lists the rest. \
             source gives text that is not saved, and fill puts expressions in holes by address."
                .to_string(),
            json!({"request": {
                "type": "object",
                "description": "A Mentat request.",
                "properties": {"ask": {"type": "string"}},
                "required": ["ask"],
            }}),
            &["request"],
            reads.clone(),
        ),
        tool(
            "monty_check",
            "Check Monty code",
            "Return every mistake and every hole in a file or in source text, without running it.".to_string(),
            json!({
                "path": {"type": "string", "description": "A file in the project. Imports are found from here."},
                "source": {"type": "string", "description": "Text to check in place of the file's own."},
            }),
            &[],
            reads.clone(),
        ),
        tool(
            "monty_docs",
            "Read the Monty guide",
            "Print a card of the guide, a package's names and docs, or one name such as stats.mean. \
             With no topic, list what there is."
                .to_string(),
            json!({"topic": {"type": "string"}}),
            &[],
            reads,
        ),
        tool(
            "monty_eval",
            "Run Monty code",
            format!(
                "Run Monty code and return what it prints and its last value. Names last between calls in one session. \
                 The code runs on this machine with the user's own access to files, commands and the network. \
                 It stops after {PATIENCE} seconds unless timeout says otherwise."
            ),
            json!({
                "code": {"type": "string"},
                "session": session,
                "timeout": {
                    "type": "number",
                    "exclusiveMinimum": 0,
                    "maximum": MOST_PATIENCE,
                    "description": "Seconds the code may take.",
                },
            }),
            &["code"],
            json!({"readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true}),
        ),
        tool(
            "monty_reset",
            "Forget a Monty session",
            "Stop a session and forget its names.".to_string(),
            json!({"session": session}),
            &[],
            json!({"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false}),
        ),
        tool(
            "monty_test",
            "Run a file's tests",
            format!(
                "Run the test blocks and doc examples of a file or of source text, apart from every session. \
                 They run with the user's own access, as monty_eval does. The whole run stops after {PATIENCE} seconds \
                 unless timeout says otherwise."
            ),
            json!({
                "path": {"type": "string", "description": "A file in the project. Imports are found from here."},
                "source": {"type": "string", "description": "Text to test in place of the file's own."},
                "filter": {"type": "string", "description": "Run only the tests whose names hold this."},
                "timeout": {"type": "number", "exclusiveMinimum": 0, "maximum": MOST_PATIENCE},
            }),
            &[],
            json!({"readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true}),
        ),
    ])
}

pub struct Answer {
    text: String,
    data: Option<Value>,
    failed: bool,
}

impl Answer {
    fn told(text: impl Into<String>) -> Answer {
        Answer { text: text.into(), data: None, failed: false }
    }

    fn failed(text: impl Into<String>) -> Answer {
        Answer { text: text.into(), data: None, failed: true }
    }

    pub fn result(self) -> Value {
        let mut out = json!({"content": [{"type": "text", "text": self.text}], "isError": self.failed});
        if let Some(data) = self.data {
            out["structuredContent"] = data;
        }
        out
    }
}

/// Hears the answer, or nothing for a call that was cancelled.
pub type Done = Box<dyn FnOnce(Option<Answer>) + Send>;

pub struct Tools {
    root: PathBuf,
    analysis: Worker,
    sessions: HashMap<String, Worker>,
}

/// The arguments of a call, once each is known to be one the tool takes.
struct Given<'a>(&'a Map<String, Value>);

impl<'a> Given<'a> {
    fn new(given: &'a Map<String, Value>, takes: &[&str]) -> Result<Given<'a>, Answer> {
        match given.keys().find(|k| !takes.contains(&k.as_str())) {
            Some(other) if takes.is_empty() => Err(Answer::failed(format!("this tool takes no '{other}'"))),
            Some(other) => Err(Answer::failed(format!("this tool takes no '{other}'\n  try: {}", takes.join(", ")))),
            None => Ok(Given(given)),
        }
    }

    fn text(&self, name: &str) -> Result<Option<&'a str>, Answer> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(Answer::failed(format!("{name} must be a string"))),
        }
    }
}

/// What a call comes to, once its arguments have been read.
enum Plan {
    /// Something to say without looking further.
    Say(Answer),
    Docs(String),
    Analyse(Value, fn(Value) -> Answer),
    Run { session: String, code: String, seconds: f64 },
    Test { request: Value, seconds: f64 },
    Reset(String),
}

impl Tools {
    pub fn new(root: PathBuf) -> Tools {
        Tools { analysis: Worker::new(&["mentat"], root.clone(), false), root, sessions: HashMap::new() }
    }

    /// Starts a call. `done` may hear of it on another thread.
    pub fn call(&mut self, name: &str, given: &Map<String, Value>, cancelled: Arc<AtomicBool>, done: Done) {
        match plan(name, given).unwrap_or_else(Plan::Say) {
            Plan::Say(answer) => done(Some(answer)),
            Plan::Docs(topic) => {
                let read = move || {
                    let page = catch_unwind(AssertUnwindSafe(|| docs(&topic)));
                    let page = page.unwrap_or_else(|_| Err("monty itself failed on this page".to_string()));
                    done(Some(page.map_or_else(Answer::failed, Answer::told)));
                };
                // A thread the system cannot start leaves the call to time out
                // at the client, which is all that is left to do by then.
                let _ = std::thread::Builder::new().stack_size(STACK).spawn(read);
            }
            Plan::Analyse(request, shown) => self.analysis.send(Job {
                request,
                limit: ANALYSIS,
                cancelled,
                done: Box::new(move |outcome| {
                    done(match outcome {
                        Outcome::Cancelled => None,
                        Outcome::Reply(reply) => Some(shown(reply)),
                        Outcome::Late(_) | Outcome::Killed => {
                            Some(Answer::failed(format!("this took longer than {}s", ANALYSIS.as_secs())))
                        }
                        Outcome::Died(why) => Some(Answer::failed(format!("the analysis failed: {why}"))),
                    });
                }),
            }),
            Plan::Run { session, code, seconds } => {
                if !self.sessions.contains_key(&session) && self.sessions.len() >= SESSIONS {
                    let message = format!("{SESSIONS} sessions are open\n  try: monty_reset on one of them");
                    return done(Some(Answer::failed(message)));
                }
                let root = self.root.clone();
                let worker = self.sessions.entry(session).or_insert_with(|| Worker::new(&["session"], root, true));
                worker.send(Job {
                    request: json!({"code": code, "timeout": seconds}),
                    limit: Duration::from_secs_f64(seconds) + MARGIN,
                    cancelled,
                    done: Box::new(move |outcome| done(ran(outcome, seconds))),
                });
            }
            Plan::Test { request, seconds } => {
                // A child of its own, which ends when this one job does.
                Worker::new(&["session"], self.root.clone(), false).send(Job {
                    request,
                    limit: Duration::from_secs_f64(seconds),
                    cancelled,
                    done: Box::new(move |outcome| done(tested(outcome, seconds))),
                });
            }
            Plan::Reset(session) => match self.sessions.remove(&session) {
                None => done(Some(Answer::told("()"))),
                Some(worker) => {
                    // What the session is still running has to end first.
                    std::thread::spawn(move || {
                        worker.close();
                        done(Some(Answer::told("()")));
                    });
                }
            },
        }
    }

    pub fn close(self) {
        self.sessions.into_values().for_each(Worker::close);
        self.analysis.close();
    }
}

fn plan(name: &str, given: &Map<String, Value>) -> Result<Plan, Answer> {
    Ok(match name {
        "monty_ask" => {
            let given = Given::new(given, &["request"])?;
            match given.0.get("request") {
                Some(request @ Value::Object(_)) => Plan::Analyse(request.clone(), answered),
                _ => return Err(Answer::failed("request must be an object\n  try: {\"ask\": \"describe\"}")),
            }
        }
        "monty_check" => {
            let given = Given::new(given, &["path", "source"])?;
            let (path, source) = (given.text("path")?, given.text("source")?);
            if path.is_none() && source.is_none() {
                return Err(Answer::failed("give a path or some source"));
            }
            let mut request = json!({"ask": "check", "path": path.unwrap_or(SNIPPET)});
            if let Some(source) = source {
                request["source"] = source.into();
            }
            Plan::Analyse(request, checked)
        }
        "monty_test" => {
            let given = Given::new(given, &["path", "source", "filter", "timeout"])?;
            let (path, source) = (given.text("path")?, given.text("source")?);
            if path.is_none() && source.is_none() {
                return Err(Answer::failed("give a path or some source"));
            }
            let seconds = patience(&given)?;
            let test = json!({"path": path.unwrap_or(SNIPPET), "source": source, "filter": given.text("filter")?});
            Plan::Test { request: json!({"test": test, "timeout": seconds}), seconds }
        }
        "monty_docs" => Plan::Docs(Given::new(given, &["topic"])?.text("topic")?.unwrap_or_default().to_string()),
        "monty_reset" => Plan::Reset(session(&Given::new(given, &["session"])?)?),
        _ => {
            let given = Given::new(given, &["code", "session", "timeout"])?;
            let Some(code) = given.text("code")? else { return Err(Answer::failed("code must be a string")) };
            Plan::Run { session: session(&given)?, code: code.to_string(), seconds: patience(&given)? }
        }
    })
}

fn patience(given: &Given) -> Result<f64, Answer> {
    match given.0.get("timeout") {
        None | Some(Value::Null) => Ok(PATIENCE),
        Some(t) => t.as_f64().filter(|t| *t > 0.0 && *t <= MOST_PATIENCE).ok_or_else(|| {
            Answer::failed(format!("timeout is a number of seconds above 0 and up to {MOST_PATIENCE}"))
        }),
    }
}

fn session(given: &Given) -> Result<String, Answer> {
    Ok(given.text("session")?.unwrap_or("default").to_string())
}

// ── answers ────────────────────────────────────────────────────────────

fn answered(reply: Value) -> Answer {
    Answer { text: reply.to_string(), failed: reply["ok"] != true, data: Some(reply) }
}

/// The same lines `monty lint` prints, with the address of each hole.
fn checked(reply: Value) -> Answer {
    if reply["ok"] != true {
        let message = reply["error"]["message"].as_str().unwrap_or("the check failed").to_string();
        return Answer { data: Some(reply), ..Answer::failed(message) };
    }
    let list = |key: &str| reply[key].as_array().into_iter().flatten();
    let path = reply["source"]["path"].as_str().unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    for d in list("diagnostics") {
        let col = d["col"].as_u64().filter(|c| *c > 0).map(|c| format!(":{c}")).unwrap_or_default();
        lines.push(format!("{path}:{}{col}: error: {}", d["line"], d["message"].as_str().unwrap_or_default()));
        lines.extend(d["hint"].as_str().map(|h| format!("  try: {h}")));
    }
    for h in list("holes") {
        let (at, wanted) = (h["address"].as_str().unwrap_or_default(), h["required"].as_str().unwrap_or_default());
        let place = &h["location"];
        lines.push(format!("{path}:{}:{}: hole: {wanted} goes at {at}", place["line"], place["col"]));
    }
    let text = if lines.is_empty() { "no mistakes".to_string() } else { lines.join("\n") };
    Answer { data: Some(reply), ..Answer::told(text) }
}

/// The middle of a long text is the part a reader misses least.
fn shortened(text: &str) -> String {
    let count = text.chars().count();
    if count <= MOST_TEXT {
        return text.to_string();
    }
    let head: String = text.chars().take(MOST_TEXT / 2).collect();
    let tail: String = text.chars().skip(count - MOST_TEXT / 2).collect();
    format!("{head}\n... {} characters left out ...\n{tail}", count - MOST_TEXT)
}

fn ran(outcome: Outcome, seconds: f64) -> Option<Answer> {
    let lost = "so the session has started again and its names are gone";
    let (reply, late) = match outcome {
        Outcome::Cancelled => return None,
        Outcome::Killed => return Some(Answer::failed(format!("this took longer than {seconds}s and would not stop, {lost}"))),
        Outcome::Died(why) => return Some(Answer::failed(format!("the program ended its session, {lost}: {why}"))),
        Outcome::Reply(reply) => (reply, false),
        Outcome::Late(reply) => (reply, true),
    };
    let part = |key: &str| reply[key].as_str().map(shortened);
    let printed = part("printed").unwrap_or_default();
    let mut data = json!({"ok": reply["ok"], "printed": printed});
    let last = if reply["ok"] == true {
        data["value"] = part("value").into();
        part("value")
    } else {
        let error = if late { format!("this took longer than {seconds}s") } else { part("error").unwrap_or_default() };
        data["error"] = error.as_str().into();
        Some(error)
    };
    let parts: Vec<&str> = [printed.trim_end_matches('\n'), last.as_deref().unwrap_or_default()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    let text = if parts.is_empty() { "()".to_string() } else { parts.join("\n") };
    Some(Answer { text, data: Some(data), failed: reply["ok"] != true })
}

fn tested(outcome: Outcome, seconds: f64) -> Option<Answer> {
    let reply = match outcome {
        Outcome::Cancelled => return None,
        Outcome::Late(_) | Outcome::Killed => return Some(Answer::failed(format!("the tests took longer than {seconds}s"))),
        Outcome::Died(why) => return Some(Answer::failed(format!("a test ended the program: {why}"))),
        Outcome::Reply(reply) => reply,
    };
    if reply["ok"] != true {
        return Some(Answer::failed(reply["error"].as_str().unwrap_or("the tests did not run")));
    }
    let data = &reply["tests"];
    let failures = data["failures"].as_array().map_or(&[][..], Vec::as_slice);
    let passed = data["passed"].as_u64().unwrap_or(0);
    let mut lines = Vec::new();
    for f in failures {
        let part = |key: &str| f[key].as_str().unwrap_or_default();
        lines.push(format!("failed: {}", part("name")));
        lines.extend(part("message").lines().map(|l| format!("  {l}")));
        lines.extend(part("printed").lines().map(|l| format!("  | {l}")));
    }
    lines.push(match (passed, failures.len()) {
        (0, 0) => "no tests found".to_string(),
        (_, 0) => format!("{passed} passed"),
        (_, failed) => format!("{passed} passed, {failed} failed"),
    });
    let text = shortened(&lines.join("\n"));
    Some(Answer { text, data: Some(data.clone()), failed: !failures.is_empty() })
}

fn docs(topic: &str) -> Result<String, String> {
    let packages = || monty_std::PACKAGES.iter();
    if topic.is_empty() {
        let cards: Vec<&str> = CARDS.iter().map(|(name, _)| *name).collect();
        let packages: Vec<String> = packages().map(|p| format!("{}  {}", p.name, doc::summary(p.source))).collect();
        return Ok(format!("guide: {}\n\npackages:\n{}", cards.join(", "), packages.join("\n")));
    }
    let card = CARDS.iter().find(|(name, _)| *name == topic).map(|(_, card)| card.trim_end().to_string());
    let (name, only) = topic.split_once('.').map_or((topic, None), |(p, n)| (p, Some(n)));
    let page = packages().any(|p| p.name == name).then(|| doc::shipped(name, only)).transpose()?;
    match (card, page) {
        (None, None) => {
            let names = CARDS.iter().map(|(name, _)| *name).chain(packages().map(|p| p.name));
            let hint = nearest(topic, names).unwrap_or("no topic, which lists what there is");
            Err(format!("there is no page about '{topic}'\n  try: {hint}"))
        }
        (card, page) => Ok(card.into_iter().chain(page).collect::<Vec<_>>().join("\n\n")),
    }
}
