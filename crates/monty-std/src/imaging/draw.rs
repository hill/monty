//! Pictures of an image of numbers for a person to look at, and images with a
//! known content to test an analysis on.

use super::plane::{same, Marks, Plane};
use super::threshold::histogram;
use crate::stats::fail;
use monty_vm::{Pixels, Result};
use rayon::prelude::*;

/// The limits that send a share of the pixels to pure black and pure white,
/// half of it to each.
pub fn limits(p: &Plane, clipped: f64) -> (f64, f64) {
    let levels = histogram(p);
    let tail = p.data.len() as f64 * clipped / 2.0;
    fn past<'a>(mut levels: impl Iterator<Item = &'a (f64, f64)>, tail: f64) -> f64 {
        let mut seen = 0.0;
        let found = levels.find(|(_, n)| {
            seen += n;
            seen > tail
        });
        found.map_or(0.0, |l| l.0)
    }
    (past(levels.iter(), tail), past(levels.iter().rev(), tail))
}

fn shade(v: f64, (low, high): (f64, f64)) -> u8 {
    if high > low { ((v - low) / (high - low) * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 }
}

pub fn picture(p: &Plane, ends: (f64, f64)) -> Pixels {
    let grey = |v: &f64| {
        let s = shade(*v, ends);
        [s, s, s, 255]
    };
    Pixels { width: p.width, height: p.height, rgba: p.data.par_iter().map(grey).collect() }
}

/// Up to three channels as red, green and blue, each stretched by itself.
pub fn composite(parts: [Option<&Plane>; 3], clipped: f64) -> Result<Pixels> {
    let Some(first) = parts.iter().flatten().next() else { return fail("a composite wants at least one channel") };
    let mut rgba = vec![[0, 0, 0, 255]; first.data.len()];
    for (i, p) in parts.iter().enumerate() {
        let Some(p) = p else { continue };
        same((first.width, first.height), (p.width, p.height))?;
        let ends = limits(p, clipped);
        rgba.par_iter_mut().zip(&p.data).for_each(|(c, v)| c[i] = shade(*v, ends));
    }
    Ok(Pixels { width: first.width, height: first.height, rgba })
}

/// Colours far apart for neighbouring numbers, by turning the hue through the
/// golden angle.
fn colour(label: u32) -> [u8; 4] {
    let hue = (f64::from(label) * 0.618_033_988_749_895).fract() * 6.0;
    let ramp = |shift: f64| {
        let k = (hue + shift) % 6.0;
        (255.0 * (1.0 - (k.min(4.0 - k)).clamp(0.0, 1.0) * 0.85)).round() as u8
    };
    [ramp(5.0), ramp(3.0), ramp(1.0), 255]
}

/// Rows of 3 bits for each digit.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

/// Draws each object's outline on the picture, inside its edge, and its number
/// at `names`.
pub fn overlay(m: &Marks, under: &mut Pixels, names: &[(usize, f64, f64)]) -> Result<()> {
    let (w, h) = (m.width, m.height);
    same((w, h), (under.width, under.height))?;
    under.rgba.par_iter_mut().enumerate().for_each(|(i, c)| {
        let mark = m.data[i];
        let x = i % w;
        let differs = |j: usize| m.data[j] != mark;
        let rim = x > 0 && differs(i - 1) || x + 1 < w && differs(i + 1) || i >= w && differs(i - w) || i + w < w * h && differs(i + w);
        if mark > 0 && rim {
            *c = colour(mark);
        }
    });
    let size = (w.max(h) / 250).clamp(1, 8) as isize;
    for (label, x, y) in names {
        let digits: Vec<usize> = label.to_string().bytes().map(|b| usize::from(b - b'0')).collect();
        let left = x.round() as isize - (digits.len() as isize * 4 - 1) * size / 2;
        let top = y.round() as isize - 5 * size / 2;
        let mut dot = |x: isize, y: isize, c: [u8; 4]| {
            if (0..w as isize).contains(&x) && (0..h as isize).contains(&y) {
                under.rgba[y as usize * w + x as usize] = c;
            }
        };
        // A dark border first, so that a digit reads on a bright object.
        for (grow, c) in [(1, [0, 0, 0, 255]), (0, [255, 255, 255, 255])] {
            for (k, d) in digits.iter().enumerate() {
                for (row, bits) in DIGITS[*d].iter().enumerate() {
                    for col in (0..3).filter(|col| bits >> (2 - col) & 1 == 1) {
                        let (x0, y0) = (left + (k as isize * 4 + col) * size, top + row as isize * size);
                        for y in y0 - grow..y0 + size + grow {
                            (x0 - grow..x0 + size + grow).for_each(|x| dot(x, y, c));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Sets the pixels whose centres are inside an ellipse. The turn is in degrees
/// anticlockwise.
pub fn ellipse(p: &Plane, middle: (f64, f64), radii: (f64, f64), turn: f64, value: f64) -> Plane {
    let mut out = p.clone();
    let (sin, cos) = turn.to_radians().sin_cos();
    let reach = radii.0.max(radii.1);
    let span = |at: f64, extent: usize| {
        let end = |v: f64| v.clamp(0.0, extent as f64) as usize;
        end((at - reach).floor())..end((at + reach).floor() + 1.0)
    };
    for y in span(middle.1, p.height) {
        for x in span(middle.0, p.width) {
            let (dx, dy) = (x as f64 - middle.0, middle.1 - y as f64);
            let (along, over) = ((dx * cos + dy * sin) / radii.0, (dy * cos - dx * sin) / radii.1);
            if along * along + over * over <= 1.0 {
                out.data[y * p.width + x] = value;
            }
        }
    }
    out
}

/// A count of events whose mean is `mean`. By inversion when there are few and
/// by Hörmann's transformed rejection, PTRS, when there are many.
pub fn poisson(mean: f64, random: &mut dyn FnMut() -> f64) -> f64 {
    if mean < 10.0 {
        let floor = (-mean).exp();
        let (mut n, mut product) = (0.0, 1.0 - random());
        while product > floor {
            n += 1.0;
            product *= 1.0 - random();
        }
        return n;
    }
    let b = 0.931 + 2.53 * mean.sqrt();
    let a = -0.059 + 0.02483 * b;
    let inverse = 1.1239 + 1.1328 / (b - 3.4);
    let sure = 0.9277 - 3.6224 / (b - 2.0);
    loop {
        let u = random() - 0.5;
        let v = 1.0 - random();
        let us = 0.5 - u.abs();
        let k = ((2.0 * a / us + b) * u + mean + 0.43).floor();
        if us >= 0.07 && v <= sure {
            return k;
        }
        if k < 0.0 || (us < 0.013 && v > us) {
            continue;
        }
        if (v * inverse / (a / (us * us) + b)).ln() <= k * mean.ln() - mean - libm::lgamma(k + 1.0) {
            return k;
        }
    }
}
