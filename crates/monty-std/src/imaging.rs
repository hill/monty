//! The native half of `imaging`. The package keeps the size of a pixel beside
//! the numbers, so everything here is in pixels.

mod draw;
mod file;
mod filter;
mod measure;
mod morph;
mod plane;
mod profile;
#[cfg(test)]
mod tests;
mod threshold;

use crate::stats::{elements, fail, need, record};
use monty_vm::native::{NativeFn, Package};
use monty_vm::value::{Dist, DistSamples, Object};
use monty_vm::{Error, Result, Value};
use morph::{Element, Shape};
use plane::{holds, Bits, Marks, Plane};
use std::any::Any;
use std::rc::Rc;

pub static PACKAGE: Package = Package {
    name: "imaging",
    source: include_str!("../packages/imaging.mt"),
    through: &["_open", "_stack", "_about", "pixel_size"],
    natives: &[
        ("_open", (|host, a| {
            let path = a[0].as_str()?;
            let mut file = file::Reader::open(host, &a[0])?;
            file.seek(path, a[1].as_count("a page")?)?;
            file.read(path, channel(&a[2])?).map(value)
        }) as NativeFn),
        ("_stack", |host, a| {
            let path = a[0].as_str()?;
            let mut file = file::Reader::open(host, &a[0])?;
            let mut out = vec![value(file.read(path, channel(&a[1])?)?)];
            while let file::Reader::Tiff(d) = &mut file {
                if !d.more_images() {
                    break;
                }
                d.next_image().map_err(|e| Error::new(format!("cannot decode {path}: {e}"), 0))?;
                out.push(value(file.read(path, channel(&a[1])?)?));
            }
            Ok(Value::list(out))
        }),
        ("_about", |host, a| {
            let path = a[0].as_str()?;
            let mut file = file::Reader::open(host, &a[0])?;
            let about = file.about(path)?;
            let pages = file.pages(path)?;
            let found = [about.width, about.height, pages, about.channels, about.bits];
            Ok(record(&["width", "height", "pages", "channels", "bits"], found.map(count).to_vec()))
        }),
        ("pixel_size", |host, a| {
            let path = a[0].as_str()?;
            Ok(Value::opt(file::Reader::open(host, &a[0])?.pixel_size(path)?.map(Value::Num)))
        }),
        ("_save", |_, a| {
            let pages = elements(&a[0])?;
            let pages: Vec<&Plane> = pages.iter().map(plane).collect::<Result<_>>()?;
            if pages.is_empty() {
                return fail("there are no pages to save");
            }
            let pixel = if let Value::Missing = a[2] { None } else { Some(a[2].as_num()?) };
            file::save(a[1].as_str()?, &pages, pixel)?;
            Ok(Value::Nil)
        }),
        ("_channel", |_, a| {
            let Some(p) = monty_vm::pixels(&a[0])? else { return fail("a channel comes from an image") };
            let pick = |f: fn(&[u8; 4]) -> f64| Plane::new(p.width, p.height, p.rgba.iter().map(f).collect()).map(value);
            match a[1].as_str()? {
                "red" => pick(|c| c[0].into()),
                "green" => pick(|c| c[1].into()),
                "blue" => pick(|c| c[2].into()),
                "alpha" => pick(|c| c[3].into()),
                _ => pick(|c| 0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2])),
            }
        }),
        ("_from_rows", |_, a| {
            let rows: Vec<Vec<f64>> = elements(&a[0])?.iter().map(Value::to_nums).collect::<Result<_>>()?;
            let width = rows.first().map_or(0, Vec::len);
            if let Some(i) = rows.iter().position(|r| r.len() != width) {
                return fail(format!("row 0 has {width} values and row {i} has {}", rows[i].len()));
            }
            Plane::new(width, rows.len(), rows.concat()).map(value)
        }),
        ("_blank", |_, a| {
            let (w, h) = (a[0].as_count("a width")?, a[1].as_count("a height")?);
            let n = holds(w, h)?;
            Plane::new(w, h, vec![a[2].as_num()?; n]).map(value)
        }),
        ("_draw", |host, a| {
            let (w, h) = (a[0].as_count("a width")?, a[1].as_count("a height")?);
            holds(w, h)?;
            let mut data = vec![];
            for y in 0..h {
                for x in 0..w {
                    data.push(host.call(&a[2], &[count(x), count(y)])?.as_num()?);
                }
            }
            Plane::new(w, h, data).map(value)
        }),
        ("_ellipse", |_, a| {
            let v = a[1..7].iter().map(Value::as_num).collect::<Result<Vec<_>>>()?;
            if !(v[2] > 0.0 && v[3] > 0.0) {
                return fail("an ellipse has two radii above 0");
            }
            let p = draw::ellipse(plane(&a[0])?, (v[0], v[1]), (v[2], v[3]), v[4], v[5]);
            Plane::new(p.width, p.height, p.data).map(value)
        }),
        ("_noise", |host, a| {
            let (p, sd) = (plane(&a[0])?, least(&a[1], 0.0, "the spread of noise")?);
            let mut spare = None;
            let mut normal = || {
                spare.take().unwrap_or_else(|| {
                    let r = (-2.0 * (1.0 - host.random()).ln()).sqrt();
                    let (sin, cos) = (std::f64::consts::TAU * host.random()).sin_cos();
                    spare = Some(r * sin);
                    r * cos
                })
            };
            let data = p.data.iter().map(|v| v + sd * normal()).collect();
            Plane::new(p.width, p.height, data).map(value)
        }),
        ("_shot_noise", |host, a| {
            let p = plane(&a[0])?;
            if p.range().0 < 0.0 {
                return fail("shot noise is a count of photons, so every value has to be at least 0");
            }
            let data = p.data.iter().map(|v| draw::poisson(*v, &mut || host.random())).collect();
            Plane::new(p.width, p.height, data).map(value)
        }),
        ("_size", |_, a| {
            let p = plane(&a[0])?;
            Ok(Value::Tuple(Rc::new(vec![count(p.width), count(p.height)])))
        }),
        ("_at", |_, a| {
            let p = plane(&a[0])?;
            let (x, y) = (a[1].as_count("a column")?, a[2].as_count("a row")?);
            if x >= p.width || y >= p.height {
                return fail(format!("{x},{y} is outside an image of {}x{}", p.width, p.height));
            }
            Ok(Value::Num(p.row(y)[x]))
        }),
        ("_values", |_, a| Ok(Value::nums(plane(&a[0])?.data.clone()))),
        ("_summary", |_, a| {
            let p = plane(&a[0])?;
            let ((low, high), (mean, sd)) = (p.range(), p.spread());
            let total = plane::sum(&p.data, |v| v);
            Ok(record(&["min", "max", "mean", "sd", "total"], [low, high, mean, sd, total].map(Value::Num).to_vec()))
        }),
        ("_crop", |_, a| {
            let p = plane(&a[0])?;
            let (x, y) = (a[1].as_count("a column")?, a[2].as_count("a row")?);
            let (w, h) = (a[3].as_count("a width")?, a[4].as_count("a height")?);
            if w == 0 || h == 0 || x.saturating_add(w) > p.width || y.saturating_add(h) > p.height {
                return fail(format!("{w}x{h} from {x},{y} does not fit in an image of {}x{}", p.width, p.height));
            }
            Ok(value(p.crop(x, y, w, h)))
        }),
        ("_pair", |_, a| {
            let (p, q) = (plane(&a[0])?, plane(&a[1])?);
            match a[2].as_str()? {
                "add" => p.with(q, |a, b| a + b),
                "subtract" => p.with(q, |a, b| a - b),
                "multiply" => p.with(q, |a, b| a * b),
                "max" => p.with(q, f64::max),
                _ => match q.data.iter().position(|v| *v == 0.0) {
                    Some(i) => fail(format!("the image to divide by is 0 at {},{}", i % q.width, i / q.width)),
                    None => p.with(q, |a, b| a / b),
                },
            }
            .map(value)
        }),
        ("_linear", |_, a| {
            let (k, c) = (a[1].as_num()?, a[2].as_num()?);
            plane(&a[0])?.map(|v| v * k + c).map(value)
        }),
        ("_clamp", |_, a| {
            let (low, high) = (a[1].as_num()?, a[2].as_num()?);
            if low > high {
                return fail(format!("the lower limit {low} is above the upper one {high}"));
            }
            plane(&a[0])?.map(|v| v.clamp(low, high)).map(value)
        }),
        ("_gaussian", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::gaussian(p, sigma(&a[1], p, true)?)))
        }),
        ("_gradient", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::gradient(p, sigma(&a[1], p, true)?)))
        }),
        ("_laplacian", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::laplacian(p, sigma(&a[1], p, false)?)))
        }),
        ("_median", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::median(p, radius(&a[1], p)? as usize)))
        }),
        ("_mean", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::mean(p, radius(&a[1], p)? as usize)))
        }),
        ("_opening", |_, a| {
            let p = plane(&a[0])?;
            Ok(value(filter::opening(p, radius(&a[1], p)?)))
        }),
        ("_otsu", |_, a| threshold::otsu(plane(&a[0])?).map(Value::Num)),
        ("_li", |_, a| threshold::li(plane(&a[0])?).map(Value::Num)),
        ("_above", |_, a| Ok(value(threshold::above(plane(&a[0])?, a[1].as_num()?)))),
        ("_below", |_, a| Ok(value(threshold::below(plane(&a[0])?, a[1].as_num()?)))),
        ("_above_local", |_, a| {
            let p = plane(&a[0])?;
            let r = radius(&a[1], p)? as usize;
            Ok(value(threshold::above_local(p, r, a[2].as_num()?, a[3].as_num()?)))
        }),
        ("_sweep", |_, a| {
            let limits = crate::stats::nums(&a[1])?;
            need(&limits, 1, "a sweep")?;
            let found = threshold::sweep(plane(&a[0])?, &limits, pixels(&a[2])?);
            let (counts, areas) = found.into_iter().map(|(c, n)| (c as f64, n as f64)).unzip();
            Ok(record(&["count", "pixels"], vec![Value::nums(counts), Value::nums(areas)]))
        }),
        ("_listed", |_, a| a[0].to_nums().map(Value::nums)),
        ("_count", |host, a| {
            let (p, least) = (plane(&a[0])?, pixels(&a[2])?);
            let Value::Dist(limit) = &a[1] else {
                return Ok(Value::Num(threshold::sweep(p, &crate::stats::nums(&Value::nums(vec![a[1].as_num()?]))?, least)[0].0 as f64));
            };
            let DistSamples::Num(limits) = host.draw(limit) else { return fail("a threshold is a number") };
            if limits.iter().any(|l| !l.is_finite()) {
                return fail("some samples of the threshold are not finite numbers");
            }
            let counts = threshold::sweep(p, &limits, least).into_iter().map(|(c, _)| c as f64).collect();
            // The counts keep the threshold's samples, order and weights, so
            // the two still vary together.
            Ok(Value::Dist(Rc::new(Dist {
                cache: Default::default(),
                samples: DistSamples::Num(Rc::new(counts)),
                factors: limit.factors.clone(),
                id: limit.id,
                label: None,
                via: None,
            })))
        }),
        ("_maxima", |_, a| {
            let p = plane(&a[0])?;
            let found = threshold::maxima(p, radius(&a[1], p)?, a[2].as_num()?);
            let part = |f: fn(&(usize, usize, f64)) -> f64| Value::nums(found.iter().map(f).collect());
            Ok(record(&["x", "y", "value"], vec![part(|m| m.0 as f64), part(|m| m.1 as f64), part(|m| m.2)]))
        }),
        ("_distance", |_, a| {
            let (b, k) = (bits(&a[0])?, a[1].as_num()?);
            let mut d = morph::squared_distance(b, false);
            if d[0].is_infinite() {
                return fail("every pixel of this mask is set, so there is no background to be a distance from");
            }
            d.iter_mut().for_each(|d| *d = d.sqrt() * k);
            Plane::new(b.width, b.height, d).map(value)
        }),
        ("_morph", |_, a| {
            let (b, r) = (bits(&a[0])?, length(&a[1])?);
            let shape = match a[2].as_str()? {
                "square" => Shape::Square,
                "diamond" => Shape::Diamond,
                _ => Shape::Disc,
            };
            Ok(value(match a[3].as_str()? {
                "erode" => morph::erode(b, r, shape),
                "dilate" => morph::dilate(b, r, shape),
                "opening" => morph::dilate(&morph::erode(b, r, shape), r, shape),
                _ => morph::erode(&morph::dilate(b, r, shape), r, shape),
            }))
        }),
        ("_element", |_, a| {
            let rows: Vec<Vec<f64>> = elements(&a[1])?.iter().map(Value::to_nums).collect::<Result<_>>()?;
            let (b, element) = (bits(&a[0])?, Element::new(&rows)?);
            Ok(value(if a[2].as_bool()? { element.dilate(b) } else { element.erode(b) }))
        }),
        ("_combine", |_, a| {
            let (p, q) = (bits(&a[0])?, bits(&a[1])?);
            match a[2].as_str()? {
                "both" => p.with(q, |a, b| a && b),
                "either" => p.with(q, |a, b| a || b),
                _ => p.with(q, |a, b| a && !b),
            }
            .map(value)
        }),
        ("_inverse", |_, a| Ok(value(bits(&a[0])?.not()))),
        ("_set", |_, a| Ok(count(bits(&a[0])?.count()))),
        ("_bits_size", |_, a| {
            let b = bits(&a[0])?;
            Ok(Value::Tuple(Rc::new(vec![count(b.width), count(b.height)])))
        }),
        ("_is_set", |_, a| {
            let b = bits(&a[0])?;
            let (x, y) = (a[1].as_count("a column")?, a[2].as_count("a row")?);
            if x >= b.width || y >= b.height {
                return fail(format!("{x},{y} is outside a mask of {}x{}", b.width, b.height));
            }
            Ok(Value::Bool(b.data[y * b.width + x]))
        }),
        ("_fill_holes", |_, a| {
            let most = if let Value::Missing = a[1] { f64::MAX } else { a[1].as_num()? * (1.0 + 1e-9) };
            Ok(value(morph::fill_holes(bits(&a[0])?, most)))
        }),
        ("_label", |_, a| Ok(value(morph::label(bits(&a[0])?, a[1].as_bool()?)))),
        ("_split", |_, a| Ok(value(morph::split(bits(&a[0])?, length(&a[1])?)))),
        ("_watershed", |_, a| {
            let inside = if let Value::Missing = a[2] { None } else { Some(bits(&a[2])?) };
            morph::watershed(plane(&a[0])?, marks(&a[1])?, inside).map(value)
        }),
        ("_count_marks", |_, a| {
            let m = marks(&a[0])?;
            let mut seen = vec![false; m.most + 1];
            m.data.iter().for_each(|m| seen[*m as usize] = true);
            Ok(count(seen[1..].iter().filter(|s| **s).count()))
        }),
        ("_keep", |_, a| {
            let wanted: Vec<usize> =
                elements(&a[1])?.iter().map(|v| v.as_count("an object's number")).collect::<Result<_>>()?;
            morph::keep(marks(&a[0])?, &wanted).map(value)
        }),
        ("_marked", |_, a| {
            let m = marks(&a[0])?;
            Ok(value(Bits { width: m.width, height: m.height, data: m.data.iter().map(|m| *m > 0).collect() }))
        }),
        ("_mark_at", |_, a| {
            let m = marks(&a[0])?;
            let (x, y) = (a[1].as_count("a column")?, a[2].as_count("a row")?);
            if x >= m.width || y >= m.height {
                return fail(format!("{x},{y} is outside an image of {}x{}", m.width, m.height));
            }
            Ok(Value::Num(m.data[y * m.width + x].into()))
        }),
        ("_seeds", |_, a| {
            let (w, h) = (a[0].as_count("a width")?, a[1].as_count("a height")?);
            let mut data = vec![0u32; holds(w, h)?];
            let (xs, ys) = (a[2].to_nums()?, a[3].to_nums()?);
            for (i, (x, y)) in xs.iter().zip(&ys).enumerate() {
                let (x, y) = (x.round(), y.round());
                if !(0.0..w as f64).contains(&x) || !(0.0..h as f64).contains(&y) {
                    return fail(format!("the seed at pixel {x},{y} is outside an image of {w}x{h}"));
                }
                data[y as usize * w + x as usize] = i as u32 + 1;
            }
            Ok(value(Marks { width: w, height: h, data, most: xs.len() }))
        }),
        ("_measure", |_, a| {
            let p = if let Value::Missing = a[1] { None } else { Some(plane(&a[1])?) };
            Ok(columns(&measure::objects(marks(&a[0])?, p)?))
        }),
        ("_picture", |_, a| {
            let p = plane(&a[0])?;
            let auto = draw::limits(p, share(&a[3])?);
            let end = |v: &Value, auto| if let Value::Missing = v { Ok(auto) } else { v.as_num() };
            image(draw::picture(p, (end(&a[1], auto.0)?, end(&a[2], auto.1)?)))
        }),
        ("_composite", |_, a| {
            let part = |v: &'_ Value| if let Value::Missing = v { Ok(None) } else { plane(v).cloned().map(Some) };
            let parts = [part(&a[0])?, part(&a[1])?, part(&a[2])?];
            image(draw::composite([parts[0].as_ref(), parts[1].as_ref(), parts[2].as_ref()], share(&a[3])?)?)
        }),
        ("_bits_picture", |_, a| {
            let b = bits(&a[0])?;
            let shade = |b: &bool| if *b { [255; 4] } else { [0, 0, 0, 255] };
            image(monty_vm::Pixels { width: b.width, height: b.height, rgba: b.data.iter().map(shade).collect() })
        }),
        ("_overlay", |_, a| {
            let m = marks(&a[0])?;
            let Some(mut under) = monty_vm::pixels(&a[1])? else { return fail("an overlay is drawn on an image") };
            let names = if a[2].as_bool()? {
                measure::objects(m, None)?.iter().map(|o| (o.label, o.x, o.y)).collect()
            } else {
                vec![]
            };
            draw::overlay(m, &mut under, &names)?;
            image(under)
        }),
        ("_profile", |_, a| {
            let v = a[1..5].iter().map(Value::as_num).collect::<Result<Vec<_>>>()?;
            let (at, values) = profile::line(plane(&a[0])?, (v[0], v[1]), (v[2], v[3]), wide(&a[5])?)?;
            Ok(record(&["at", "value"], vec![Value::nums(at), Value::nums(values)]))
        }),
        ("_along", |_, a| {
            let p = plane(&a[0])?;
            let down = a[1].as_bool()?;
            let extent = if down { p.width } else { p.height };
            let end = |v: &Value, all: usize| {
                if let Value::Missing = v { Ok(all as f64) } else { v.as_num().map(f64::round) }
            };
            let (from, to) = (end(&a[2], 0)?, end(&a[3], extent)?);
            if !(from >= 0.0 && from < to && to <= extent as f64) {
                return fail(format!("a lane from pixel {from} to {to} does not fit in 0 to {extent}"));
            }
            let (from, to) = (from as usize, to as usize);
            Ok(Value::nums(if down { profile::down(p, from, to) } else { profile::across(p, from, to) }))
        }),
        ("_peaks", |_, a| {
            let v = crate::stats::nums(&a[0])?;
            let height = if let Value::Missing = a[2] { f64::NEG_INFINITY } else { a[2].as_num()? };
            let found = profile::peaks(&v, least(&a[1], 0.0, "a prominence")?, height, wide(&a[3])?);
            let part = |f: fn(&profile::Peak) -> f64| Value::nums(found.iter().map(f).collect());
            let columns = vec![
                part(|p| p.at as f64),
                part(|p| p.value),
                part(|p| p.prominence),
                part(|p| p.right - p.left),
                part(|p| p.left),
                part(|p| p.right),
            ];
            Ok(record(&["at", "value", "prominence", "width", "left", "right"], columns))
        }),
        ("_bands", |_, a| {
            let v = crate::stats::nums(&a[0])?;
            let found = profile::bands(&v, least(&a[1], 0.0, "a prominence")?, length(&a[2])?.max(1.0) as usize);
            let part = |f: fn(&profile::Band) -> f64| Value::nums(found.iter().map(f).collect());
            let columns = vec![
                part(|b| b.at),
                part(|b| b.height),
                part(|b| b.width),
                part(|b| b.amount),
                part(|b| b.left as f64),
                part(|b| b.right as f64),
            ];
            Ok(record(&["at", "height", "width", "amount", "left", "right"], columns))
        }),
        ("_pearson", |_, a| measure::pearson(plane(&a[0])?, plane(&a[1])?, mask(&a[2])?).map(Value::Num)),
        ("_manders", |_, a| {
            let limits = (a[2].as_num()?, a[3].as_num()?);
            let (first, second) = measure::manders(plane(&a[0])?, plane(&a[1])?, limits, mask(&a[4])?)?;
            Ok(record(&["first", "second"], vec![Value::Num(first), Value::Num(second)]))
        }),
    ],
};

fn image(p: monty_vm::Pixels) -> Result<Value> {
    let name = format!("{}x{}", p.width, p.height);
    monty_vm::picture(&name, p)
}

fn count(n: usize) -> Value {
    Value::Num(n as f64)
}

fn value(o: impl Object) -> Value {
    Value::object(o)
}

fn plane(v: &Value) -> Result<&Plane> {
    v.downcast()
}

fn bits(v: &Value) -> Result<&Bits> {
    v.downcast()
}

fn marks(v: &Value) -> Result<&Marks> {
    v.downcast()
}

fn mask(v: &Value) -> Result<Option<&Bits>> {
    if let Value::Missing = v { Ok(None) } else { bits(v).map(Some) }
}

fn channel(v: &Value) -> Result<Option<usize>> {
    if let Value::Missing = v { Ok(None) } else { v.as_count("a channel").map(Some) }
}

fn least(v: &Value, low: f64, what: &str) -> Result<f64> {
    let n = v.as_num()?;
    if n >= low && n.is_finite() { Ok(n) } else { fail(format!("{what} is at least {low}, and this is {n}")) }
}

fn share(v: &Value) -> Result<f64> {
    let n = v.as_num()?;
    if (0.0..1.0).contains(&n) { Ok(n) } else { fail(format!("the share of pixels to clip is from 0 up to 1, and this is {n}")) }
}

/// A length in pixels. One worked out as 0.3 / 0.1 is a hair under 3, and a
/// radius that lost its last pixel to rounding would surprise anybody.
fn length(v: &Value) -> Result<f64> {
    let n = least(v, 0.0, "a length in pixels")?;
    let near = n.round();
    Ok(if (n - near).abs() < 1e-9 * near.max(1.0) { near } else { n })
}

fn radius(v: &Value, p: &Plane) -> Result<f64> {
    let r = length(v)?;
    let most = p.width.max(p.height);
    if r <= most as f64 {
        Ok(r)
    } else {
        fail(format!("a radius of {r} pixels is more than an image of {}x{} holds", p.width, p.height))
    }
}

fn sigma(v: &Value, p: &Plane, zero: bool) -> Result<f64> {
    let s = radius(v, p)?;
    if s == 0.0 && zero || s >= 0.1 {
        Ok(s)
    } else {
        fail(format!("a sigma of {s} pixels is too narrow for the pixels to show, so use at least 0.1"))
    }
}

/// A count of pixels, from an area that rounding may have moved.
fn pixels(v: &Value) -> Result<usize> {
    Ok(length(v)?.ceil() as usize)
}

/// A width in whole pixels, of at least 1.
fn wide(v: &Value) -> Result<usize> {
    Ok(length(v)?.round().max(1.0) as usize)
}

fn columns(found: &[measure::Found]) -> Value {
    type Part = (&'static str, fn(&measure::Found) -> f64);
    const PARTS: &[Part] = &[
        ("label", |o| o.label as f64),
        ("area", |o| o.area),
        ("x", |o| o.x),
        ("y", |o| o.y),
        ("left", |o| o.left as f64),
        ("top", |o| o.top as f64),
        ("right", |o| o.right as f64),
        ("bottom", |o| o.bottom as f64),
        ("perimeter", |o| o.perimeter),
        ("circularity", |o| o.circularity),
        ("major", |o| o.major),
        ("minor", |o| o.minor),
        ("eccentricity", |o| o.eccentricity),
        ("orientation", |o| o.orientation),
        ("total", |o| o.total),
        ("max", |o| o.greatest),
    ];
    let mut names: Vec<&str> = PARTS.iter().map(|p| p.0).collect();
    let mut values: Vec<Value> = PARTS.iter().map(|(_, f)| Value::nums(found.iter().map(f).collect())).collect();
    names.push("touches_edge");
    values.push(Value::list(found.iter().map(|o| Value::Bool(o.edge)).collect()));
    record(&names, values)
}

macro_rules! object {
    ($kind:ty, $name:literal, $say:expr) => {
        impl Object for $kind {
            fn type_name(&self) -> &str {
                $name
            }

            fn present(&self) -> String {
                let say: fn(&$kind) -> String = $say;
                format!("<{}x{} {}>", self.width, self.height, say(self))
            }

            fn equals(&self, other: &dyn Object) -> bool {
                other.as_any().downcast_ref::<$kind>() == Some(self)
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }
    };
}

object!(Plane, "Plane", |p| {
    let (low, high) = p.range();
    format!("from {low} to {high}")
});
object!(Bits, "Bits", |b| format!("with {} set", b.count()));
object!(Marks, "Marks", |m| format!("numbered to {}", m.most));
