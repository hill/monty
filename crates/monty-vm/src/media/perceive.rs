//! The methods and operators that ask a model. Each goes through the service
//! `Model`, so a program can answer for the model, and what comes back says
//! who answered.

use super::timed::{Timed, Transcript, What};
use super::{models, schema, Image, Seen, Word};
use crate::machine::Machine;
use crate::ops::seconds;
use crate::value::Object;
use crate::{Error, Result, Value};
use monty_check::{Ty, Type};
use std::any::Any;
use std::rc::Rc;

/// How many frames stand for a video when a model is asked about it, and when
/// it is compared with a text.
const ASKED: usize = 6;
const COMPARED: usize = 8;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// The type in `img.ask(Receipt)`, which the compiler passes as a value.
pub struct Wanted {
    pub ty: Ty,
    /// The type was spelled as `{total: "num"}`, whose fields are missing when
    /// they do not fit.
    pub loose: bool,
    /// An `as` around the call judges the answer.
    pub raw: bool,
}

impl Object for Wanted {
    fn type_name(&self) -> &str {
        "type"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// What a detector gave.
struct Found {
    /// Left, top, width, height and score.
    hits: Vec<[f64; 5]>,
    calibrated: bool,
    via: Rc<str>,
}

/// The chance that at least one claim is right, if they are independent.
fn any(scores: impl IntoIterator<Item = f64>) -> f64 {
    1.0 - scores.into_iter().fold(1.0, |p, s| p * (1.0 - s))
}

fn cosine(a: &[f64], b: &[f64]) -> Result<f64> {
    if a.len() != b.len() {
        return err("embeddings must have the same dimension");
    }
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let size = dot(a, a).sqrt() * dot(b, b).sqrt();
    Ok(if size == 0.0 { 0.0 } else { dot(a, b) / size })
}

pub fn is_media(v: &Value) -> bool {
    let Value::Object(o) = v else { return false };
    let o = o.as_any();
    o.is::<Image>() || o.is::<Timed>() || o.is::<Transcript>()
}

/// A field of an answer, which a layer the checker never saw may leave out.
fn part(v: &Value, name: &str) -> Result<Value> {
    let found = if let Value::Record(r) = v { r.get(name) } else { None };
    found.ok_or_else(|| Error::new(format!("Model gave an answer with no {name}"), 0))
}

impl Machine {
    fn model(&mut self, op: &str, args: &[Value]) -> Result<Value> {
        self.world("Model", op, args)
    }

    /// Who answers an op, by the layer's name or the model's.
    fn via(&self, op: &str, source: &str) -> Result<Rc<str>> {
        self.answers("Model", op).map_or_else(|| models::name(source), Ok)
    }

    /// Stops a native that would start a process behind a provider's back.
    fn films(&self, what: &str) -> Result<()> {
        self.guard(what, &["Proc".into()])
    }

    fn frames(&mut self, film: &Timed, step: f64) -> Result<Vec<Value>> {
        self.films("reading a video")?;
        film.frames(step)
    }

    fn sampled(&mut self, film: &Timed, most: usize) -> Result<Vec<Value>> {
        self.films("reading a video")?;
        let frames = film.sampled(most)?;
        if frames.is_empty() {
            return err(format!("there are no frames in {}", film.present()));
        }
        Ok(frames)
    }

    // ---- detecting ----------------------------------------------------

    fn detect(&mut self, picture: &Value, query: &str) -> Result<Found> {
        let via = self.via("detect", "detect")?;
        let answer = self.model("detect", &[picture.clone(), Value::str(query)])?;
        let calibrated = matches!(part(&answer, "calibrated"), Ok(Value::Bool(true)));
        let mut hits = vec![];
        for hit in part(&answer, "found")?.to_values()? {
            let mut one = [0.0; 5];
            for (slot, name) in one.iter_mut().zip(["x", "y", "width", "height", "score"]) {
                *slot = part(&hit, name)?.as_num()?;
            }
            if one.iter().any(|n| !n.is_finite()) {
                return err(format!("{via} gave a detection that is not made of numbers"));
            }
            if calibrated && !(0.0..=1.0).contains(&one[4]) {
                let score = crate::text::number(one[4]);
                return err(format!("{via} calls its scores probabilities, and gave one of {score}"));
            }
            hits.push(one);
        }
        Ok(Found { hits, calibrated, via })
    }

    /// A score from a detector that never claimed to be calibrated ranks its
    /// hits and says nothing of how often it is right.
    fn uncalibrated(&self, what: &str) -> Error {
        Error::new(format!("{what} needs a calibrated detector before scores can become probabilities"), 0)
            .hint("find gives the scores, and a layer for Model can calibrate them")
    }

    /// Asks before the work is done, where the answer is known.
    fn wants_calibrated(&self, what: &str) -> Result<()> {
        if self.answers("Model", "detect").is_some() || models::calibrated()? {
            return Ok(());
        }
        Err(self.uncalibrated(what))
    }

    fn regions(&mut self, picture: &Value, query: &str) -> Result<Vec<Image>> {
        let found = self.detect(picture, query)?;
        let image = picture.downcast::<Image>()?;
        let ([left, top, ..], w, h) = (image.area(), image.of.width, image.of.height);
        let label: Rc<str> = query.into();
        let one = |[x, y, width, height, score]: [f64; 5]| {
            // A detector works in fractions of a pixel and may lean over an
            // edge. A view does neither.
            let at = |v: f64, from: usize, most: usize| (v.round_ties_even() + from as f64).clamp(0.0, most as f64) as usize;
            let (x0, y0) = (at(x, left, w), at(y, top, h));
            let (x1, y1) = (at(x + width, left, w).max(x0), at(y + height, top, h).max(y0));
            let seen = Seen { label: label.clone(), score, calibrated: found.calibrated, via: found.via.clone() };
            Image { of: image.of.clone(), area: Some([x0, y0, x1, y1]), seen: Some(Rc::new(seen)) }
        };
        Ok(found.hits.into_iter().map(one).collect())
    }

    /// Each run of frames in which something was found.
    fn clips(&mut self, film: &Timed, query: &str, step: f64) -> Result<Vec<Timed>> {
        let frames = self.frames(film, step)?;
        let mut clips: Vec<Timed> = vec![];
        let mut going: Option<(usize, Found, f64)> = None;
        let close = |(from, found, best): (usize, Found, f64), to: usize| {
            let at = |i: usize| film.start + i as f64 * step;
            let seen = Seen { label: query.into(), score: best, calibrated: found.calibrated, via: found.via };
            let end = film.end.map_or(at(to), |end| end.min(at(to)));
            Timed { start: at(from), end: Some(end), seen: Some(Rc::new(seen)), ..film.clone() }
        };
        let count = frames.len();
        for (i, frame) in frames.into_iter().enumerate() {
            let found = self.detect(&frame, query)?;
            match (found.hits.iter().map(|h| h[4]).reduce(f64::max), &mut going) {
                (Some(best), Some((_, all, top))) => {
                    all.calibrated &= found.calibrated;
                    *top = top.max(best);
                }
                (Some(best), none) => *none = Some((i, found, best)),
                (None, _) => clips.extend(going.take().map(|g| close(g, i))),
            }
        }
        clips.extend(going.take().map(|g| close(g, count)));
        Ok(clips)
    }

    // ---- hearing ------------------------------------------------------

    fn transcript(&mut self, heard: &Timed) -> Result<Transcript> {
        let of = heard.heard();
        let via = self.via("transcribe", "transcribe")?;
        let answer = self.model("transcribe", &[Value::object(of.clone())])?;
        let mut words = vec![];
        for w in part(&answer, "words")?.to_values()? {
            let time = |name: &str| part(&w, name).map(|v| of.start + seconds(&v).unwrap_or(0.0));
            words.push(Word { word: part(&w, "word")?.as_str()?.into(), start: time("start")?, end: time("end")? });
        }
        Ok(Transcript { text: part(&answer, "text")?.as_str()?.trim().into(), words, via, of })
    }

    // ---- likeness -----------------------------------------------------

    fn embed(&mut self, text: &str) -> Result<Vec<f64>> {
        self.model("embed", &[Value::str(text)])?.to_nums()
    }

    /// `a ~ b`, the cosine of the angle between two meanings.
    pub(crate) fn likeness(&mut self, a: &Value, b: &Value) -> Result<Value> {
        let (thing, text) = match (a, b) {
            (a, Value::Str(text)) => (a, text),
            (Value::Str(text), b) => (b, text),
            _ => {
                let (a, b) = (self.pretty(a), self.pretty(b));
                return err(format!("cannot take ~ of {a} and {b}"));
            }
        };
        let pictures = match thing {
            Value::Str(other) => {
                let other = self.embed(other.as_str())?;
                return cosine(&other, &self.embed(text.as_str())?).map(Value::Num);
            }
            Value::Object(o) if o.as_any().is::<Image>() => vec![thing.clone()],
            Value::Object(o) => match (o.as_any().downcast_ref::<Timed>(), o.as_any().downcast_ref::<Transcript>()) {
                (Some(film), _) if film.what == What::Video => self.sampled(film, COMPARED)?,
                (Some(heard), _) => {
                    let said = self.transcript(heard)?.text;
                    let said = self.embed(&said)?;
                    return cosine(&said, &self.embed(text.as_str())?).map(Value::Num);
                }
                (_, Some(said)) => {
                    let said = self.embed(&said.text)?;
                    return cosine(&said, &self.embed(text.as_str())?).map(Value::Num);
                }
                _ => {
                    let shown = self.pretty(thing);
                    return err(format!("cannot take ~ of {shown} and a text"));
                }
            },
            _ => {
                let shown = self.pretty(thing);
                return err(format!("cannot take ~ of {shown} and a text"));
            }
        };
        let wanted = self.embed(text.as_str())?;
        let mut best: Option<f64> = None;
        for p in &pictures {
            let at = self.model("embed_image", std::slice::from_ref(p))?.to_nums()?;
            let like = cosine(&at, &wanted)?;
            best = Some(best.map_or(like, |b| b.max(like)));
        }
        Ok(Value::Num(best.unwrap_or(0.0)))
    }

    // ---- the operators ------------------------------------------------

    /// `item in media`, or None when the right side is not one. A phrase in a
    /// recording is there or not, and a thing in a picture is a guess.
    pub(crate) fn within_media(&mut self, item: &Value, media: &Value) -> Result<Option<Value>> {
        let Value::Object(o) = media else { return Ok(None) };
        let query = || item.as_str().map_err(|_| Error::new("'in' looks for a text in a picture or a recording", 0));
        let o = o.as_any();
        if let Some(t) = o.downcast_ref::<Transcript>() {
            return Ok(Some(Value::Bool(!t.find(query()?)?.is_empty())));
        }
        if o.is::<Image>() {
            self.wants_calibrated("image containment")?;
            let found = self.detect(media, query()?)?;
            if !found.calibrated {
                return Err(self.uncalibrated("image containment"));
            }
            return self.claimed(any(found.hits.iter().map(|h| h[4])), found.via).map(Some);
        }
        let Some(t) = o.downcast_ref::<Timed>() else { return Ok(None) };
        if t.what == What::Audio {
            return Ok(Some(Value::Bool(!self.transcript(t)?.find(query()?)?.is_empty())));
        }
        self.wants_calibrated("video containment")?;
        let clips = self.clips(t, query()?, 1.0)?;
        let claims: Vec<&Rc<Seen>> = clips.iter().filter_map(|c| c.seen.as_ref()).collect();
        if claims.iter().any(|s| !s.calibrated) {
            return Err(self.uncalibrated("video containment"));
        }
        let via = self.via("detect", "detect")?;
        self.claimed(any(claims.iter().map(|s| s.score)), via).map(Some)
    }

    /// `region @ 0.8` and `clip @ 0.8`.
    pub(crate) fn clears(&self, v: &Value, level: f64) -> Option<bool> {
        self.claim(v).map(|s| s.score >= level)
    }

    fn claim<'a>(&self, v: &'a Value) -> Option<&'a Seen> {
        let Value::Object(o) = v else { return None };
        let image = o.as_any().downcast_ref::<Image>().and_then(|i| i.seen.as_deref());
        image.or_else(|| o.as_any().downcast_ref::<Timed>()?.seen.as_deref())
    }

    /// The mistake of branching on a region, for a program the checker could
    /// not see through.
    pub(crate) fn perceived(&mut self, v: &Value) -> Option<Error> {
        self.claim(v)?;
        let shown = self.pretty(v);
        let message = format!("branching on perceptual evidence ({shown}) without a confidence level");
        Some(Error::new(message, 0).hint("if r @ 0.8 { }"))
    }

    /// `image[region]`, or None when the left side is not an image.
    pub(crate) fn crop(&mut self, v: &Value, key: &Value) -> Result<Option<Value>> {
        let Ok(image) = v.downcast::<Image>() else { return Ok(None) };
        let Some(region) = key.downcast::<Image>().ok().filter(|r| r.seen.is_some()) else {
            return err("one image index is a region, like img[hits[0]]; two are pixels, like img[x, y]");
        };
        // The same file opened twice is one source.
        let same = Rc::ptr_eq(&image.of, &region.of) || {
            let whole = |i: &Image| Image { area: None, seen: None, ..i.clone() }.digest();
            whole(image)? == whole(region)?
        };
        if !same {
            return err("an image and its region must have the same source image");
        }
        Ok(Some(Value::object(Image { of: image.of.clone(), area: region.area, seen: None })))
    }

    /// `media[a:b]`, or None when the left side has no timeline.
    pub(crate) fn stretch(&mut self, v: &Value, start: &Value, stop: &Value) -> Result<Option<Value>> {
        let Ok(t) = v.downcast::<Timed>() else { return Ok(None) };
        Ok(Some(Value::object(t.slice(seconds(start).unwrap_or(0.0), seconds(stop))?)))
    }

    // ---- the methods --------------------------------------------------

    /// A method of a picture, a recording or a film, or None for one that asks
    /// nothing of a model.
    pub(crate) fn media_method(
        &mut self,
        target: &Value,
        name: &str,
        args: &[Value],
        named: &[(Rc<str>, Value)],
    ) -> Result<Option<Value>> {
        let Value::Object(o) = target else { return Ok(None) };
        let given = |i: usize, n: &str| args.get(i).or_else(|| named.iter().find(|(k, _)| **k == *n).map(|(_, v)| v));
        let query = || given(0, "query").map_or_else(|| err(format!("{name} is missing argument 'query'")), Value::as_str);
        let one = std::slice::from_ref(target);
        let durations = |hits: Vec<f64>| Value::list(hits.into_iter().map(Value::Dur).collect());
        if o.as_any().is::<Image>() {
            return Ok(Some(match name {
                "text" => self.model("read", one)?,
                "find" => Value::list(self.regions(target, query()?)?.into_iter().map(Value::object).collect()),
                "count" => {
                    self.wants_calibrated("count")?;
                    let found = self.detect(target, query()?)?;
                    if !found.calibrated {
                        return Err(self.uncalibrated("count"));
                    }
                    self.tallied(found.hits.iter().map(|h| h[4]).collect(), format!("count(\"{}\")", query()?), found.via)
                }
                "describe" => self.model("describe", &[Value::list(vec![target.clone()])])?,
                "ask" => match given(0, "question") {
                    Some(q) if q.downcast::<Wanted>().is_ok() => self.extract(target, q.downcast()?)?,
                    Some(q) => self.model("look", &[q.clone(), Value::list(vec![target.clone()])])?,
                    None => return err("ask wants one question or one schema record"),
                },
                _ => return Ok(None),
            }));
        }
        if let Some(t) = o.as_any().downcast_ref::<Transcript>() {
            return Ok(Some(match name {
                "text" => Value::str(t.text.as_str()),
                "find" => durations(t.find(query()?)?),
                "words" => {
                    let shape = crate::value::Shape::new(&["word", "start", "end"]);
                    let one = |w: &Word| {
                        Value::record(&shape, vec![Value::str(w.word.as_str()), Value::Dur(w.start), Value::Dur(w.end)])
                    };
                    Value::list(t.words.iter().map(one).collect())
                }
                _ => return Ok(None),
            }));
        }
        let Some(t) = o.as_any().downcast_ref::<Timed>() else { return Ok(None) };
        if name == "duration" {
            self.films("measuring a recording")?;
            return t.duration().map(|s| Some(Value::Dur(s)));
        }
        if name == "text" {
            return self.transcript(t).map(|t| Some(Value::object(t)));
        }
        if t.what == What::Audio {
            let about = |m: &mut Machine| m.transcript(t).map(|said| Value::str(format!("Transcript:\n{}", said.text)));
            return Ok(Some(match name {
                "find" => durations(self.transcript(t)?.find(query()?)?),
                "describe" => {
                    let about = about(self)?;
                    self.model("ask", &[Value::str("What is said here? Answer in two sentences."), about])?
                }
                "ask" => {
                    let question = given(0, "question").cloned().unwrap_or(Value::Nil);
                    let about = about(self)?;
                    self.model("ask", &[question, about])?
                }
                _ => return Ok(None),
            }));
        }
        let every = named.iter().find(|(k, _)| **k == *"every").and_then(|(_, v)| seconds(v)).unwrap_or(1.0);
        Ok(Some(match name {
            "frames" => Value::list(self.frames(t, every)?),
            "find" => Value::list(self.clips(t, query()?, every)?.into_iter().map(Value::object).collect()),
            "describe" => {
                let frames = Value::list(self.sampled(t, ASKED)?);
                self.model("describe", &[frames])?
            }
            "ask" => {
                let question = given(0, "question").cloned().unwrap_or(Value::Nil);
                let frames = Value::list(self.sampled(t, ASKED)?);
                self.model("look", &[question, frames])?
            }
            _ => return Ok(None),
        }))
    }

    fn extract(&mut self, picture: &Value, wanted: &Wanted) -> Result<Value> {
        let schema = Value::Json(Rc::new(schema::schema(&wanted.ty)));
        let answer = self.model("extract", &[picture.clone(), schema])?;
        if wanted.raw {
            return Ok(answer);
        }
        if !wanted.loose {
            return self.fits(&answer, &wanted.ty);
        }
        let Type::Record(r) = &*wanted.ty else { return Ok(answer) };
        let names: Vec<&str> = r.fields.iter().map(|f| &*f.name).collect();
        let mut values = vec![];
        for f in &r.fields {
            let one = if let Value::Json(j) = &answer { j.get(&*f.name).cloned() } else { None };
            let one = Value::Json(Rc::new(one.unwrap_or_default()));
            values.push(self.fits(&one, &f.ty).unwrap_or(Value::Missing));
        }
        Ok(Value::record(&crate::value::Shape::new(&names), values))
    }
}
