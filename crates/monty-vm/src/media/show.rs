//! What a front end needs to know to show a picture, a recording or a film.

use super::timed::{Timed, Transcript, What};
use super::{Image, Seen};
use crate::{Result, Value};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    /// A part of an image that a detector claimed something about.
    Region,
    Audio,
    Transcript,
    Video,
    /// A stretch of a video that a detector claimed something about.
    Clip,
}

/// How far to believe a detector.
#[derive(Clone, Debug, PartialEq)]
pub enum Evidence {
    /// From a calibrated detector.
    Probability { p: f64, via: String },
    /// A ranking and nothing more. A front end never shows it as a percentage.
    Score { score: f64, via: String },
}

/// A word and when it was said, in seconds from the start of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub word: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug)]
pub struct Media {
    pub kind: Kind,
    /// The file's name, or the size of a picture a program painted.
    pub name: String,
    /// The file on disk. None for a painted picture, a frame, and anything
    /// read through a provider of `Fs`.
    pub path: Option<PathBuf>,
    /// The width and height of the whole picture that an image is a view of.
    pub size: Option<[usize; 2]>,
    /// Left, top, right and bottom in that picture. None when an image is all
    /// of it.
    pub area: Option<[usize; 4]>,
    /// The start and the end in the file, in seconds. No end means the file's.
    pub span: Option<(f64, Option<f64>)>,
    /// What a region or a clip was searched for.
    pub label: Option<String>,
    pub evidence: Option<Evidence>,
    /// A transcript's words, and all of them as one text.
    pub text: Option<String>,
    pub words: Vec<Word>,
    /// What heard a transcript.
    pub via: Option<String>,
}

/// A picture as a file somebody else can open.
#[derive(Clone, Debug)]
pub struct Encoded {
    /// `image/png` or `image/jpeg`.
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

fn evidence(seen: &Seen) -> Evidence {
    let via = seen.via.to_string();
    if seen.calibrated { Evidence::Probability { p: seen.score, via } } else { Evidence::Score { score: seen.score, via } }
}

/// None when the value is not one of the media. A list is not, so a front end
/// asks about each element.
pub fn media(v: &Value) -> Option<Media> {
    let Value::Object(o) = v else { return None };
    let empty = |kind, name: &str| Media {
        kind,
        name: name.into(),
        path: None,
        size: None,
        area: None,
        span: None,
        label: None,
        evidence: None,
        text: None,
        words: vec![],
        via: None,
    };
    if let Some(i) = o.as_any().downcast_ref::<Image>() {
        return Some(Media {
            path: i.of.path.clone(),
            size: Some([i.of.width, i.of.height]),
            area: i.area,
            label: i.seen.as_ref().map(|s| s.label.to_string()),
            evidence: i.seen.as_ref().map(|s| evidence(s)),
            ..empty(if i.seen.is_some() { Kind::Region } else { Kind::Image }, &i.of.name)
        });
    }
    if let Some(t) = o.as_any().downcast_ref::<Timed>() {
        let kind = match (t.what, &t.seen) {
            (What::Audio, _) => Kind::Audio,
            (What::Video, None) => Kind::Video,
            (What::Video, Some(_)) => Kind::Clip,
        };
        return Some(Media {
            path: t.of.shown_path(),
            span: Some((t.start, t.end)),
            label: t.seen.as_ref().map(|s| s.label.to_string()),
            evidence: t.seen.as_ref().map(|s| evidence(s)),
            ..empty(kind, &t.of.name)
        });
    }
    let t = o.as_any().downcast_ref::<Transcript>()?;
    Some(Media {
        path: t.of.of.shown_path(),
        span: Some((t.of.start, t.of.end)),
        text: Some(t.text.clone()),
        words: t.words.clone(),
        via: Some(t.via.to_string()),
        ..empty(Kind::Transcript, &t.of.of.name)
    })
}

/// An image or a region as a PNG or a JPEG, cut to what the value shows. None
/// when the value is not an image.
pub fn encoded(v: &Value) -> Result<Option<Encoded>> {
    v.downcast::<Image>().ok().map(Image::encoded).transpose()
}

/// The whole picture that every one of these regions is of.
pub(crate) fn pictured(regions: &[Value]) -> Option<Value> {
    let first = regions.first()?.downcast::<Image>().ok()?;
    let same = |v: &Value| v.downcast::<Image>().is_ok_and(|i| Rc::ptr_eq(&i.of, &first.of));
    regions.iter().all(same).then(|| Value::object(Image { of: first.of.clone(), area: None, seen: None }))
}
