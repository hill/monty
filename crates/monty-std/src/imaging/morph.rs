//! Shapes: distances, growing and shrinking, labels, and splitting objects
//! that touch. Nothing past an edge counts as background, so an object at the
//! edge is not eaten from outside.

use super::plane::{same, Bits, Marks, Plane};
use crate::stats::fail;
use monty_vm::Result;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The square of the distance from each pixel to the nearest one that is
/// `to`, centre to centre, or infinity when there is none. Meijster, Roerdink
/// and Hesselink 2000, which is exact.
pub fn squared_distance(b: &Bits, to: bool) -> Vec<f64> {
    let (w, h) = (b.width, b.height);
    const FAR: u32 = u32::MAX;
    let mut near = vec![FAR; b.data.len()];
    let step = |v: u32| if v == FAR { FAR } else { v + 1 };
    for y in 0..h {
        let (done, rest) = near.split_at_mut(y * w);
        for x in 0..w {
            let up = if y == 0 { FAR } else { done[(y - 1) * w + x] };
            rest[x] = if b.data[y * w + x] == to { 0 } else { step(up) };
        }
    }
    for y in (0..h.saturating_sub(1)).rev() {
        let (above, below) = near.split_at_mut((y + 1) * w);
        for (a, b) in above[y * w..].iter_mut().zip(below) {
            *a = (*a).min(step(*b));
        }
    }
    let mut out = vec![0.0; b.data.len()];
    // Each column is a parabola with its foot at its own distance, and a row
    // of the answer is the lowest of them.
    out.par_chunks_mut(w).zip(near.par_chunks(w)).for_each_init(
        || (vec![0usize; w], vec![0i64; w]),
        |(feet, from), (out, near)| {
            let height = |i: usize| i64::from(near[i]) * i64::from(near[i]);
            let at = |x: i64, i: usize| (x - i as i64) * (x - i as i64) + height(i);
            let mut n = 0;
            for i in (0..w).filter(|i| near[*i] != FAR) {
                while n > 0 && at(from[n - 1], feet[n - 1]) > at(from[n - 1], i) {
                    n -= 1;
                }
                let start = if n == 0 {
                    0
                } else {
                    let j = feet[n - 1];
                    let (a, b) = (i as i64, j as i64);
                    (a * a - b * b + height(i) - height(j)).div_euclid(2 * (a - b)) + 1
                };
                if start < w as i64 {
                    (feet[n], from[n]) = (i, start);
                    n += 1;
                }
            }
            if n == 0 {
                out.fill(f64::INFINITY);
                return;
            }
            let mut k = 0;
            for (x, o) in out.iter_mut().enumerate() {
                while k + 1 < n && from[k + 1] <= x as i64 {
                    k += 1;
                }
                *o = at(x as i64, feet[k]) as f64;
            }
        },
    );
    out
}

/// The shape of a structuring element of radius r. A square reaches r along
/// both axes at once and a diamond shares r between them.
#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Disc,
    Square,
    Diamond,
}

/// Every pixel within the element of one that is `to`.
fn within(b: &Bits, to: bool, r: f64, shape: Shape) -> Vec<bool> {
    match shape {
        Shape::Disc => squared_distance(b, to).into_par_iter().map(|d| d <= r * r).collect(),
        Shape::Square => {
            let far = steps(b, to, true).into_iter().map(|d| f64::from(d) <= r).collect();
            let row = Bits { width: b.width, height: b.height, data: far };
            steps(&row, true, false).into_iter().map(|d| f64::from(d) <= r).collect()
        }
        Shape::Diamond => {
            let (w, h) = (b.width, b.height);
            let mut d: Vec<u32> = b.data.iter().map(|v| if *v == to { 0 } else { u32::MAX }).collect();
            let near = |d: &mut Vec<u32>, i: usize, j: usize| d[i] = d[i].min(d[j].saturating_add(1));
            for i in 0..d.len() {
                if i % w > 0 {
                    near(&mut d, i, i - 1);
                }
                if i >= w {
                    near(&mut d, i, i - w);
                }
            }
            for i in (0..d.len()).rev() {
                if i % w + 1 < w {
                    near(&mut d, i, i + 1);
                }
                if i + w < w * h {
                    near(&mut d, i, i + w);
                }
            }
            d.into_iter().map(|d| f64::from(d) <= r).collect()
        }
    }
}

/// How many steps along one axis reach a pixel that is `to`.
fn steps(b: &Bits, to: bool, across: bool) -> Vec<u32> {
    let w = b.width;
    let mut d: Vec<u32> = b.data.iter().map(|v| if *v == to { 0 } else { u32::MAX }).collect();
    let back = |i: usize| if across { (!i.is_multiple_of(w)).then(|| i - 1) } else { i.checked_sub(w) };
    let on = |i: usize| if across { (i % w + 1 < w).then_some(i + 1) } else { (i + w < b.data.len()).then_some(i + w) };
    for i in 0..d.len() {
        if let Some(j) = back(i) {
            d[i] = d[i].min(d[j].saturating_add(1));
        }
    }
    for i in (0..d.len()).rev() {
        if let Some(j) = on(i) {
            d[i] = d[i].min(d[j].saturating_add(1));
        }
    }
    d
}

pub fn dilate(b: &Bits, r: f64, shape: Shape) -> Bits {
    Bits { data: within(b, true, r, shape), ..*b }
}

pub fn erode(b: &Bits, r: f64, shape: Shape) -> Bits {
    let near = within(b, false, r, shape);
    Bits { data: near.into_par_iter().map(|n| !n).collect(), ..*b }
}

/// An element drawn by the caller, as offsets from its middle.
pub struct Element(Vec<(isize, isize)>);

impl Element {
    pub fn new(rows: &[Vec<f64>]) -> Result<Element> {
        let (h, w) = (rows.len(), rows.first().map_or(0, Vec::len));
        if h % 2 == 0 || w % 2 == 0 || rows.iter().any(|r| r.len() != w) {
            return fail("a structuring element is rows of one length, with an odd number of rows and columns");
        }
        let spots = rows.iter().enumerate().flat_map(|(y, r)| {
            let on = r.iter().enumerate().filter(|(_, v)| **v != 0.0);
            on.map(move |(x, _)| (x as isize - (w / 2) as isize, y as isize - (h / 2) as isize))
        });
        let spots: Vec<_> = spots.collect();
        if spots.is_empty() { fail("a structuring element of 0 throughout selects nothing") } else { Ok(Element(spots)) }
    }

    /// Whether any pixel under the element is `to`, or under its reflection.
    fn meets(&self, b: &Bits, to: bool, turned: bool) -> Vec<bool> {
        let (w, h) = (b.width as isize, b.height as isize);
        let sign = if turned { -1 } else { 1 };
        let one = |i: usize| {
            let (x, y) = (i as isize % w, i as isize / w);
            self.0.iter().any(|(dx, dy)| {
                let (x, y) = (x + sign * dx, y + sign * dy);
                (0..w).contains(&x) && (0..h).contains(&y) && b.data[(y * w + x) as usize] == to
            })
        };
        (0..b.data.len()).into_par_iter().map(one).collect()
    }

    pub fn dilate(&self, b: &Bits) -> Bits {
        Bits { data: self.meets(b, true, true), ..*b }
    }

    pub fn erode(&self, b: &Bits) -> Bits {
        Bits { data: self.meets(b, false, false).into_iter().map(|m| !m).collect(), ..*b }
    }
}

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

/// The lower number wins, so an object keeps the number of its first pixel.
fn join(parent: &mut [u32], a: u32, b: u32) -> u32 {
    let (a, b) = (root(parent, a), root(parent, b));
    parent[a.max(b) as usize] = a.min(b);
    a.min(b)
}

/// Numbers the objects from 1, in the order a reader meets them.
pub fn label(b: &Bits, diagonal: bool) -> Marks {
    let w = b.width;
    let mut parent = vec![0u32];
    let mut data = vec![0u32; b.data.len()];
    for i in (0..data.len()).filter(|i| b.data[*i]) {
        let (x, up) = (i % w, i >= w);
        let near = [
            (x > 0).then(|| i - 1),
            up.then(|| i - w),
            (diagonal && up && x > 0).then(|| i - w - 1),
            (diagonal && up && x + 1 < w).then(|| i - w + 1),
        ];
        let mut mine = 0;
        for other in near.into_iter().flatten().map(|j| data[j]).filter(|m| *m > 0) {
            mine = if mine == 0 || mine == other { other } else { join(&mut parent, mine, other) };
        }
        if mine == 0 {
            mine = parent.len() as u32;
            parent.push(mine);
        }
        data[i] = mine;
    }
    let mut most = 0;
    let mut number = vec![0u32; parent.len()];
    for i in 1..parent.len() as u32 {
        let r = root(&mut parent, i);
        if r == i {
            most += 1;
            number[i as usize] = most;
        } else {
            number[i as usize] = number[r as usize];
        }
    }
    data.par_iter_mut().for_each(|m| *m = number[*m as usize]);
    Marks { width: w, height: b.height, data, most: most as usize }
}

/// Fills background that is shut in, where a path out may not cut a corner. A
/// hole of more than `most` pixels stays.
pub fn fill_holes(b: &Bits, most: f64) -> Bits {
    let (w, h) = (b.width, b.height);
    let gaps = label(&b.not(), false);
    let mut size = vec![0.0; gaps.most + 1];
    for (i, m) in gaps.data.iter().enumerate() {
        let edge = i < w || i >= w * (h - 1) || i % w == 0 || i % w == w - 1;
        size[*m as usize] += if edge { f64::INFINITY } else { 1.0 };
    }
    let data = b.data.par_iter().zip(&gaps.data).map(|(b, m)| *b || size[*m as usize] <= most).collect();
    Bits { data, ..*b }
}

/// Cuts objects at their necks. Each peak of the distance to the background
/// is one object, unless it stands less than `depth` above the neck that
/// joins it to a higher one. Pixels go in from the middle out, so a neck is
/// met at its true height and the merging is exact.
pub fn split(b: &Bits, depth: f64) -> Marks {
    let (w, h) = (b.width, b.height);
    let far = squared_distance(b, false);
    let mut order: Vec<(f64, u32)> =
        far.par_iter().enumerate().filter(|(i, _)| b.data[*i]).map(|(i, d)| (*d, i as u32)).collect();
    order.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut data = vec![0u32; b.data.len()];
    let mut parent = vec![0u32];
    let mut peak = vec![0.0];
    for (d2, spot) in order {
        let spot = spot as usize;
        let (x, y, d) = (spot % w, spot / w, d2.sqrt());
        let mut near: [(f64, u32); 8] = [(0.0, 0); 8];
        let mut n = 0;
        for ny in y.saturating_sub(1)..(y + 2).min(h) {
            for nx in x.saturating_sub(1)..(x + 2).min(w) {
                let j = ny * w + nx;
                if data[j] > 0 {
                    // A step along a diagonal is longer, so the climb is less
                    // steep.
                    let climb = (far[j].sqrt() - d) / ((nx.abs_diff(x) + ny.abs_diff(y)) as f64).sqrt();
                    near[n] = (climb, root(&mut parent, data[j]));
                    n += 1;
                }
            }
        }
        let near = &near[..n];
        if near.is_empty() {
            data[spot] = parent.len() as u32;
            parent.push(data[spot]);
            peak.push(d);
            continue;
        }
        let best = near.iter().fold(near[0], |a, b| if b.0 > a.0 { *b } else { a });
        data[spot] = best.1;
        for (_, other) in near {
            let (a, o) = (root(&mut parent, data[spot]), root(&mut parent, *other));
            let (pa, po) = (peak[a as usize], peak[o as usize]);
            // Infinity less infinity has no answer, and a mask with no
            // background is one object.
            if a != o && (pa.min(po) - d <= depth || d.is_infinite()) {
                let to = join(&mut parent, a, o);
                peak[to as usize] = pa.max(po);
            }
        }
    }
    renumbered(w, h, data, |m| root(&mut parent, m))
}

/// Numbers from 1 with no gaps, in the order a reader meets them.
fn renumbered(width: usize, height: usize, mut data: Vec<u32>, mut key: impl FnMut(u32) -> u32) -> Marks {
    let mut number: rustc_hash::FxHashMap<u32, u32> = Default::default();
    for m in data.iter_mut().filter(|m| **m > 0) {
        let next = number.len() as u32 + 1;
        *m = *number.entry(key(*m)).or_insert(next);
    }
    Marks { width, height, data, most: number.len() }
}

/// Floods a surface from the seeds, lowest first, until every pixel of
/// `inside` that a seed can reach has its number. Ties go to whichever was
/// reached first. No line is left between objects.
pub fn watershed(surface: &Plane, seeds: &Marks, inside: Option<&Bits>) -> Result<Marks> {
    let (w, h) = (surface.width, surface.height);
    same((w, h), (seeds.width, seeds.height))?;
    if let Some(b) = inside {
        same((w, h), (b.width, b.height))?;
    }
    let open = |i: usize| inside.is_none_or(|b| b.data[i]);
    // The bits of a float in the order of its value.
    let height = |v: f64| {
        let bits = v.to_bits() as i64;
        bits ^ (((bits >> 63) as u64) >> 1) as i64
    };
    let mut data: Vec<u32> = seeds.data.iter().enumerate().map(|(i, m)| if open(i) { *m } else { 0 }).collect();
    let mut queue = BinaryHeap::new();
    let mut age = 0u32;
    let near = |i: usize| {
        let x = i % w;
        let all = [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), i.checked_sub(w), (i + w < w * h).then_some(i + w)];
        all.into_iter().flatten()
    };
    for i in (0..data.len()).filter(|i| data[*i] > 0 && near(*i).any(|j| data[j] == 0)) {
        queue.push(Reverse((height(surface.data[i]), age, i as u32)));
        age += 1;
    }
    while let Some(Reverse((_, _, i))) = queue.pop() {
        let i = i as usize;
        for j in near(i) {
            if data[j] == 0 && open(j) {
                data[j] = data[i];
                queue.push(Reverse((height(surface.data[j]), age, j as u32)));
                age += 1;
            }
        }
    }
    Ok(Marks { width: w, height: h, data, most: seeds.most })
}

/// Only the objects whose number is in `keep`, with their numbers as they
/// were.
pub fn keep(m: &Marks, keep: &[usize]) -> Result<Marks> {
    let mut kept = vec![0u32; m.most + 1];
    for k in keep {
        match kept.get_mut(*k) {
            Some(slot) if *k > 0 => *slot = *k as u32,
            _ => return fail(format!("there is no object {k}, and the last one is {}", m.most)),
        }
    }
    let data = m.data.par_iter().map(|m| kept[*m as usize]).collect();
    Ok(Marks { data, ..*m })
}
