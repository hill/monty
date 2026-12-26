//! Greyscale PNG and TIFF, with every stored value kept as it is.

use super::plane::{holds, Plane, MOST_PIXELS};
use crate::stats::fail;
use crate::sys::{make_parent, path_of};
use monty_vm::disk::File;
use monty_vm::native::Host;
use monty_vm::{Error, Result, Value};
use std::fmt::Display;
use std::io::{BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::{colortype, Compression, Rational, TiffEncoder};
use tiff::tags::{ResolutionUnit, Tag};
use tiff::ColorType;

pub trait Source: Read + Seek {}
impl<T: Read + Seek> Source for T {}

/// A stack may be larger than memory, so the disk is read as pages are wanted.
fn source(host: &mut dyn Host, path: &Value) -> Result<Box<dyn Source>> {
    if host.provided("Fs") {
        let held = host.op("Fs", "read_bytes", std::slice::from_ref(path))?;
        return Ok(Box::new(Cursor::new(held.to_nums()?.into_iter().map(|b| b as u8).collect::<Vec<u8>>())));
    }
    let name = path.as_str()?;
    let file = File::open(path_of(name)).map_err(|e| Error::new(format!("cannot read {name}: {e}"), 0))?;
    Ok(Box::new(BufReader::with_capacity(1 << 20, file)))
}

pub enum Reader {
    Png(Box<dyn Source>),
    Tiff(Box<Decoder<Box<dyn Source>>>),
}

fn broken(path: &str) -> impl Fn(&dyn Display) -> Error + '_ {
    move |e| Error::new(format!("cannot decode {path}: {e}"), 0)
}

/// What a file holds, before its pixels are read.
pub struct About {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub bits: usize,
}

impl Reader {
    pub fn open(host: &mut dyn Host, path: &Value) -> Result<Reader> {
        let mut from = source(host, path)?;
        let name = path.as_str()?;
        let mut head = [0; 4];
        let mut seen = 0;
        while seen < 4 {
            match from.read(&mut head[seen..]).map_err(|e| broken(name)(&e))? {
                0 => break,
                n => seen += n,
            }
        }
        from.seek(SeekFrom::Start(0)).map_err(|e| broken(name)(&e))?;
        match &head {
            [0x89, b'P', b'N', b'G'] => Ok(Reader::Png(from)),
            [b'I', b'I', 42 | 43, 0] | [b'M', b'M', 0, 42 | 43] => {
                let mut limits = Limits::default();
                limits.decoding_buffer_size = 1 << 31;
                limits.intermediate_buffer_size = 1 << 31;
                limits.ifd_value_size = 1 << 27;
                let open = Decoder::new(from).map_err(|e| broken(name)(&e))?;
                Ok(Reader::Tiff(Box::new(open.with_limits(limits))))
            }
            _ => Err(Error::new(format!("{name} is not a PNG or a TIFF"), 0)
                .hint("imaging.luma(image(path)) reads a JPEG, whose values are only near what was measured")),
        }
    }

    pub fn pages(&mut self, path: &str) -> Result<usize> {
        let Reader::Tiff(d) = self else { return Ok(1) };
        let mut n = 1;
        while d.more_images() {
            d.next_image().map_err(|e| broken(path)(&e))?;
            n += 1;
        }
        Ok(n)
    }

    pub fn seek(&mut self, path: &str, page: usize) -> Result<()> {
        match self {
            Reader::Png(_) if page == 0 => Ok(()),
            Reader::Png(_) => fail(format!("{path} has one page, and there is no page {page}")),
            Reader::Tiff(d) => {
                for n in 0..page {
                    if !d.more_images() {
                        return fail(format!("{path} has {} pages, and there is no page {page}", n + 1));
                    }
                    d.next_image().map_err(|e| broken(path)(&e))?;
                }
                Ok(())
            }
        }
    }

    pub fn about(&mut self, path: &str) -> Result<About> {
        match self {
            Reader::Png(from) => {
                let read = png::Decoder::new(BufReader::new(&mut *from)).read_info().map_err(|e| broken(path)(&e))?;
                let i = read.info();
                let about = About {
                    width: i.width as usize,
                    height: i.height as usize,
                    channels: i.color_type.samples(),
                    bits: i.bit_depth as usize,
                };
                drop(read);
                from.seek(SeekFrom::Start(0)).map_err(|e| broken(path)(&e))?;
                Ok(about)
            }
            Reader::Tiff(d) => {
                let (w, h) = d.dimensions().map_err(|e| broken(path)(&e))?;
                let kind = d.colortype().map_err(|e| broken(path)(&e))?;
                Ok(About {
                    width: w as usize,
                    height: h as usize,
                    channels: usize::from(kind.num_samples()),
                    bits: usize::from(kind.bit_depth()),
                })
            }
        }
    }

    /// One channel of the page the reader is at. Without a channel the page has
    /// to be grey.
    pub fn read(&mut self, path: &str, channel: Option<usize>) -> Result<Plane> {
        let about = self.about(path)?;
        let n = holds(about.width, about.height)?;
        let (data, channels, grey) = match self {
            Reader::Png(from) => read_png(from, path)?,
            Reader::Tiff(d) => read_tiff(d, path, n * about.channels)?,
        };
        if data.len() != n * channels {
            return fail(format!("cannot decode {path}: it holds {} values, not {}", data.len(), n * channels));
        }
        let pick = match channel {
            Some(c) if c < channels => c,
            Some(c) => return fail(format!("{path} has {channels} channel{}, and there is no channel {c}", if channels == 1 { "" } else { "s" })),
            None if grey == 1 || data.chunks_exact(channels).all(|p| p[..grey].iter().all(|v| *v == p[0])) => 0,
            None => {
                return Err(Error::new(format!("{path} has {grey} channels, so say which one to measure"), 0)
                    .hint("imaging.open(path, channel: 1)"));
            }
        };
        let data = if channels == 1 { data } else { data.into_iter().skip(pick).step_by(channels).collect() };
        Plane::new(about.width, about.height, data).map_err(|e| Error::new(format!("{path}: {}", e.message), 0))
    }

    /// Micrometres from one pixel to the next, where the file says.
    pub fn pixel_size(&mut self, path: &str) -> Result<Option<f64>> {
        let Reader::Tiff(d) = self else { return Ok(None) };
        let text = d.find_tag(Tag::ImageDescription).ok().flatten().and_then(|v| v.into_string().ok()).unwrap_or_default();
        if let Some(x) = attribute(&text, "PhysicalSizeX") {
            let unit = attribute(&text, "PhysicalSizeXUnit").unwrap_or("µm");
            let y = attribute(&text, "PhysicalSizeY").unwrap_or(x);
            let (Some(per), Ok(x), Ok(y)) = (micrometres(unit), x.parse::<f64>(), y.parse::<f64>()) else {
                return Ok(None);
            };
            return square(path, x * per, y * per);
        }
        let ratio = |d: &mut Decoder<Box<dyn Source>>, tag| {
            let Ok(Some(v)) = d.find_tag(tag) else { return None };
            let (n, m) = match v {
                tiff::decoder::ifd::Value::Rational(n, m) => (f64::from(n), f64::from(m)),
                v => (v.into_f64().ok()?, 1.0),
            };
            (n > 0.0 && m > 0.0).then_some(m / n)
        };
        let (Some(x), Some(y)) = (ratio(d, Tag::XResolution), ratio(d, Tag::YResolution)) else { return Ok(None) };
        let unit = text.lines().find_map(|l| l.strip_prefix("unit=")).and_then(micrometres);
        let per = match (unit, d.find_tag_unsigned::<u16>(Tag::ResolutionUnit).ok().flatten()) {
            (Some(per), _) => per,
            (None, Some(3)) => 10_000.0,
            (None, Some(2)) => 25_400.0,
            _ => return Ok(None),
        };
        square(path, x * per, y * per)
    }
}

fn square(path: &str, x: f64, y: f64) -> Result<Option<f64>> {
    if !(x > 0.0 && x.is_finite()) {
        return Ok(None);
    }
    if (x - y).abs() > 1e-3 * x {
        return fail(format!("the pixels of {path} are {x} um wide and {y} um high, and this package measures square ones"));
    }
    Ok(Some(x))
}

fn micrometres(unit: &str) -> Option<f64> {
    Some(match unit.trim() {
        "micron" | "um" | "µm" | "\u{3bc}m" | "\\u00B5m" => 1.0,
        "nm" => 0.001,
        "mm" => 1000.0,
        "cm" => 10_000.0,
        "inch" => 25_400.0,
        "m" => 1e6,
        _ => return None,
    })
}

/// The value of an attribute of OME-XML.
fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let rest = xml.split_once(&format!(" {name}=\""))?.1;
    rest.split_once('"').map(|(v, _)| v)
}

type Samples = (Vec<f64>, usize, usize);

/// The values, how many channels there are, and how many of them are colour.
fn read_png(from: &mut dyn Source, path: &str) -> Result<Samples> {
    let mut decoder = png::Decoder::new(BufReader::new(from));
    // Values of fewer than 8 bits are spread over 0 to 255, as every other
    // reader has them, and those of 16 are left alone.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| broken(path)(&e))?;
    let size = reader.output_buffer_size().filter(|n| *n <= MOST_PIXELS * 8);
    let Some(size) = size else { return fail(format!("{path} is too large to read")) };
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data).map_err(|e| broken(path)(&e))?;
    data.truncate(info.buffer_size());
    let values = match info.bit_depth {
        png::BitDepth::Sixteen => data.chunks_exact(2).map(|b| f64::from(u16::from_be_bytes([b[0], b[1]]))).collect(),
        _ => data.into_iter().map(f64::from).collect(),
    };
    let channels = info.color_type.samples();
    Ok((values, channels, if channels > 2 { 3 } else { 1 }))
}

fn read_tiff(d: &mut Decoder<Box<dyn Source>>, path: &str, wanted: usize) -> Result<Samples> {
    let kind = d.colortype().map_err(|e| broken(path)(&e))?;
    if let ColorType::Palette(_) = kind {
        return fail(format!("{path} holds places in a colour table and not values that can be measured"));
    }
    // A sample of under 8 bits comes packed, several to a byte.
    if !matches!(kind.bit_depth(), 8 | 16 | 32 | 64) {
        return fail(format!("{path} has {} bits to a value, and this reads 8, 16, 32 or 64", kind.bit_depth()));
    }
    let mut read = DecodingResult::U8(vec![]);
    d.read_image_to_buffer(&mut read).map_err(|e| broken(path)(&e))?;
    fn wide<T: Copy>(v: Vec<T>, f: impl Fn(T) -> f64) -> Vec<f64> {
        v.into_iter().map(f).collect()
    }
    let mut values = match read {
        DecodingResult::U8(v) => wide(v, f64::from),
        DecodingResult::U16(v) => wide(v, f64::from),
        DecodingResult::U32(v) => wide(v, f64::from),
        DecodingResult::U64(v) => wide(v, |x| x as f64),
        DecodingResult::F16(v) => wide(v, |x| f64::from(x.to_f32())),
        DecodingResult::F32(v) => wide(v, f64::from),
        DecodingResult::F64(v) => v,
        DecodingResult::I8(v) => wide(v, f64::from),
        DecodingResult::I16(v) => wide(v, f64::from),
        DecodingResult::I32(v) => wide(v, f64::from),
        DecodingResult::I64(v) => wide(v, |x| x as f64),
    };
    if values.iter().any(|v| v.fract() == 0.0 && v.abs() > 9_007_199_254_740_992.0) {
        return fail(format!("{path} has whole numbers past 2^53, which a num does not keep exactly"));
    }
    let channels = usize::from(kind.num_samples());
    let planar = d.find_tag_unsigned::<u16>(Tag::PlanarConfiguration).ok().flatten() == Some(2);
    if planar && channels > 1 && values.len() == wanted {
        let n = values.len() / channels;
        values = (0..n).flat_map(|i| (0..channels).map(move |c| c * n + i)).map(|j| values[j]).collect();
    }
    let grey = match kind {
        ColorType::GrayA(_) => 1,
        ColorType::RGBA(_) => 3,
        _ => channels,
    };
    Ok((values, channels, grey))
}

/// The narrowest form that keeps every value.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Byte,
    Word,
    Single,
    Double,
}

fn form(pages: &[&Plane]) -> Form {
    let whole = |most: f64| pages.iter().all(|p| p.whole(most));
    if whole(255.0) {
        Form::Byte
    } else if whole(65535.0) {
        Form::Word
    } else if pages.iter().all(|p| p.data.iter().all(|v| f64::from(*v as f32) == *v)) {
        Form::Single
    } else {
        Form::Double
    }
}

pub fn save(path: &str, pages: &[&Plane], pixel: Option<f64>) -> Result<()> {
    if cfg!(not(feature = "native")) {
        return fail(format!("could not write {path}: a browser has no disk to save an image on"));
    }
    let lower = path.to_lowercase();
    let tiff = lower.ends_with(".tif") || lower.ends_with(".tiff");
    if !tiff && !lower.ends_with(".png") {
        return fail(format!("an image of numbers saves as TIFF or PNG, and '{path}' ends in neither"));
    }
    let form = form(pages);
    if !tiff {
        if pages.len() != 1 {
            return fail("a PNG holds one page, so name the file with .tif");
        }
        if matches!(form, Form::Single | Form::Double) {
            return Err(Error::new("a PNG holds whole numbers from 0 to 65535, and this image has others", 0)
                .hint("save it as .tif, or take a picture() of it to look at"));
        }
        if pixel.is_some() {
            return fail("a pixel size goes in a TIFF, so name the file with .tif");
        }
    }
    let at = path_of(path);
    make_parent(&at)?;
    let cannot = |e: &dyn Display| Error::new(format!("cannot write {path}: {e}"), 0);
    let mut out = BufWriter::new(File::create(&at).map_err(|e| cannot(&e))?);
    if tiff {
        write_tiff(&mut out, pages, form, pixel).map_err(|e| cannot(&e))?;
    } else {
        write_png(&mut out, pages[0], form).map_err(|e| cannot(&e))?;
    }
    out.flush().map_err(|e| cannot(&e))
}

fn write_png(out: &mut impl Write, p: &Plane, form: Form) -> std::result::Result<(), png::EncodingError> {
    let mut encoder = png::Encoder::new(out, p.width as u32, p.height as u32);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_compression(png::Compression::Fast);
    let data: Vec<u8> = if form == Form::Byte {
        encoder.set_depth(png::BitDepth::Eight);
        p.data.iter().map(|v| *v as u8).collect()
    } else {
        encoder.set_depth(png::BitDepth::Sixteen);
        p.data.iter().flat_map(|v| (*v as u16).to_be_bytes()).collect()
    };
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()
}

fn write_tiff(out: &mut (impl Write + Seek), pages: &[&Plane], form: Form, pixel: Option<f64>) -> tiff::TiffResult<()> {
    let mut encoder = TiffEncoder::new(out)?.with_compression(Compression::Uncompressed);
    for p in pages {
        let (w, h) = (p.width as u32, p.height as u32);
        macro_rules! page {
            ($kind:ty, $to:ty) => {{
                let mut image = encoder.new_image::<$kind>(w, h)?;
                if let Some(size) = pixel {
                    // The form ImageJ writes, which other readers also know.
                    let per = Rational { n: 1_000_000, d: (size * 1e6).round().clamp(1.0, 4e9) as u32 };
                    let per_y = Rational { n: per.n, d: per.d };
                    image.resolution_unit(ResolutionUnit::None);
                    image.x_resolution(per);
                    image.y_resolution(per_y);
                    let text = format!("ImageJ=1.54f\nimages={}\nslices={0}\nunit=micron\n", pages.len());
                    image.encoder().write_tag(Tag::ImageDescription, text.as_str())?;
                }
                image.write_data(&p.data.iter().map(|v| *v as $to).collect::<Vec<$to>>())?;
            }};
        }
        match form {
            Form::Byte => page!(colortype::Gray8, u8),
            Form::Word => page!(colortype::Gray16, u16),
            Form::Single => page!(colortype::Gray32Float, f32),
            Form::Double => page!(colortype::Gray64Float, f64),
        }
    }
    Ok(())
}
