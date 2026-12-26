//! Where to cut an image into objects and background, and how much the answer
//! depends on it.

use super::filter;
use super::plane::{Bits, Marks, Plane};
use crate::stats::fail;
use monty_vm::Result;
use rayon::prelude::*;

/// Bins for values that are not whole numbers, or are spread too far to give
/// each its own.
const BINS: usize = 1 << 16;

/// Each value that occurs, or the centre of each bin that does, and how often.
pub fn histogram(p: &Plane) -> Vec<(f64, f64)> {
    let (low, high) = p.range();
    let whole = high - low < (1 << 20) as f64 && p.data.par_iter().all(|v| v.fract() == 0.0);
    let (bins, width) =
        if whole { ((high - low) as usize + 1, 1.0) } else { (BINS, (high - low) / BINS as f64) };
    if width == 0.0 {
        return vec![(low, p.data.len() as f64)];
    }
    let tally = |mut counts: Vec<u32>, v: &f64| {
        counts[(((v - low) / width) as usize).min(bins - 1)] += 1;
        counts
    };
    let join = |mut a: Vec<u32>, b: Vec<u32>| {
        a.iter_mut().zip(&b).for_each(|(a, b)| *a += b);
        a
    };
    let chunk = p.data.len().div_ceil(16);
    let counts = p.data.par_chunks(chunk).map(|c| c.iter().fold(vec![0; bins], tally)).reduce(|| vec![0; bins], join);
    let centre = |i: usize| if whole { low + i as f64 } else { low + (i as f64 + 0.5) * width };
    counts.iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| (centre(i), f64::from(*n))).collect()
}

fn varied(p: &Plane, what: &str) -> Result<Vec<(f64, f64)>> {
    let levels = histogram(p);
    if levels.len() < 2 {
        return fail(format!("{what} splits an image in two, and every value in this one is {}", levels[0].0));
    }
    Ok(levels)
}

/// The value that leaves the most variance between the pixels above it and the
/// rest. Otsu 1979.
pub fn otsu(p: &Plane) -> Result<f64> {
    let levels = varied(p, "Otsu's threshold")?;
    let n: f64 = levels.iter().map(|l| l.1).sum();
    let mean = levels.iter().map(|(v, c)| v * c).sum::<f64>() / n;
    let (mut below, mut moment, mut best, mut at) = (0.0, 0.0, -1.0, levels[0].0);
    for (v, c) in &levels[..levels.len() - 1] {
        below += c;
        // Measured from the mean, which keeps the digits of a small difference.
        moment += c * (v - mean);
        let between = moment * moment / (below * (n - below));
        if between > best {
            (best, at) = (between, *v);
        }
    }
    Ok(at)
}

/// The threshold of least cross entropy between an image and its two-level
/// version. Li and Lee 1993, by the iteration of Li and Tam 1998, which starts
/// at the mean.
pub fn li(p: &Plane) -> Result<f64> {
    let levels = varied(p, "Li's threshold")?;
    let low = levels[0].0;
    let step = levels.windows(2).map(|w| w[1].0 - w[0].0).fold(f64::INFINITY, f64::min);
    let n: f64 = levels.iter().map(|l| l.1).sum();
    let mut at = levels.iter().map(|(v, c)| (v - low) * c).sum::<f64>() / n;
    for _ in 0..1000 {
        let split = levels.partition_point(|(v, _)| v - low <= at);
        let mean = |part: &[(f64, f64)]| {
            let n: f64 = part.iter().map(|l| l.1).sum();
            part.iter().map(|(v, c)| (v - low) * c).sum::<f64>() / n
        };
        let (dark, light) = (mean(&levels[..split]), mean(&levels[split..]));
        // Nothing but the least value is below, so the logarithm has no answer
        // and the cut cannot move further down.
        if dark == 0.0 {
            break;
        }
        let next = (dark - light) / (dark.ln() - light.ln());
        let moved = (next - at).abs();
        at = next;
        if moved <= step / 2.0 {
            break;
        }
    }
    Ok(low + at)
}

pub fn above(p: &Plane, limit: f64) -> Bits {
    Bits { width: p.width, height: p.height, data: p.data.par_iter().map(|v| *v > limit).collect() }
}

pub fn below(p: &Plane, limit: f64) -> Bits {
    Bits { width: p.width, height: p.height, data: p.data.par_iter().map(|v| *v < limit).collect() }
}

/// Whether each pixel is above the mean of the square around it, plus `k`
/// standard deviations of that square, plus `offset`.
pub fn above_local(p: &Plane, r: usize, offset: f64, k: f64) -> Bits {
    let mean = filter::mean(p, r);
    let mut limit = mean.clone();
    if k != 0.0 {
        // Squares of what is left after the overall mean lose fewer digits.
        let (centre, _) = p.spread();
        let squares = p.like(p.data.par_iter().map(|v| (v - centre) * (v - centre)).collect());
        let squares = filter::mean(&squares, r);
        limit.data.par_iter_mut().zip(&squares.data).for_each(|(m, s)| {
            *m += k * (s - (*m - centre) * (*m - centre)).max(0.0).sqrt();
        });
    }
    let data = p.data.par_iter().zip(&limit.data).map(|(v, l)| *v > l + offset).collect();
    Bits { width: p.width, height: p.height, data }
}

struct Forest {
    parent: Vec<u32>,
    size: Vec<u32>,
}

impl Forest {
    fn root(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            self.parent[i as usize] = self.parent[self.parent[i as usize] as usize];
            i = self.parent[i as usize];
        }
        i
    }
}

/// How many objects of at least `least` pixels lie above each limit, and the
/// pixels above it. Lowering the limit only adds pixels, so one pass from the
/// brightest down answers for every limit. Pixels that touch at a corner are
/// joined.
pub fn sweep(p: &Plane, limits: &[f64], least: usize) -> Vec<(usize, usize)> {
    let (w, h) = (p.width, p.height);
    let mut order: Vec<usize> = (0..limits.len()).collect();
    order.sort_by(|a, b| limits[*b].total_cmp(&limits[*a]));
    let lowest = limits.iter().copied().fold(f64::INFINITY, f64::min);
    let mut bright: Vec<(f64, u32)> =
        p.data.par_iter().enumerate().filter(|(_, v)| **v > lowest).map(|(i, v)| (*v, i as u32)).collect();
    bright.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    const NONE: u32 = u32::MAX;
    let mut forest = Forest { parent: vec![NONE; p.data.len()], size: vec![1; p.data.len()] };
    let (mut count, mut at) = (0, 0);
    let mut out = vec![(0, 0); limits.len()];
    for i in order {
        while at < bright.len() && bright[at].0 > limits[i] {
            let spot = bright[at].1;
            at += 1;
            forest.parent[spot as usize] = spot;
            count += usize::from(least <= 1);
            let (x, y) = (spot as usize % w, spot as usize / w);
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let near = (ny * w + nx) as u32;
                    if forest.parent[near as usize] == NONE {
                        continue;
                    }
                    let (a, b) = (forest.root(spot), forest.root(near));
                    if a == b {
                        continue;
                    }
                    let (sa, sb) = (forest.size[a as usize], forest.size[b as usize]);
                    let (big, small) = if sa >= sb { (a, b) } else { (b, a) };
                    forest.parent[small as usize] = big;
                    forest.size[big as usize] = sa + sb;
                    let large = |n: u32| usize::from(n as usize >= least);
                    count = count + large(sa + sb) - large(sa) - large(sb);
                }
            }
        }
        out[i] = (count, at);
    }
    out
}

/// The brightest pixel within `r` of itself, above a limit. A flat top counts
/// once, at the first of its pixels.
pub fn maxima(p: &Plane, r: f64, limit: f64) -> Vec<(usize, usize, f64)> {
    let top = filter::extreme(p, r, true);
    let peak = p.data.par_iter().zip(&top.data).map(|(v, t)| v == t && *v > limit).collect();
    let bits = Bits { width: p.width, height: p.height, data: peak };
    let marks: Marks = super::morph::label(&bits, true);
    let mut seen = vec![false; marks.most + 1];
    let mut out = vec![];
    for (i, m) in marks.data.iter().enumerate().filter(|(_, m)| **m > 0) {
        if !std::mem::replace(&mut seen[*m as usize], true) {
            out.push((i % p.width, i / p.width, p.data[i]));
        }
    }
    out
}
