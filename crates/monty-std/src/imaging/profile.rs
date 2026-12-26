//! Values along a line, and the peaks in them.

use super::plane::Plane;
use crate::stats::fail;
use monty_vm::Result;
use rayon::prelude::*;

/// A value between pixels, weighted by how near each of the four around it is.
fn between(p: &Plane, x: f64, y: f64) -> Option<f64> {
    let (right, bottom) = ((p.width - 1) as f64, (p.height - 1) as f64);
    if !(0.0..=right).contains(&x) || !(0.0..=bottom).contains(&y) {
        return None;
    }
    let (left, top) = (x.floor() as usize, y.floor() as usize);
    let (fx, fy) = (x.fract(), y.fract());
    let row = |y: usize| {
        let row = p.row(y);
        row[left] * (1.0 - fx) + if fx > 0.0 { row[left + 1] * fx } else { 0.0 }
    };
    Some(row(top) * (1.0 - fy) + if fy > 0.0 { row(top + 1) * fy } else { 0.0 })
}

/// Distance along the line and the value there, about a pixel apart. A line
/// with a width gives the mean across it.
pub fn line(p: &Plane, from: (f64, f64), to: (f64, f64), width: usize) -> Result<(Vec<f64>, Vec<f64>)> {
    for (x, y) in [from, to] {
        if between(p, x, y).is_none() {
            return fail(format!("the line ends at pixel {x},{y}, outside an image of {}x{}", p.width, p.height));
        }
    }
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy);
    if length == 0.0 {
        return fail("a line starts and ends in two different places");
    }
    let steps = length.round().max(1.0);
    let (across_x, across_y) = (-dy / length, dx / length);
    let middle = (width - 1) as f64 / 2.0;
    let at = |i: usize| {
        let t = i as f64 / steps;
        let (x, y) = (from.0 + t * dx, from.1 + t * dy);
        // The line itself is inside, so there is always something to average.
        let seen = (0..width).filter_map(|k| {
            let off = k as f64 - middle;
            between(p, x + off * across_x, y + off * across_y)
        });
        let (n, total) = seen.fold((0.0, 0.0), |(n, t), v| (n + 1.0, t + v));
        if n == 0.0 { between(p, x, y).unwrap_or(0.0) } else { total / n }
    };
    let n = steps as usize + 1;
    Ok(((0..n).map(|i| i as f64 / steps * length).collect(), (0..n).map(at).collect()))
}

/// The mean of each row between two columns, from the top down.
pub fn down(p: &Plane, left: usize, right: usize) -> Vec<f64> {
    let n = (right - left) as f64;
    p.data.par_chunks(p.width).map(|row| row[left..right].iter().sum::<f64>() / n).collect()
}

/// The mean of each column between two rows, from left to right.
pub fn across(p: &Plane, top: usize, bottom: usize) -> Vec<f64> {
    let mut out = vec![0.0; p.width];
    for y in top..bottom {
        out.iter_mut().zip(p.row(y)).for_each(|(o, v)| *o += v);
    }
    out.iter_mut().for_each(|o| *o /= (bottom - top) as f64);
    out
}

pub struct Peak {
    pub at: usize,
    pub value: f64,
    pub prominence: f64,
    /// Where the peak is half its prominence high, between samples.
    pub left: f64,
    pub right: f64,
}

/// Samples higher than both neighbours, or the middle of a flat top. Each has
/// to stand out by `prominence`, and be the highest within `apart` samples.
/// The rules and their order are those of `scipy.signal.find_peaks`.
pub fn peaks(v: &[f64], prominence: f64, height: f64, apart: usize) -> Vec<Peak> {
    let mut tops = vec![];
    let mut i = 1;
    while i + 1 < v.len() {
        if v[i - 1] < v[i] {
            let mut j = i;
            while j + 1 < v.len() && v[j + 1] == v[i] {
                j += 1;
            }
            if j + 1 < v.len() && v[j + 1] < v[i] {
                tops.push((i + j) / 2);
            }
            i = j;
        }
        i += 1;
    }
    tops.retain(|i| v[*i] >= height);
    let mut kept = vec![true; tops.len()];
    let mut order: Vec<usize> = (0..tops.len()).collect();
    order.sort_by(|a, b| v[tops[*b]].total_cmp(&v[tops[*a]]).then(b.cmp(a)));
    for i in order {
        if kept[i] {
            let near = |j: &usize| tops[*j].abs_diff(tops[i]) < apart;
            (0..i).rev().take_while(near).chain((i + 1..tops.len()).take_while(near)).for_each(|j| kept[j] = false);
        }
    }
    let tops = tops.into_iter().zip(kept).filter(|(_, k)| *k).map(|(i, _)| i);
    tops.map(|i| stand(v, i)).filter(|p| p.prominence >= prominence).collect()
}

/// A peak's prominence is its height above the higher of the two lowest points
/// that part it from anything taller.
fn stand(v: &[f64], at: usize) -> Peak {
    let value = v[at];
    let base = |side: &mut dyn Iterator<Item = usize>| side.map(|i| v[i]).take_while(|x| *x <= value).fold(value, f64::min);
    let prominence = value - base(&mut (0..at).rev()).max(base(&mut (at..v.len())));
    let half = value - prominence / 2.0;
    let cross = |low: usize, high: usize| (half - v[low]) / (v[high] - v[low]);
    let left = (0..at).rev().find(|i| v[*i] <= half);
    let right = (at + 1..v.len()).find(|i| v[*i] <= half);
    Peak {
        at,
        value,
        prominence,
        left: left.map_or(0.0, |i| i as f64 + if v[i] < half { cross(i, i + 1) } else { 0.0 }),
        right: right.map_or((v.len() - 1) as f64, |i| i as f64 - if v[i] < half { cross(i, i - 1) } else { 0.0 }),
    }
}

pub struct Band {
    pub at: f64,
    pub height: f64,
    pub width: f64,
    pub amount: f64,
    pub left: usize,
    pub right: usize,
}

/// Each peak as a band of a gel. Its ends are the lowest points between it and
/// its neighbours, and no more than one and a half widths away, so that a
/// long empty stretch does not lend it noise. A straight line between the ends
/// is the background, and the amount is what lies above it.
pub fn bands(v: &[f64], prominence: f64, apart: usize) -> Vec<Band> {
    let peaks = peaks(v, prominence, f64::NEG_INFINITY, apart);
    let lowest = |from: usize, to: usize| (from..=to).fold(from, |a, b| if v[b] < v[a] { b } else { a });
    let valley: Vec<usize> = peaks.windows(2).map(|w| lowest(w[0].at, w[1].at)).collect();
    let one = |(i, p): (usize, &Peak)| {
        let reach = ((p.right - p.left) * 1.5).ceil().max(1.0) as usize;
        let left = p.at.saturating_sub(reach).max(if i > 0 { valley[i - 1] } else { 0 });
        let right = (p.at + reach).min(valley.get(i).copied().unwrap_or(v.len() - 1));
        let (a, b) = (v[left], v[right]);
        let floor = |i: usize| a + (b - a) * (i - left) as f64 / (right - left) as f64;
        // A parabola through the top three samples finds the summit between
        // them.
        let (l, c, r) = (v[p.at - 1], v[p.at], v[p.at + 1]);
        let bend = l - 2.0 * c + r;
        let shift = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        Band {
            at: p.at as f64 + shift,
            height: c - floor(p.at),
            width: p.right - p.left,
            amount: (left..=right).map(|i| v[i] - floor(i)).sum(),
            left,
            right,
        }
    };
    peaks.iter().enumerate().map(one).collect()
}
