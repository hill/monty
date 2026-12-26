//! One number for each pixel, and the few things every step needs from them.

use crate::stats::fail;
use monty_vm::Result;
use rayon::prelude::*;

/// 2 GB of numbers. A size past this is a mistake or a hostile file.
pub const MOST_PIXELS: usize = 1 << 28;

/// Rows a thread takes at a time.
pub const BAND: usize = 64;

/// Row by row from the top. Every number is finite, which is what lets the
/// rest of the package compare them without a thought.
#[derive(Clone, PartialEq, Debug)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f64>,
}

pub fn holds(width: usize, height: usize) -> Result<usize> {
    match width.checked_mul(height) {
        Some(0) => fail("an image is at least 1 pixel wide and 1 high"),
        Some(n) if n <= MOST_PIXELS => Ok(n),
        _ => fail(format!("an image of {width}x{height} is more than the {MOST_PIXELS} pixels this package holds")),
    }
}

impl Plane {
    pub fn new(width: usize, height: usize, data: Vec<f64>) -> Result<Plane> {
        if holds(width, height)? != data.len() {
            return fail(format!("{} numbers do not fill an image of {width}x{height}", data.len()));
        }
        if let Some(i) = data.par_iter().position_first(|v| !v.is_finite()) {
            return fail(format!("the value at {},{} is {}, not a finite number", i % width, i / width, data[i]));
        }
        Ok(Plane { width, height, data })
    }

    /// Another image of the same size, from numbers known to be finite.
    pub fn like(&self, data: Vec<f64>) -> Plane {
        Plane { width: self.width, height: self.height, data }
    }

    pub fn map(&self, f: impl Fn(f64) -> f64 + Sync) -> Result<Plane> {
        Plane::new(self.width, self.height, self.data.par_iter().map(|v| f(*v)).collect())
    }

    pub fn with(&self, other: &Plane, f: impl Fn(f64, f64) -> f64 + Sync) -> Result<Plane> {
        same((self.width, self.height), (other.width, other.height))?;
        let data = self.data.par_iter().zip(&other.data).map(|(a, b)| f(*a, *b)).collect();
        Plane::new(self.width, self.height, data)
    }

    pub fn row(&self, y: usize) -> &[f64] {
        &self.data[y * self.width..(y + 1) * self.width]
    }

    /// The least and the greatest.
    pub fn range(&self) -> (f64, f64) {
        let ends = |a: (f64, f64), b: (f64, f64)| (a.0.min(b.0), a.1.max(b.1));
        self.data.par_iter().map(|v| (*v, *v)).reduce(|| (f64::INFINITY, f64::NEG_INFINITY), ends)
    }

    /// The mean and the standard deviation over n - 1.
    pub fn spread(&self) -> (f64, f64) {
        let n = self.data.len() as f64;
        let mean = sum(&self.data, |v| v) / n;
        let square = sum(&self.data, |v| (v - mean) * (v - mean));
        (mean, if n > 1.0 { (square / (n - 1.0)).sqrt() } else { 0.0 })
    }

    pub fn crop(&self, x: usize, y: usize, width: usize, height: usize) -> Plane {
        let data = (y..y + height).flat_map(|r| &self.row(r)[x..x + width]).copied().collect();
        Plane { width, height, data }
    }

    /// Whether the values are whole numbers from 0 to `most`.
    pub fn whole(&self, most: f64) -> bool {
        self.data.par_iter().all(|v| v.fract() == 0.0 && (0.0..=most).contains(v))
    }
}

/// A sum that comes out the same however many threads there are.
pub fn sum(xs: &[f64], f: impl Fn(f64) -> f64 + Sync) -> f64 {
    let parts: Vec<f64> = xs.par_chunks(1 << 16).map(|c| c.iter().map(|v| f(*v)).sum()).collect();
    parts.iter().sum()
}

pub fn same(a: (usize, usize), b: (usize, usize)) -> Result<()> {
    if a == b { Ok(()) } else { fail(format!("one image is {}x{} and the other is {}x{}", a.0, a.1, b.0, b.1)) }
}

/// True or false for each pixel.
#[derive(Clone, PartialEq, Debug)]
pub struct Bits {
    pub width: usize,
    pub height: usize,
    pub data: Vec<bool>,
}

impl Bits {
    pub fn count(&self) -> usize {
        self.data.par_iter().filter(|b| **b).count()
    }

    pub fn not(&self) -> Bits {
        Bits { width: self.width, height: self.height, data: self.data.par_iter().map(|b| !b).collect() }
    }

    pub fn with(&self, other: &Bits, f: impl Fn(bool, bool) -> bool + Sync) -> Result<Bits> {
        same((self.width, self.height), (other.width, other.height))?;
        let data = self.data.par_iter().zip(&other.data).map(|(a, b)| f(*a, *b)).collect();
        Ok(Bits { width: self.width, height: self.height, data })
    }
}

/// The number of the object each pixel belongs to, and 0 for none.
#[derive(Clone, PartialEq, Debug)]
pub struct Marks {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u32>,
    /// The highest number in use.
    pub most: usize,
}

/// Where a position past an edge falls when the image is mirrored there, with
/// the edge pixel repeated.
pub fn mirrored(at: isize, extent: usize) -> usize {
    let n = extent as isize;
    let k = at.rem_euclid(2 * n);
    (if k < n { k } else { 2 * n - 1 - k }) as usize
}
