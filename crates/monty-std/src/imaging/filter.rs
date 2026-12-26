//! Filters. Past an edge the image is mirrored with the edge pixel repeated,
//! as `scipy.ndimage` does by default.

use super::plane::{mirrored, Plane, BAND};
use rayon::prelude::*;

/// Columns worked on together, so that the rows of a tall kernel stay in cache.
const TILE: usize = 1024;

/// Correlates with `across` along each row and then `down` along each column.
/// Both have an odd length.
pub fn separable(p: &Plane, across: &[f64], down: &[f64]) -> Plane {
    columns(&rows(p, across), down)
}

fn rows(p: &Plane, kernel: &[f64]) -> Plane {
    if let [one] = kernel {
        return p.like(p.data.par_iter().map(|v| v * one).collect());
    }
    let (w, r) = (p.width, kernel.len() / 2);
    let mut out = vec![0.0; p.data.len()];
    out.par_chunks_mut(w).enumerate().for_each_init(
        || vec![0.0; w + 2 * r],
        |padded, (y, out)| {
            let row = p.row(y);
            padded[r..r + w].copy_from_slice(row);
            for k in 0..r {
                padded[k] = row[mirrored(k as isize - r as isize, w)];
                padded[r + w + k] = row[mirrored((w + k) as isize, w)];
            }
            for (k, weight) in kernel.iter().enumerate() {
                for (o, v) in out.iter_mut().zip(&padded[k..k + w]) {
                    *o += v * weight;
                }
            }
        },
    );
    p.like(out)
}

fn columns(p: &Plane, kernel: &[f64]) -> Plane {
    if let [one] = kernel {
        return p.like(p.data.par_iter().map(|v| v * one).collect());
    }
    let (w, h, r) = (p.width, p.height, kernel.len() / 2);
    let mut out = vec![0.0; p.data.len()];
    out.par_chunks_mut(w * BAND).enumerate().for_each(|(band, out)| {
        for left in (0..w).step_by(TILE) {
            let right = (left + TILE).min(w);
            for (i, out) in out.chunks_mut(w).enumerate() {
                let y = (band * BAND + i) as isize;
                let out = &mut out[left..right];
                for (k, weight) in kernel.iter().enumerate() {
                    let from = p.row(mirrored(y + k as isize - r as isize, h));
                    for (o, v) in out.iter_mut().zip(&from[left..right]) {
                        *o += v * weight;
                    }
                }
            }
        }
    });
    p.like(out)
}

/// The Gaussian or one of its derivatives, cut off at 4 standard deviations.
/// As a kernel to correlate with, so an odd order has its sign turned.
fn bell(sigma: f64, order: u32) -> Vec<f64> {
    let r = (4.0 * sigma + 0.5) as i64;
    let phi: Vec<f64> = (-r..=r).map(|x| (-0.5 * (x as f64 / sigma).powi(2)).exp()).collect();
    let total: f64 = phi.iter().sum();
    let s2 = sigma * sigma;
    (-r..=r)
        .zip(phi)
        .map(|(x, p)| {
            let x = x as f64;
            p / total
                * match order {
                    0 => 1.0,
                    1 => x / s2,
                    _ => x * x / (s2 * s2) - 1.0 / s2,
                }
        })
        .collect()
}

pub fn gaussian(p: &Plane, sigma: f64) -> Plane {
    if sigma == 0.0 {
        return p.clone();
    }
    let k = bell(sigma, 0);
    separable(p, &k, &k)
}

pub fn laplacian(p: &Plane, sigma: f64) -> Plane {
    let (flat, curved) = (bell(sigma, 0), bell(sigma, 2));
    let mut out = separable(p, &curved, &flat);
    let other = separable(p, &flat, &curved);
    out.data.par_iter_mut().zip(&other.data).for_each(|(a, b)| *a += b);
    out
}

/// How steep the image is, in value per pixel. Without a sigma it is Sobel's
/// operator over 8, which gives a slope of 1 for a ramp that climbs 1 a pixel.
pub fn gradient(p: &Plane, sigma: f64) -> Plane {
    let (flat, slope) = if sigma == 0.0 {
        (vec![0.25, 0.5, 0.25], vec![-0.5, 0.0, 0.5])
    } else {
        (bell(sigma, 0), bell(sigma, 1))
    };
    let mut out = separable(p, &slope, &flat);
    let other = separable(p, &flat, &slope);
    out.data.par_iter_mut().zip(&other.data).for_each(|(a, b)| *a = a.hypot(*b));
    out
}

/// The mean of the square that reaches `r` pixels each way.
pub fn mean(p: &Plane, r: usize) -> Plane {
    let k = vec![1.0 / (2 * r + 1) as f64; 2 * r + 1];
    separable(p, &k, &k)
}

/// The median of the square that reaches `r` pixels each way. A block of the
/// image is sorted once, and the window slides over it as a set of ranks, so
/// the work grows with the side of the window and not its area. Suomela
/// describes the method in "Median filtering is equivalent to sorting", 2014.
pub fn median(p: &Plane, r: usize) -> Plane {
    if r == 0 {
        return p.clone();
    }
    let (w, h) = (p.width, p.height);
    let side = (2 * r).clamp(32, 256);
    let mut out = vec![0.0; p.data.len()];
    out.par_chunks_mut(w * side).enumerate().for_each_init(Block::default, |block, (band, out)| {
        let rows = out.len() / w;
        for left in (0..w).step_by(side) {
            let cols = side.min(w - left);
            block.load(p, (left, band * side), (cols, rows), r, h);
            block.slide((cols, rows), r, |x, y, v| out[y * w + left + x] = v);
        }
    });
    p.like(out)
}

#[derive(Default)]
struct Block {
    sorted: Vec<(f64, u32)>,
    rank: Vec<u32>,
    words: Vec<u64>,
    /// The word the median was last in, and how many are held below it.
    word: usize,
    below: usize,
}

impl Block {
    fn load(&mut self, p: &Plane, at: (usize, usize), size: (usize, usize), r: usize, h: usize) {
        let (bw, bh) = (size.0 + 2 * r, size.1 + 2 * r);
        self.sorted.clear();
        let xs: Vec<usize> = (0..bw).map(|x| mirrored((at.0 + x) as isize - r as isize, p.width)).collect();
        for y in 0..bh {
            let row = p.row(mirrored((at.1 + y) as isize - r as isize, h));
            let first = self.sorted.len();
            self.sorted.extend(xs.iter().enumerate().map(|(i, x)| (row[*x], (first + i) as u32)));
        }
        self.sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.rank.resize(bw * bh, 0);
        for (i, (_, spot)) in self.sorted.iter().enumerate() {
            self.rank[*spot as usize] = i as u32;
        }
        self.words.clear();
        self.words.resize((bw * bh).div_ceil(64), 0);
        (self.word, self.below) = (0, 0);
    }

    fn put(&mut self, spot: usize, there: bool) {
        let rank = self.rank[spot] as usize;
        let word = rank / 64;
        self.words[word] ^= 1 << (rank % 64);
        if word < self.word {
            self.below = if there { self.below + 1 } else { self.below - 1 };
        }
    }

    /// The value with `n` of the held ones below it.
    fn nth(&mut self, n: usize) -> f64 {
        while self.below > n {
            self.word -= 1;
            self.below -= self.words[self.word].count_ones() as usize;
        }
        while self.below + self.words[self.word].count_ones() as usize <= n {
            self.below += self.words[self.word].count_ones() as usize;
            self.word += 1;
        }
        let mut word = self.words[self.word];
        for _ in 0..n - self.below {
            word &= word - 1;
        }
        self.sorted[self.word * 64 + word.trailing_zeros() as usize].0
    }

    /// Down one column and up the next, so each step moves one edge in and one
    /// out.
    fn slide(&mut self, size: (usize, usize), r: usize, mut give: impl FnMut(usize, usize, f64)) {
        let (stride, reach) = (size.0 + 2 * r, 2 * r + 1);
        let half = reach * reach / 2;
        for y in 0..reach {
            (0..reach).for_each(|x| self.put(y * stride + x, true));
        }
        let mut y = 0;
        for x in 0..size.0 {
            if x > 0 {
                for i in y..y + reach {
                    self.put(i * stride + x - 1, false);
                    self.put(i * stride + x + 2 * r, true);
                }
            }
            let down = x % 2 == 0;
            give(x, y, self.nth(half));
            for _ in 1..size.1 {
                let (out, into) = if down { (y, y + reach) } else { (y + 2 * r, y - 1) };
                for i in x..x + reach {
                    self.put(out * stride + i, false);
                    self.put(into * stride + i, true);
                }
                if down { y += 1 } else { y -= 1 }
                give(x, y, self.nth(half));
            }
        }
    }
}

/// The least value within `r` pixels, or the greatest. Only pixels of the
/// image count.
pub fn extreme(p: &Plane, r: f64, greatest: bool) -> Plane {
    if greatest { least(p, r, f64::NEG_INFINITY, |a, b| if a > b { a } else { b }) } else { least(p, r, f64::INFINITY, |a, b| if a < b { a } else { b }) }
}

/// A disc is a stack of rows, and the least of a row of any length is the
/// least of two rows whose length is a power of 2, which overlap.
fn least(p: &Plane, r: f64, none: f64, pick: impl Fn(f64, f64) -> f64 + Sync + Copy) -> Plane {
    let (w, h, reach) = (p.width, p.height, r.floor() as usize);
    if reach == 0 {
        return p.clone();
    }
    let halves: Vec<usize> = (0..=reach).map(|dy| (r * r - (dy * dy) as f64).max(0.0).sqrt().floor() as usize).collect();
    let level = |half: usize| (2 * half + 1).ilog2() as usize;
    let levels = level(reach) + 1;
    let tile = (2 * reach).clamp(256, TILE);
    let mut out = vec![none; p.data.len()];
    out.par_chunks_mut(w * BAND).enumerate().for_each_init(Vec::new, |table: &mut Vec<f64>, (band, out)| {
        let (top, rows) = (band * BAND, out.len() / w);
        let (first, last) = (top.saturating_sub(reach), (top + rows + reach).min(h));
        for left in (0..w).step_by(tile) {
            let right = (left + tile).min(w);
            let span = right - left + 2 * reach;
            table.clear();
            table.resize((last - first) * levels * span, none);
            for (row, table) in (first..last).zip(table.chunks_mut(levels * span)) {
                let (from, to) = (left.saturating_sub(reach), (right + reach).min(w));
                let at = from + reach - left;
                table[at..at + to - from].copy_from_slice(&p.row(row)[from..to]);
                for l in 1..levels {
                    let step = 1 << (l - 1);
                    let (done, next) = table.split_at_mut(l * span);
                    let done = &done[(l - 1) * span..];
                    for ((n, a), b) in next[..span - step].iter_mut().zip(done).zip(&done[step..]) {
                        *n = pick(*a, *b);
                    }
                }
            }
            for (i, out) in out.chunks_mut(w).enumerate() {
                let y = top + i;
                let out = &mut out[left..right];
                for row in y.saturating_sub(reach)..(y + reach + 1).min(h) {
                    let half = halves[row.abs_diff(y)];
                    let l = level(half);
                    let line = &table[((row - first) * levels + l) * span..][..span];
                    let (a, b) = (&line[reach - half..], &line[reach + half + 1 - (1 << l)..]);
                    for ((o, a), b) in out.iter_mut().zip(a).zip(b) {
                        *o = pick(*o, pick(*a, *b));
                    }
                }
            }
        }
    });
    p.like(out)
}

/// The least and then the greatest, which takes off anything a disc of this
/// radius does not fit in.
pub fn opening(p: &Plane, r: f64) -> Plane {
    extreme(&extreme(p, r, false), r, true)
}
