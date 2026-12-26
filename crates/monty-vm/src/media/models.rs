//! What answers `Model` when nothing is provided. Reading, detecting, hearing
//! and embedding go to the worker, and anything that wants a written answer
//! goes to a local model server.

use super::cache::{self, hash};
use super::server::Server;
use super::temp::Temp;
use super::timed::Timed;
use super::{fake, worker, Encoded, Image};
use crate::builtins::Builtin;
use crate::machine::Machine;
use crate::value::{Json, Shape};
use crate::{Error, Result, Value};
use serde_json::json;
use std::rc::Rc;

/// One answer from a model of the host's, for a front end that shows where a
/// result came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The operation of `Model`.
    pub operation: &'static str,
    /// The model, by its name and weights.
    pub model: String,
    /// The start of the hash of what it read.
    pub input: String,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Computed,
    Cached,
}

/// A program with no front end leaves its events lying, and one that runs for
/// a month must not fill memory with them.
const EVENTS: usize = 10_000;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// The model in the worker behind an op.
struct Source {
    name: Rc<str>,
    id: String,
    calibrated: bool,
}

fn source(op: &str) -> Result<Source> {
    if fake::asked() {
        return Ok(Source { name: "fake".into(), id: fake::ID.into(), calibrated: true });
    }
    if worker::named().is_none() {
        // Told apart without asking, so that an answer already kept needs no
        // worker to be running, or even to be installed.
        let var = |name: &str, default: &str| std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
        let (name, id) = match op {
            "ocr" => ("apple-vision", "apple-vision-ocr-1".to_string()),
            "detect" => ("yolo-world", format!("yolo-world/{}", var("MONTY_YOLO_MODEL", "yolov8s-worldv2.pt"))),
            "transcribe" => {
                ("whisper", format!("mlx-whisper/{}", var("MONTY_WHISPER_MODEL", "mlx-community/whisper-large-v3-turbo")))
            }
            _ => {
                let (model, weights) = (var("MONTY_CLIP_MODEL", "MobileCLIP-S2"), var("MONTY_CLIP_WEIGHTS", "datacompdr"));
                ("mobileclip", format!("open_clip/{model}/{weights}"))
            }
        };
        return Ok(Source { name: name.into(), id, calibrated: false });
    }
    let said = worker::about(op)?;
    let Some(id) = said["id"].as_str() else {
        return Err(Error::new(format!("the media worker does not say which model answers {op}"), 0)
            .hint(format!("{{\"models\": {{\"{op}\": {{\"id\": \"my-model-1\"}}}}}} in its reply to hello")));
    };
    let name = said["name"].as_str().unwrap_or(id).into();
    Ok(Source { name, id: id.into(), calibrated: said["calibrated"] == true })
}

/// Who a transcript or a detection came from.
pub fn name(op: &str) -> Result<Rc<str>> {
    source(op).map(|s| s.name)
}

/// Whether the detector's scores are probabilities.
pub fn calibrated() -> Result<bool> {
    source("detect").map(|s| s.calibrated)
}

/// Finds a kept answer or computes one. `read` says no to an answer of the
/// wrong shape, whichever of the two it came from.
fn answer<T>(
    m: &mut Machine,
    operation: &'static str,
    model: String,
    input: &str,
    request: &Json,
    compute: impl FnOnce() -> Result<Json>,
    read: impl Fn(&Json) -> Option<T>,
) -> Result<T> {
    let key = cache::key(&model, operation, input, request);
    let kept = cache::get(&key).as_ref().and_then(&read);
    let (out, status) = match kept {
        Some(out) => (out, Status::Cached),
        None => {
            let made = compute()?;
            let Some(out) = read(&made) else {
                return err(format!("{model} gave an answer to {operation} that monty cannot read"));
            };
            cache::put(&key, &made);
            (out, Status::Computed)
        }
    };
    if m.events.len() == EVENTS {
        m.events.pop_front();
    }
    m.events.push_back(Event { operation, model, input: input.chars().take(12).collect(), status });
    Ok(out)
}

fn picture(v: &Value) -> Result<&Image> {
    let image = v.downcast::<Image>()?;
    match image.size() {
        (0, _) | (_, 0) => err(format!("{} is empty, so there is nothing in it to read", crate::value::Object::present(image))),
        _ => Ok(image),
    }
}

fn stem(image: &Image) -> &str {
    image.of.name.rsplit_once('.').map_or(&*image.of.name, |(stem, _)| stem)
}

/// The picture as a file for the worker, which reads no other form.
fn lent(image: &Image) -> Result<Temp> {
    let Encoded { mime, bytes } = image.encoded()?;
    Temp::holding(&bytes, if mime == "image/jpeg" { ".jpg" } else { ".png" })
}

/// An op of the worker's on one picture.
fn on_picture<T>(
    m: &mut Machine,
    (operation, op): (&'static str, &str),
    image: &Image,
    mut request: Json,
    fake: impl FnOnce(&str) -> Json,
    read: impl Fn(&Json) -> Option<T>,
) -> Result<T> {
    let source = source(op)?;
    let faking = fake::asked();
    if faking {
        request["name"] = stem(image).into();
    }
    let asked = request.clone();
    let compute = || {
        if faking {
            return Ok(fake(stem(image)));
        }
        let file = lent(image)?;
        request["path"] = file.path().to_string_lossy().into();
        worker::request(op, request)
    };
    answer(m, operation, source.id, &*image.digest()?, &asked, compute, read)
}

/// A written answer from the model server. `fake` is what stands for it.
fn written<T>(
    m: &mut Machine,
    operation: &'static str,
    prompt: &str,
    pictures: &[Value],
    schema: Option<&Json>,
    fake: Json,
    read: impl Fn(&Json) -> Option<T>,
) -> Result<T> {
    let images = pictures.iter().map(picture).collect::<Result<Vec<_>>>()?;
    let digests = images.iter().map(|i| i.digest()).collect::<Result<Vec<_>>>()?;
    let input = if digests.is_empty() { hash(prompt.as_bytes()) } else { hash(digests.join(" ").as_bytes()) };
    let request = json!({"prompt": prompt, "schema": schema});
    if fake::asked() {
        return answer(m, operation, fake::ID.into(), &input, &request, || Ok(fake), read);
    }
    let server = Server::pick()?;
    let ask = || {
        let files = images.iter().map(|i| i.encoded()).collect::<Result<Vec<_>>>()?;
        let said = server.chat(prompt, &files, schema)?;
        if schema.is_none() {
            return Ok(Json::String(said));
        }
        serde_json::from_str(&said).map_err(|_| {
            Error::new(format!("the model returned invalid JSON: {}", said.chars().take(120).collect::<String>()), 0)
        })
    };
    answer(m, operation, server.id(), &input, &request, ask, read)
}

fn text(j: &Json) -> Option<Value> {
    j.as_str().map(Value::str)
}

fn numbers(j: &Json) -> Option<Vec<f64>> {
    j.as_array()?.iter().map(Json::as_f64).collect()
}

pub static OPS: &[Builtin] = &[
    Builtin::new("ask", "question about", |m, a| {
        let (question, about) = (a[0].as_str()?, a[1].as_str()?);
        let prompt = if about.is_empty() { question.to_string() } else { format!("{about}\n\nQuestion: {question}") };
        written(m, "ask", &prompt, &[], None, fake::answer(&prompt), text)
    }),
    Builtin::new("look", "question pictures", |m, a| {
        let question = a[0].as_str()?;
        written(m, "look", question, &a[1].to_values()?, None, fake::answer(question), text)
    }),
    Builtin::new("describe", "pictures", |m, a| {
        let pictures = a[0].to_values()?;
        let prompt = if pictures.len() == 1 {
            "Describe this image in two sentences."
        } else {
            "These are frames sampled from one video, in order. Describe what happens in two sentences."
        };
        written(m, "describe", prompt, &pictures, None, fake::describe(pictures.len()), text)
    }),
    Builtin::new("extract", "picture schema", |m, a| {
        let Value::Json(schema) = &a[1] else { return err("extract wants a JSON schema") };
        let prompt = "Extract the requested fields from the image. Answer with JSON matching the schema.";
        let read = |j: &Json| Some(Value::Json(Rc::new(j.clone())));
        written(m, "extract", prompt, &a[..1], Some(schema), fake::fill(schema, ""), read)
    }),
    Builtin::new("read", "picture", |m, a| {
        on_picture(m, ("read", "ocr"), picture(&a[0])?, json!({}), fake::read, |j| text(&j["text"]))
    }),
    Builtin::new("detect", "picture query", |m, a| {
        let query = a[1].as_str()?;
        let one = Shape::new(&["x", "y", "width", "height", "score"]);
        let found = |j: &Json| {
            let each = |d: &Json| {
                let [x0, y0, x1, y1] = numbers(&d["box"])?[..] else { return None };
                let parts = [x0, y0, x1 - x0, y1 - y0, d["conf"].as_f64()?];
                Some(Value::record(&one, parts.map(Value::Num).to_vec()))
            };
            j.as_array()?.iter().map(each).collect::<Option<Vec<_>>>()
        };
        let ask = json!({"query": query});
        let found = on_picture(m, ("detect", "detect"), picture(&a[0])?, ask, |_| fake::detect(query), found)?;
        let whole = Shape::new(&["found", "calibrated"]);
        Ok(Value::record(&whole, vec![Value::list(found), Value::Bool(calibrated()?)]))
    }),
    Builtin::new("transcribe", "recording", |m, a| {
        let heard = a[0].downcast::<Timed>()?;
        let one = Shape::new(&["word", "start", "end"]);
        let read = |j: &Json| {
            let time = |j: &Json| j.as_f64().map(Value::Dur);
            let word = |w: &Json| Some(Value::record(&one, vec![text(&w["word"])?, time(&w["start"])?, time(&w["end"])?]));
            let words = j["words"].as_array()?.iter().map(word).collect::<Option<Vec<_>>>()?;
            let said = Value::str(j["text"].as_str()?.trim());
            Some(Value::record(&Shape::new(&["text", "words"]), vec![said, Value::list(words)]))
        };
        let request = json!({"start": heard.start, "end": heard.end});
        let compute = || {
            if fake::asked() {
                return Ok(fake::transcribe());
            }
            let cut = if heard.is_whole() { None } else { Some(heard.cut()?) };
            let path = cut.as_ref().map_or(heard.of.path(), Temp::path);
            worker::request("transcribe", json!({"path": path.to_string_lossy()}))
        };
        answer(m, "transcribe", source("transcribe")?.id, &*heard.of.digest()?, &request, compute, read)
    }),
    Builtin::new("embed", "text", |m, a| {
        let words = a[0].as_str()?;
        let compute = || match fake::asked() {
            true => Ok(fake::embed(&words.to_lowercase())),
            false => worker::request("embed_text", json!({"text": words})),
        };
        let input = hash(words.as_bytes());
        answer(m, "embed", source("embed_text")?.id, &input, &json!({}), compute, numbers).map(Value::nums)
    }),
    Builtin::new("embed_image", "picture", |m, a| {
        let op = ("embed_image", "embed_image");
        on_picture(m, op, picture(&a[0])?, json!({}), fake::embed, numbers).map(Value::nums)
    }),
];
