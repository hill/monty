//! What each labelled object measures.

use super::plane::{same, Bits, Marks, Plane};
use crate::stats::fail;
use monty_vm::Result;
use rayon::prelude::*;
use std::f64::consts::PI;

/// Sums over the pixels of one object. The coordinates are whole, so their
/// sums are exact and the moments lose nothing to a large image.
#[derive(Clone)]
struct Sums {
    n: u64,
    x: u64,
    y: u64,
    xx: u64,
    yy: u64,
    xy: u64,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
    /// Neighbours along an axis and along a diagonal that are not the object.
    straight: u64,
    diagonal: u64,
    edge: bool,
    total: f64,
    greatest: f64,
}

const EMPTY: Sums = Sums {
    n: 0,
    x: 0,
    y: 0,
    xx: 0,
    yy: 0,
    xy: 0,
    left: usize::MAX,
    top: usize::MAX,
    right: 0,
    bottom: 0,
    straight: 0,
    diagonal: 0,
    edge: false,
    total: 0.0,
    greatest: f64::NEG_INFINITY,
};

impl Sums {
    fn add(&mut self, o: &Sums) {
        self.n += o.n;
        self.x += o.x;
        self.y += o.y;
        self.xx += o.xx;
        self.yy += o.yy;
        self.xy += o.xy;
        self.left = self.left.min(o.left);
        self.top = self.top.min(o.top);
        self.right = self.right.max(o.right);
        self.bottom = self.bottom.max(o.bottom);
        self.straight += o.straight;
        self.diagonal += o.diagonal;
        self.edge |= o.edge;
        self.total += o.total;
        self.greatest = self.greatest.max(o.greatest);
    }
}

/// One object, in pixels.
pub struct Found {
    pub label: usize,
    pub area: f64,
    pub x: f64,
    pub y: f64,
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
    pub perimeter: f64,
    pub circularity: f64,
    /// The axes of the ellipse with the same second moments.
    pub major: f64,
    pub minor: f64,
    pub eccentricity: f64,
    /// Degrees from the x axis up to the major axis, turning anticlockwise as
    /// a viewer sees it.
    pub orientation: f64,
    pub edge: bool,
    pub total: f64,
    pub greatest: f64,
}

pub fn objects(m: &Marks, p: Option<&Plane>) -> Result<Vec<Found>> {
    let (w, h) = (m.width, m.height);
    if let Some(p) = p {
        same((w, h), (p.width, p.height))?;
    }
    // Every part holds sums for every object, so many objects want few parts.
    let parts = (32_000_000 / (std::mem::size_of::<Sums>() * (m.most + 1))).clamp(1, 32);
    let rows = h.div_ceil(parts);
    let sums: Vec<Vec<Sums>> = m
        .data
        .par_chunks(w * rows)
        .enumerate()
        .map(|(part, data)| {
            let mut sums = vec![EMPTY; m.most + 1];
            for (i, mark) in data.iter().enumerate().filter(|(_, m)| **m > 0) {
                let (x, y) = (i % w, part * rows + i / w);
                let s = &mut sums[*mark as usize];
                let (a, b) = (x as u64, y as u64);
                s.n += 1;
                s.x += a;
                s.y += b;
                s.xx += a * a;
                s.yy += b * b;
                s.xy += a * b;
                s.left = s.left.min(x);
                s.top = s.top.min(y);
                s.right = s.right.max(x + 1);
                s.bottom = s.bottom.max(y + 1);
                let at = y * w + x;
                if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                    s.edge = true;
                    let other = |dx: isize, dy: isize| {
                        let (x, y) = (x as isize + dx, y as isize + dy);
                        let inside = (0..w as isize).contains(&x) && (0..h as isize).contains(&y);
                        u64::from(!inside || m.data[y as usize * w + x as usize] != *mark)
                    };
                    s.straight += other(-1, 0) + other(1, 0) + other(0, -1) + other(0, 1);
                    s.diagonal += other(-1, -1) + other(1, -1) + other(-1, 1) + other(1, 1);
                } else {
                    let other = |j: usize| u64::from(m.data[j] != *mark);
                    s.straight += other(at - 1) + other(at + 1) + other(at - w) + other(at + w);
                    s.diagonal += other(at - w - 1) + other(at - w + 1) + other(at + w - 1) + other(at + w + 1);
                }
                if let Some(p) = p {
                    s.total += p.data[at];
                    s.greatest = s.greatest.max(p.data[at]);
                }
            }
            sums
        })
        .collect();
    let mut all = vec![EMPTY; m.most + 1];
    for part in &sums {
        all.iter_mut().zip(part).for_each(|(a, b)| a.add(b));
    }
    Ok(all.iter().enumerate().filter(|(_, s)| s.n > 0).map(|(label, s)| found(label, s)).collect())
}

fn found(label: usize, s: &Sums) -> Found {
    let n = s.n as f64;
    // A pixel is a square and not a point, and a unit square has a second
    // moment of 1/12 about its middle.
    let moment = |ab: u64, a: u64, b: u64| {
        (i128::from(s.n) * i128::from(ab) - i128::from(a) * i128::from(b)) as f64 / (n * n)
    };
    let (vx, vy) = (moment(s.xx, s.x, s.x) + 1.0 / 12.0, moment(s.yy, s.y, s.y) + 1.0 / 12.0);
    // Rows count downwards, and an angle is measured upwards.
    let cov = -moment(s.xy, s.x, s.y);
    let (middle, half) = ((vx + vy) / 2.0, ((vx - vy) / 2.0).hypot(cov));
    let (long, short) = (middle + half, (middle - half).max(0.0));
    // Crofton's formula over four directions of parallel lines. A line is
    // crossed at each step off the object, and the diagonals lie 1/sqrt(2)
    // apart.
    let perimeter = PI / 8.0 * (s.straight as f64 + s.diagonal as f64 / 2f64.sqrt());
    Found {
        label,
        area: n,
        x: s.x as f64 / n,
        y: s.y as f64 / n,
        left: s.left,
        top: s.top,
        right: s.right,
        bottom: s.bottom,
        perimeter,
        circularity: 4.0 * PI * n / (perimeter * perimeter),
        major: 4.0 * long.sqrt(),
        minor: 4.0 * short.sqrt(),
        eccentricity: (1.0 - short / long).max(0.0).sqrt(),
        orientation: if half < 1e-12 * middle { 0.0 } else { (0.5 * (2.0 * cov).atan2(vx - vy)).to_degrees() },
        edge: s.edge,
        total: s.total,
        greatest: s.greatest,
    }
}

/// The pixels of two channels to compare, inside a mask if there is one.
fn pairs<'a>(a: &'a Plane, b: &'a Plane, m: Option<&'a Bits>) -> Result<impl Iterator<Item = (f64, f64)> + 'a> {
    same((a.width, a.height), (b.width, b.height))?;
    if let Some(m) = m {
        same((a.width, a.height), (m.width, m.height))?;
    }
    let both = a.data.iter().copied().zip(b.data.iter().copied()).enumerate();
    Ok(both.filter(move |(i, _)| m.is_none_or(|m| m.data[*i])).map(|(_, v)| v))
}

/// Pearson's correlation between two channels, pixel by pixel.
pub fn pearson(a: &Plane, b: &Plane, m: Option<&Bits>) -> Result<f64> {
    let (mut n, mut x, mut y) = (0.0, 0.0, 0.0);
    for (u, v) in pairs(a, b, m)? {
        n += 1.0;
        x += u;
        y += v;
    }
    if n < 2.0 {
        return fail("a correlation needs at least 2 pixels, and the mask leaves fewer");
    }
    let (mx, my) = (x / n, y / n);
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for (u, v) in pairs(a, b, m)? {
        xx += (u - mx) * (u - mx);
        yy += (v - my) * (v - my);
        xy += (u - mx) * (v - my);
    }
    if xx == 0.0 || yy == 0.0 {
        return fail("one of the channels has the same value throughout, so it does not correlate with anything");
    }
    Ok((xy / (xx.sqrt() * yy.sqrt())).clamp(-1.0, 1.0))
}

/// The share of each channel's intensity that lies where the other is above
/// its limit. Only pixels above their own limit count. Manders 1993.
pub fn manders(a: &Plane, b: &Plane, limits: (f64, f64), m: Option<&Bits>) -> Result<(f64, f64)> {
    let (mut all, mut shared) = ((0.0, 0.0), (0.0, 0.0));
    for (u, v) in pairs(a, b, m)? {
        let (on_a, on_b) = (u > limits.0, v > limits.1);
        if (on_a && u < 0.0) || (on_b && v < 0.0) {
            return fail("a share of intensity needs values of at least 0, so raise the limit or subtract less");
        }
        if on_a {
            all.0 += u;
            shared.0 += if on_b { u } else { 0.0 };
        }
        if on_b {
            all.1 += v;
            shared.1 += if on_a { v } else { 0.0 };
        }
    }
    if all.0 == 0.0 || all.1 == 0.0 {
        return fail("one of the channels has nothing above its limit, so there is no share to take");
    }
    Ok((shared.0 / all.0, shared.1 / all.1))
}
