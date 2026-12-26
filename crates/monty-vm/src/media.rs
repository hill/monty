//! Colours, and pictures made of them. What a model says about a picture or a
//! recording is in the files beside this one.

mod cache;
mod fake;
mod models;
mod perceive;
mod schema;
mod server;
mod show;
mod temp;
mod timed;
#[cfg_attr(not(feature = "native"), path = "media/worker_absent.rs")]
mod worker;

pub use models::{Event, Status};
pub(crate) use models::OPS;
pub(crate) use perceive::{is_media, Wanted};
pub use server::reachable;
pub(crate) use show::pictured;
pub use show::{encoded, media, Encoded, Evidence, Kind, Media, Word};
pub(crate) use timed::{audio, video};
pub use worker::{abandon, installed, runtime, SCRIPT};

use crate::machine::Machine;
use crate::methods::whole;
use crate::native::Host;
use crate::text::number;
use crate::value::Object;
use crate::{Error, Result, Value};
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;
use std::any::Any;
use sha2::{Digest, Sha256};
use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

/// Rec. 709 luma coefficients. They weight the encoded channels, which is
/// what a program comparing rendered output means by how light a pixel is.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// Red, green, blue and alpha.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Colour(pub(crate) [u8; 4]);

impl Colour {
    fn hex(&self) -> String {
        let [r, g, b, a] = self.0;
        let alpha = if a == 255 { String::new() } else { format!("{a:02x}") };
        format!("#{r:02x}{g:02x}{b:02x}{alpha}")
    }

    /// The largest difference in any one channel. The question is whether an
    /// encoder wrote what a renderer meant, and not how a colour looks.
    fn distance(&self, other: &Colour) -> u8 {
        self.0.iter().zip(&other.0).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
    }
}

impl Object for Colour {
    fn type_name(&self) -> &str {
        "Colour"
    }

    fn present(&self) -> String {
        self.hex()
    }

    fn attr(&self, name: &str) -> Option<Value> {
        let [r, g, b, a] = self.0.map(f64::from);
        Some(match name {
            "r" => Value::Num(r),
            "g" => Value::Num(g),
            "b" => Value::Num(b),
            "a" => Value::Num(a),
            "luma" => Value::Num(LUMA[0] * r + LUMA[1] * g + LUMA[2] * b),
            "hex" => Value::str(self.hex()),
            _ => return None,
        })
    }

    fn method(&self, _: &mut dyn Host, name: &str, args: &[Value]) -> Result<Value> {
        match (name, args) {
            ("near", [other, within]) => {
                Ok(Value::Bool(f64::from(self.distance(other.downcast()?)) <= within.as_num()?))
            }
            _ => err(format!("{} has no method '{name}'", self.hex())),
        }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Colour>() == Some(self)
    }

    fn hash_key(&self) -> Option<u64> {
        Some(u32::from_le_bytes(self.0).into())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The pixels of an image, for a package that sends or stores them.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and alpha, row by row from the top.
    pub rgba: Vec<[u8; 4]>,
}

/// None when the value is not an image.
pub fn pixels(v: &Value) -> Result<Option<Pixels>> {
    let Ok(image) = v.downcast::<Image>() else { return Ok(None) };
    let (width, height) = image.size();
    Ok(Some(Pixels { width, height, rgba: image.all()?.into_iter().map(|c| c.0).collect() }))
}

/// An image a package made, under a name that `print` shows.
pub fn picture(name: &str, p: Pixels) -> Result<Value> {
    if p.width.checked_mul(p.height) != Some(p.rgba.len()) || p.rgba.is_empty() {
        return err(format!("{} pixels do not make an image of {}x{}", p.rgba.len(), p.width, p.height));
    }
    let pixels = p.rgba.into_iter().map(Colour).collect();
    Ok(Value::object(Image::whole(Picture::new(name.into(), p.width, p.height, pixels))))
}

pub fn rgb(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let mut out = [255; 4];
    for ((slot, v), what) in out.iter_mut().zip(a).zip(["red", "green", "blue", "alpha"]) {
        *slot = match v {
            Value::Unset => 255,
            Value::Num(n) if n.fract() == 0.0 && (0.0..=255.0).contains(n) => *n as u8,
            Value::Num(n) if n.fract() == 0.0 => {
                return err(format!("rgb's {what} is {}, outside 0 to 255", number(*n)));
            }
            v => {
                let shown = m.pretty(v);
                return err(format!("rgb's {what} wants a whole number, got {shown}"));
            }
        };
    }
    Ok(Value::object(Colour(out)))
}

/// CSS hex notation: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn colour(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let text = a[0].as_str().unwrap_or_default();
    let digits: Option<Vec<u8>> =
        text.strip_prefix('#').unwrap_or(text).chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    let parts: Vec<u8> = match digits {
        Some(d) if matches!(d.len(), 3 | 4) => d.iter().map(|d| d * 17).collect(),
        Some(d) if matches!(d.len(), 6 | 8) => d.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
        _ => {
            let shown = m.pretty(&a[0]);
            return err(format!("colour wants hex like \"#1e1e2e\", got {shown}"));
        }
    };
    let mut out = [255; 4];
    out[..parts.len()].copy_from_slice(&parts);
    Ok(Value::object(Colour(out)))
}

struct Picture {
    name: String,
    /// The file a program opened. A painted picture has none.
    path: Option<PathBuf>,
    /// The file as it was, when it is one that every viewer and model reads.
    file: Option<Vec<u8>>,
    width: usize,
    height: usize,
    held: Held,
    digest: OnceCell<Rc<str>>,
}

enum Held {
    Here(Rc<Vec<Colour>>),
    /// A PNG among many, read when somebody looks at it.
    There(PathBuf, #[allow(dead_code)] Rc<Folder>),
}

/// A folder that goes when the last picture in it does.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// How many pictures read from a folder stay in memory.
const KEPT: usize = 4;

thread_local! {
    static LOOKED_AT: RefCell<VecDeque<(PathBuf, Rc<Vec<Colour>>)>> = const { RefCell::new(VecDeque::new()) };
}

impl Picture {
    fn new(name: String, width: usize, height: usize, pixels: Vec<Colour>) -> Picture {
        Picture::held(name, width, height, Held::Here(Rc::new(pixels)))
    }

    fn held(name: String, width: usize, height: usize, held: Held) -> Picture {
        Picture { name, path: None, file: None, width, height, held, digest: OnceCell::new() }
    }

    fn pixels(&self) -> Result<Rc<Vec<Colour>>> {
        let path = match &self.held {
            Held::Here(pixels) => return Ok(pixels.clone()),
            Held::There(path, _) => path,
        };
        let kept = LOOKED_AT.with_borrow(|l| l.iter().find(|(p, _)| p == path).map(|(_, pixels)| pixels.clone()));
        if let Some(pixels) = kept {
            return Ok(pixels);
        }
        let read = std::fs::read(path).ok().and_then(|bytes| png(&bytes, String::new()));
        let Some(Picture { held: Held::Here(pixels), width, height, .. }) = read else {
            return err(format!("cannot read {} back from {}", self.name, path.display()));
        };
        if (width, height) != (self.width, self.height) {
            return err(format!("{} changed after it was made", path.display()));
        }
        LOOKED_AT.with_borrow_mut(|l| {
            l.truncate(KEPT - 1);
            l.push_front((path.clone(), pixels.clone()));
        });
        Ok(pixels)
    }
}

/// An image for each PNG in a folder, by name. They take the folder over, and
/// it is deleted with the last of them. A film's worth would not fit in
/// memory, so each is read when a program looks at it.
pub fn stills(folder: PathBuf) -> Result<Vec<Value>> {
    let folder = Rc::new(Folder(folder));
    let broken = |e: std::io::Error| Error::new(format!("cannot read {}: {e}", folder.0.display()), 0);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder.0).map_err(broken)?.flatten().map(|e| e.path()).collect();
    paths.sort();
    let one = |path: PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = std::io::BufReader::new(std::fs::File::open(&path).map_err(broken)?);
        let size = png::Decoder::new(file).read_info().ok().map(|r| (r.info().width, r.info().height));
        let Some((width, height)) = size else { return err(format!("cannot decode {}", path.display())) };
        let held = Held::There(path, folder.clone());
        Ok(Value::object(Image::whole(Picture::held(name, width as usize, height as usize, held))))
    };
    paths.into_iter().map(one).collect()
}

/// A picture, or a rectangle of one. Taking a rectangle copies nothing.
#[derive(Clone)]
pub(crate) struct Image {
    of: Rc<Picture>,
    /// Left, top, right and bottom in the picture.
    area: Option<[usize; 4]>,
    /// What a detector claimed about this rectangle.
    seen: Option<Rc<Seen>>,
}

/// A detector's claim. The score is the probability that it is right only when
/// the detector says it is calibrated.
struct Seen {
    label: Rc<str>,
    score: f64,
    calibrated: bool,
    via: Rc<str>,
}

impl Seen {
    fn present(&self) -> String {
        let kind = if self.calibrated { "bernoulli" } else { "score" };
        format!("{kind}({:.2}) via {}", self.score, self.via)
    }

    fn attr(&self, name: &str) -> Option<Value> {
        match name {
            "label" => Some(Value::str(&*self.label)),
            "score" => Some(Value::Num(self.score)),
            _ => None,
        }
    }
}

impl Image {
    fn whole(of: Picture) -> Image {
        Image { of: Rc::new(of), area: None, seen: None }
    }

    /// What the view holds, however it was stored and wherever it was cut from.
    fn digest(&self) -> Result<Rc<str>> {
        let whole = self.size() == (self.of.width, self.of.height);
        if let (true, Some(d)) = (whole, self.of.digest.get()) {
            return Ok(d.clone());
        }
        let (w, h) = self.size();
        let mut hash = Sha256::new();
        hash.update((w as u64).to_be_bytes());
        hash.update((h as u64).to_be_bytes());
        hash.update(self.all()?.iter().flat_map(|c| c.0).collect::<Vec<u8>>());
        let digest: Rc<str> = format!("{:x}", hash.finalize()).into();
        Ok(if whole { self.of.digest.get_or_init(|| digest).clone() } else { digest })
    }

    /// The view as a file.
    fn encoded(&self) -> Result<Encoded> {
        if let (None, Some(file)) = (self.area, &self.of.file) {
            let mime = if file.starts_with(&[0xff, 0xd8]) { "image/jpeg" } else { "image/png" };
            return Ok(Encoded { mime, bytes: file.clone() });
        }
        Ok(Encoded { mime: "image/png", bytes: self.png()? })
    }

    fn png(&self) -> Result<Vec<u8>> {
        let (w, h) = self.size();
        let broken = |e: png::EncodingError| Error::new(format!("cannot write a PNG of {}: {e}", self.of.name), 0);
        let mut bytes = vec![];
        let mut encoder = png::Encoder::new(&mut bytes, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(broken)?;
        let data: Vec<u8> = self.all()?.iter().flat_map(|c| c.0).collect();
        writer.write_image_data(&data).and_then(|()| writer.finish()).map_err(broken)?;
        Ok(bytes)
    }

    /// `Fs` writes text, so an image goes to the real disk or nowhere.
    fn save(&self, host: &dyn Host, path: &str) -> Result<Value> {
        if !path.to_lowercase().ends_with(".png") {
            return Err(Error::new(format!("an image saves as PNG, and '{path}' does not end in .png"), 0));
        }
        if cfg!(not(feature = "native")) {
            return err(format!("could not write {path}: a browser has no disk to save an image on"));
        }
        if host.provided("Fs") {
            return err("save writes to the real disk, and a layer answers Fs here");
        }
        let at = crate::host::expand(path);
        let made = at.parent().map_or(Ok(()), std::fs::create_dir_all);
        let bytes = self.png()?;
        made.and_then(|()| std::fs::write(&at, bytes))
            .map_err(|e| Error::new(format!("could not write {path}: {}", crate::host::reason(&e)), 0))?;
        Ok(Value::Nil)
    }

    fn area(&self) -> [usize; 4] {
        self.area.unwrap_or([0, 0, self.of.width, self.of.height])
    }

    fn size(&self) -> (usize, usize) {
        let [x0, y0, x1, y1] = self.area();
        (x1 - x0, y1 - y0)
    }

    /// The pixels of a part of this view, row by row.
    fn part(&self, xs: (usize, usize), ys: (usize, usize)) -> Result<Vec<Colour>> {
        let [x0, y0, ..] = self.area();
        let pixels = self.of.pixels()?;
        let row = |y: usize| {
            let start = (y0 + y) * self.of.width + x0;
            &pixels[start + xs.0..start + xs.1]
        };
        Ok((ys.0..ys.1).flat_map(row).copied().collect())
    }

    fn all(&self) -> Result<Vec<Colour>> {
        let (w, h) = self.size();
        self.part((0, w), (0, h))
    }
}

impl Object for Image {
    fn type_name(&self) -> &str {
        if self.seen.is_some() { "Region" } else { "Image" }
    }

    fn present(&self) -> String {
        if let Some(seen) = &self.seen {
            let [x0, y0, x1, y1] = self.area();
            return format!("<{} {x0},{y0} {x1},{y1}> ~ {}", seen.label, seen.present());
        }
        match self.area {
            Some([x0, y0, x1, y1]) => format!("<image {}[{x0},{y0} {x1},{y1}]>", self.of.name),
            None => format!("<image {}>", self.of.name),
        }
    }

    fn attr(&self, name: &str) -> Option<Value> {
        let (w, h) = self.size();
        let n = match name {
            "width" => w,
            "height" => h,
            "x" => self.area()[0],
            "y" => self.area()[1],
            _ => return self.seen.as_ref()?.attr(name),
        };
        Some(Value::Num(n as f64))
    }

    fn method(&self, host: &mut dyn Host, name: &str, args: &[Value]) -> Result<Value> {
        match (name, args) {
            ("save", [path]) => self.save(host, path.as_str()?),
            ("pixels", []) => Ok(Value::list(self.all()?.into_iter().map(Value::object).collect())),
            ("near", [other, within]) => {
                let (other, within) = (other.downcast::<Image>()?, within.as_num()?);
                let ((w, h), (ow, oh)) = (self.size(), other.size());
                if (w, h) != (ow, oh) {
                    return err(format!("near wants images of one size, got {w}x{h} and {ow}x{oh}"));
                }
                let same = self.all()?.iter().zip(&other.all()?).all(|(a, b)| f64::from(a.distance(b)) <= within);
                Ok(Value::Bool(same))
            }
            _ => err(format!("{} has no method '{name}'", self.present())),
        }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        let other = other.as_any().downcast_ref::<Image>();
        other.is_some_and(|o| Rc::ptr_eq(&o.of, &self.of) && o.area() == self.area())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Where a file is, whatever folder the program moves to later.
fn settled(path: &str) -> PathBuf {
    let at = crate::host::expand(path);
    std::path::absolute(&at).unwrap_or(at)
}

/// A picture from a file. The first bytes say which kind it is, whatever the
/// file is called.
pub fn image(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let path = a[0].as_str()?;
    if !m.world("Fs", "exists", a)?.as_bool()? {
        return err(format!("no such image file: {path}"));
    }
    let bytes: Vec<u8> = m.world("Fs", "read_bytes", a)?.to_nums()?.into_iter().map(|b| b as u8).collect();
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let read = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => png(&bytes, name),
        [0xff, 0xd8, ..] => jpeg(&bytes, name),
        _ => pixmap(&bytes, name),
    };
    // A camera's own data may ask for the picture to be turned, and a reader
    // that obeys would see other coordinates than the program does.
    let turned = bytes.windows(6).any(|w| w == b"Exif\0\0");
    let common = matches!(bytes.as_slice(), [0x89, b'P', ..] | [0xff, 0xd8, ..]) && !turned;
    match read {
        Some(of) => {
            let path = (!m.provides("Fs")).then(|| settled(path));
            Ok(Value::object(Image::whole(Picture { path, file: common.then_some(bytes), ..of })))
        }
        None => Err(Error::new(format!("cannot decode {path}"), 0).hint("an image is a PNG, a JPEG or an 8-bit PPM")),
    }
}

fn png(bytes: &[u8], name: String) -> Option<Picture> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    data.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => data.chunks_exact(4).map(|c| Colour([c[0], c[1], c[2], c[3]])).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).map(|c| Colour([c[0], c[0], c[0], c[1]])).collect(),
        _ => return None,
    };
    Some(Picture::new(name, info.width as usize, info.height as usize, pixels))
}

fn jpeg(bytes: &[u8], name: String) -> Option<Picture> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let data = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    let pixels: Vec<Colour> = data.chunks_exact(3).map(|c| Colour([c[0], c[1], c[2], 255])).collect();
    (pixels.len() == width * height).then(|| Picture::new(name, width, height, pixels))
}

fn pixmap(bytes: &[u8], name: String) -> Option<Picture> {
    let mut at = 0;
    let mut word = || {
        loop {
            match bytes.get(at)? {
                b'#' => at += bytes[at..].iter().position(|b| *b == b'\n')?,
                b if b.is_ascii_whitespace() => at += 1,
                _ => break,
            }
        }
        let len = bytes[at..].iter().position(u8::is_ascii_whitespace).unwrap_or(bytes.len() - at);
        at += len;
        std::str::from_utf8(&bytes[at - len..at]).ok()
    };
    let kind = word()?;
    let mut number = || word()?.parse::<usize>().ok();
    let (width, height, most) = (number()?, number()?, number()?);
    let count = width.checked_mul(height)?.checked_mul(3)?;
    if !(1..=255).contains(&most) || count == 0 || count > 1 << 31 {
        return None;
    }
    let channels: Vec<usize> = match kind {
        "P3" => (0..count).map(|_| number()).collect::<Option<_>>()?,
        // One byte of space parts the header from the pixels.
        "P6" => bytes.get(at + 1..at + 1 + count)?.iter().map(|b| usize::from(*b)).collect(),
        _ => return None,
    };
    let channel = |v: usize| (v.min(most) * 255 / most) as u8;
    let pixels = channels.chunks(3).map(|c| Colour([channel(c[0]), channel(c[1]), channel(c[2]), 255])).collect();
    Some(Picture::new(name, width, height, pixels))
}

/// Every pixel from a function of its position.
pub fn paint(m: &mut Machine, a: &[Value]) -> Result<Value> {
    let width = whole(m, &a[0], "paint wants a whole width")?;
    let height = whole(m, &a[1], "paint wants a whole height")?;
    if width < 1 || height < 1 {
        return err("paint wants a width and a height of at least 1");
    }
    let mut pixels = vec![];
    for y in 0..height {
        for x in 0..width {
            let v = m.call_value(&a[2], &[Value::Num(x as f64), Value::Num(y as f64)])?;
            let Ok(c) = v.downcast::<Colour>() else {
                let shown = m.pretty(&v);
                return err(format!("paint's function returned {shown} at {x},{y}, not a Colour"));
            };
            pixels.push(*c);
        }
    }
    Ok(Value::object(Image::whole(Picture::new(format!("{width}x{height}"), width, height, pixels))))
}

impl Machine {
    /// `image[x, y]`, where either side may be a slice. `axes` holds the two
    /// ends of x and then of y, and `spans` has a bit for each side that is a
    /// slice.
    pub(crate) fn pick(&mut self, v: &Value, axes: &[Value], spans: u8) -> Result<Value> {
        let Ok(image) = v.downcast::<Image>() else {
            let shown = self.pretty(v);
            return err(format!("cannot read pixels out of {shown}"));
        };
        let (w, h) = image.size();
        let xs = self.span(&axes[0], &axes[1], spans & 1 != 0, w, "x")?;
        let ys = self.span(&axes[2], &axes[3], spans & 2 != 0, h, "y")?;
        if spans == 3 {
            let [x0, y0, ..] = image.area();
            let area = Some([x0 + xs.0, y0 + ys.0, x0 + xs.1, y0 + ys.1]);
            return Ok(Value::object(Image { of: image.of.clone(), area, seen: None }));
        }
        // An axis given as one position drops out of the result.
        let mut line: Vec<Value> = image.part(xs, ys)?.into_iter().map(Value::object).collect();
        Ok(if spans == 0 { line.swap_remove(0) } else { Value::list(line) })
    }

    fn span(&mut self, a: &Value, b: &Value, slice: bool, extent: usize, axis: &str) -> Result<(usize, usize)> {
        if slice {
            return self.cut(a, b, extent);
        }
        // A pixel at 1.5 is a question about resampling, and the program
        // should ask it out loud.
        let n = a.as_num()?;
        if n.fract() != 0.0 {
            return Err(Error::new(format!("{axis} must be a whole number, got {}", number(n)), 0)
                .hint(format!("floor({axis})")));
        }
        let at = if n < 0.0 { n + extent as f64 } else { n };
        if !(0.0..extent as f64).contains(&at) {
            return err(format!("{axis} {} out of range for extent {extent}", number(n)));
        }
        Ok((at as usize, at as usize + 1))
    }
}

/// How two images that are not near each other differ, since their file names
/// would tell a reader nothing.
pub fn difference(a: &Value, b: &Value, within: &Value) -> Option<String> {
    let (a, b) = (a.downcast::<Image>().ok()?, b.downcast::<Image>().ok()?);
    let within = within.as_num().unwrap_or(0.0);
    let (left, right) = (a.all().ok()?, b.all().ok()?);
    let gaps = left.iter().zip(&right).enumerate().map(|(i, (p, q))| (i, p, q, p.distance(q)));
    let differ: Vec<_> = gaps.filter(|g| f64::from(g.3) > within).collect();
    let most = differ.iter().map(|g| g.3).max()?;
    let (i, p, q, _) = differ.iter().find(|g| g.3 == most)?;
    let (w, h) = a.size();
    Some(format!(
        "  {} of {} pixels differ by more than {}\n  worst at {},{}: {} against {}",
        differ.len(),
        w * h,
        number(within),
        i % w,
        i / w,
        p.hex(),
        q.hex()
    ))
}
