//! Pairwise alignment with affine gaps, after Gotoh 1982.
//!
//! A gap of n symbols costs `open + (n - 1) * extend`, the convention of
//! EMBOSS and Biopython.

use super::seq::{A, C, G, T};
use monty_vm::{check_interrupt, Error, Result};

/// Substitution scores over symbols numbered from 0.
pub struct Matrix {
    pub scores: Vec<Vec<f32>>,
    /// The number of a byte's symbol.
    pub index: [u8; 256],
}

/// NCBI's letter order for a protein matrix.
const LETTERS: &[u8; 24] = b"ARNDCQEGHILKMFPSTWYVBZX*";

/// Henikoff and Henikoff 1992, in half bits, as NCBI ships it.
#[rustfmt::skip]
const BLOSUM62: [i8; 576] = [
    4, -1, -2, -2, 0, -1, -1, 0, -2, -1, -1, -1, -1, -2, -1, 1, 0, -3, -2, 0, -2, -1, 0, -4,
    -1, 5, 0, -2, -3, 1, 0, -2, 0, -3, -2, 2, -1, -3, -2, -1, -1, -3, -2, -3, -1, 0, -1, -4,
    -2, 0, 6, 1, -3, 0, 0, 0, 1, -3, -3, 0, -2, -3, -2, 1, 0, -4, -2, -3, 3, 0, -1, -4,
    -2, -2, 1, 6, -3, 0, 2, -1, -1, -3, -4, -1, -3, -3, -1, 0, -1, -4, -3, -3, 4, 1, -1, -4,
    0, -3, -3, -3, 9, -3, -4, -3, -3, -1, -1, -3, -1, -2, -3, -1, -1, -2, -2, -1, -3, -3, -2, -4,
    -1, 1, 0, 0, -3, 5, 2, -2, 0, -3, -2, 1, 0, -3, -1, 0, -1, -2, -1, -2, 0, 3, -1, -4,
    -1, 0, 0, 2, -4, 2, 5, -2, 0, -3, -3, 1, -2, -3, -1, 0, -1, -3, -2, -2, 1, 4, -1, -4,
    0, -2, 0, -1, -3, -2, -2, 6, -2, -4, -4, -2, -3, -3, -2, 0, -2, -2, -3, -3, -1, -2, -1, -4,
    -2, 0, 1, -1, -3, 0, 0, -2, 8, -3, -3, -1, -2, -1, -2, -1, -2, -2, 2, -3, 0, 0, -1, -4,
    -1, -3, -3, -3, -1, -3, -3, -4, -3, 4, 2, -3, 1, 0, -3, -2, -1, -3, -1, 3, -3, -3, -1, -4,
    -1, -2, -3, -4, -1, -2, -3, -4, -3, 2, 4, -2, 2, 0, -3, -2, -1, -2, -1, 1, -4, -3, -1, -4,
    -1, 2, 0, -1, -3, 1, 1, -2, -1, -3, -2, 5, -1, -3, -1, 0, -1, -3, -2, -2, 0, 1, -1, -4,
    -1, -1, -2, -3, -1, 0, -2, -3, -2, 1, 2, -1, 5, 0, -2, -1, -1, -1, -1, 1, -3, -1, -1, -4,
    -2, -3, -3, -3, -2, -3, -3, -3, -1, 0, 0, -3, 0, 6, -4, -2, -2, 1, 3, -1, -3, -3, -1, -4,
    -1, -2, -2, -1, -3, -1, -1, -2, -2, -3, -3, -1, -2, -4, 7, -1, -1, -4, -3, -2, -2, -1, -2, -4,
    1, -1, 1, 0, -1, 0, 0, 0, -1, -2, -2, 0, -1, -2, -1, 4, 1, -3, -2, -2, 0, 0, 0, -4,
    0, -1, 0, -1, -1, -1, -1, -2, -2, -1, -1, -1, -1, -2, -1, 1, 5, -2, -2, 0, -1, -1, 0, -4,
    -3, -3, -4, -4, -2, -2, -3, -2, -2, -3, -2, -3, -1, 1, -4, -3, -2, 11, 2, -3, -4, -3, -2, -4,
    -2, -2, -2, -3, -2, -1, -2, -3, 2, -1, -1, -2, -1, 3, -3, -2, -2, 2, 7, -1, -3, -2, -1, -4,
    0, -3, -3, -3, -1, -2, -2, -3, -3, 3, 1, -2, 1, -1, -2, -2, 0, -3, -1, 4, -3, -2, -1, -4,
    -2, -1, 3, 4, -3, 0, 1, -1, 0, -3, -4, 0, -3, -3, -2, 0, -1, -4, -3, -3, 4, 1, -1, -4,
    -1, 0, 0, 1, -3, 3, 4, -2, 0, -3, -3, 1, -1, -3, -1, 0, -1, -3, -2, -2, 1, 4, -1, -4,
    0, -1, -1, -1, -2, -1, -1, -1, -1, -1, -1, -1, -1, -1, -2, 0, 0, -2, -1, -1, -1, -1, -1, -4,
    -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, 1,
];

/// Dayhoff et al. 1978, as NCBI ships it.
#[rustfmt::skip]
const PAM250: [i8; 576] = [
    2, -2, 0, 0, -2, 0, 0, 1, -1, -1, -2, -1, -1, -3, 1, 1, 1, -6, -3, 0, 0, 0, 0, -8,
    -2, 6, 0, -1, -4, 1, -1, -3, 2, -2, -3, 3, 0, -4, 0, 0, -1, 2, -4, -2, -1, 0, -1, -8,
    0, 0, 2, 2, -4, 1, 1, 0, 2, -2, -3, 1, -2, -3, 0, 1, 0, -4, -2, -2, 2, 1, 0, -8,
    0, -1, 2, 4, -5, 2, 3, 1, 1, -2, -4, 0, -3, -6, -1, 0, 0, -7, -4, -2, 3, 3, -1, -8,
    -2, -4, -4, -5, 12, -5, -5, -3, -3, -2, -6, -5, -5, -4, -3, 0, -2, -8, 0, -2, -4, -5, -3, -8,
    0, 1, 1, 2, -5, 4, 2, -1, 3, -2, -2, 1, -1, -5, 0, -1, -1, -5, -4, -2, 1, 3, -1, -8,
    0, -1, 1, 3, -5, 2, 4, 0, 1, -2, -3, 0, -2, -5, -1, 0, 0, -7, -4, -2, 3, 3, -1, -8,
    1, -3, 0, 1, -3, -1, 0, 5, -2, -3, -4, -2, -3, -5, 0, 1, 0, -7, -5, -1, 0, 0, -1, -8,
    -1, 2, 2, 1, -3, 3, 1, -2, 6, -2, -2, 0, -2, -2, 0, -1, -1, -3, 0, -2, 1, 2, -1, -8,
    -1, -2, -2, -2, -2, -2, -2, -3, -2, 5, 2, -2, 2, 1, -2, -1, 0, -5, -1, 4, -2, -2, -1, -8,
    -2, -3, -3, -4, -6, -2, -3, -4, -2, 2, 6, -3, 4, 2, -3, -3, -2, -2, -1, 2, -3, -3, -1, -8,
    -1, 3, 1, 0, -5, 1, 0, -2, 0, -2, -3, 5, 0, -5, -1, 0, 0, -3, -4, -2, 1, 0, -1, -8,
    -1, 0, -2, -3, -5, -1, -2, -3, -2, 2, 4, 0, 6, 0, -2, -2, -1, -4, -2, 2, -2, -2, -1, -8,
    -3, -4, -3, -6, -4, -5, -5, -5, -2, 1, 2, -5, 0, 9, -5, -3, -3, 0, 7, -1, -4, -5, -2, -8,
    1, 0, 0, -1, -3, 0, -1, 0, 0, -2, -3, -1, -2, -5, 6, 1, 0, -6, -5, -1, -1, 0, -1, -8,
    1, 0, 1, 0, 0, -1, 0, 1, -1, -1, -3, 0, -2, -3, 1, 2, 1, -2, -3, -1, 0, 0, 0, -8,
    1, -1, 0, 0, -2, -1, 0, 0, -1, 0, -2, 0, -1, -3, 0, 1, 3, -5, -3, 0, 0, -1, 0, -8,
    -6, 2, -4, -7, -8, -5, -7, -7, -3, -5, -2, -3, -4, 0, -6, -2, -5, 17, 0, -6, -5, -6, -4, -8,
    -3, -4, -2, -4, 0, -4, -4, -5, 0, -1, -1, -4, -2, 7, -5, -3, -3, 0, 10, -2, -3, -4, -2, -8,
    0, -2, -2, -2, -2, -2, -2, -1, -2, 4, 2, -2, 2, -1, -1, -1, 0, -6, -2, 4, -2, -2, -1, -8,
    0, -1, 2, 3, -4, 1, 3, 0, 1, -2, -3, 1, -2, -4, -1, 0, 0, -5, -3, -2, 3, 2, -1, -8,
    0, 0, 1, 3, -5, 3, 3, 0, 2, -2, -3, 0, -2, -5, 0, 0, -1, -6, -4, -2, 2, 3, -1, -8,
    0, -1, 0, -1, -3, -1, -1, -1, -1, -1, -1, -1, -1, -2, -1, 0, 0, -4, -2, -1, -1, -1, -1, -8,
    -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, -8, 1,
];

impl Matrix {
    fn protein(table: &[i8; 576]) -> Matrix {
        // X scores as X, and the letters the matrix does not know as the
        // amino acid nearest in kind.
        let mut index = [22; 256];
        for (i, b) in LETTERS.iter().enumerate() {
            index[*b as usize] = i as u8;
        }
        index[b'U' as usize] = 4;
        index[b'O' as usize] = 11;
        index[b'J' as usize] = 10;
        let scores = table.chunks(24).map(|r| r.iter().map(|s| f32::from(*s)).collect()).collect();
        Matrix { scores, index }
    }

    pub fn blosum62() -> Matrix {
        Matrix::protein(&BLOSUM62)
    }

    pub fn pam250() -> Matrix {
        Matrix::protein(&PAM250)
    }

    /// Scores for base sets. An ambiguous base scores the mean over what it
    /// may be.
    pub fn bases(reward: f32, penalty: f32) -> Matrix {
        let mut index = [0; 256];
        (0..16).for_each(|i| index[i] = i as u8);
        let set = |m: usize| [A, C, G, T].into_iter().filter(move |b| m as u8 & b != 0);
        let mut scores = vec![vec![0.0; 16]; 16];
        for (x, row) in scores.iter_mut().enumerate().skip(1) {
            for (y, slot) in row.iter_mut().enumerate().skip(1) {
                let pairs: Vec<f32> =
                    set(x).flat_map(|a| set(y).map(move |b| if a == b { reward } else { penalty })).collect();
                *slot = pairs.iter().sum::<f32>() / pairs.len() as f32;
            }
        }
        Matrix { scores, index }
    }

    pub fn score(&self, a: u8, b: u8) -> f32 {
        self.scores[self.index[a as usize] as usize][self.index[b as usize] as usize]
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// End to end.
    Global,
    /// The best matching stretch of each.
    Local,
    /// Gaps at the ends of either are free.
    SemiGlobal,
    /// All of the first inside the second.
    Fit,
}

/// What a gap costs in front of each symbol.
#[derive(Clone, Copy)]
pub struct Gap {
    pub open: f32,
    pub extend: f32,
}

pub struct Path {
    pub score: f32,
    pub a: (usize, usize),
    pub b: (usize, usize),
    /// `M` takes a symbol from both, `I` from the first and `D` from the
    /// second.
    pub ops: Vec<(u8, u32)>,
}

/// Which diagonals j - i to look at.
pub type Band = Option<(i64, i64)>;

const STOP: u8 = 0;
const DIAGONAL: u8 = 1;
const ACROSS: u8 = 2;
const DOWN: u8 = 3;
const ACROSS_ON: u8 = 4;
const DOWN_ON: u8 = 8;
const NEVER: f32 = -1e30;

/// The most an alignment may hold in memory, in bytes.
const MOST: usize = 1 << 30;
/// What the trace may take before part of it is worked out twice.
const SMALL: usize = 1 << 28;

/// The scores the next row is worked out from.
#[derive(Clone)]
struct Scores {
    best: Vec<f32>,
    down: Vec<f32>,
    /// What a gap from the top left corner down to here costs.
    edge: f32,
}

/// The highest score so far, and the cell it is in.
type End = (f32, usize, usize);

struct Grid<'a> {
    gaps_a: &'a [Gap],
    gaps_b: &'a [Gap],
    mode: Mode,
    low: i64,
    high: i64,
}

impl Grid<'_> {
    fn free_a(&self) -> bool {
        matches!(self.mode, Mode::Local | Mode::SemiGlobal)
    }

    /// The columns of row i that lie in the band.
    fn span(&self, i: usize) -> (usize, usize) {
        let m = self.gaps_b.len() as i64;
        let from = (i as i64 + self.low).clamp(0, m + 1) as usize;
        let to = (i as i64 + self.high + 1).clamp(0, m + 1) as usize;
        (from, to.max(from))
    }

    /// The row before the first symbol of `a`.
    fn top(&self, steps: &mut [u8]) -> Scores {
        let m = self.gaps_b.len();
        let free_b = self.mode != Mode::Global;
        let mut scores = Scores { best: vec![NEVER; m + 1], down: vec![NEVER; m + 1], edge: 0.0 };
        let (from, to) = self.span(0);
        let mut edge = 0.0;
        for j in 0..to {
            if j > 0 {
                edge -= if j == 1 { self.gaps_b[0].open } else { self.gaps_b[j - 1].extend };
            }
            if j >= from {
                scores.best[j] = if free_b { 0.0 } else { edge };
                if j > 0 && !free_b {
                    steps[j - from] = ACROSS | if j > 1 { ACROSS_ON } else { 0 };
                }
            }
        }
        scores
    }

    /// Works out row i from the one above it, as far as column `last`. `row`
    /// holds the scores of symbol i, and `steps` takes the way into each cell.
    fn next(&self, i: usize, last: usize, scores: &mut Scores, row: &[f32], steps: &mut [u8], end: &mut End) {
        let m = self.gaps_b.len();
        let free_a = self.free_a();
        let Scores { best, down, edge } = scores;
        let gap_a = self.gaps_a[i - 1];
        *edge -= if i == 1 { gap_a.open } else { gap_a.extend };
        let (from, to) = self.span(i);
        // What the row above holds left of the band is out of reach.
        let mut diagonal = if from > 0 { best[from - 1] } else { NEVER };
        if from > 0 {
            best[from - 1] = NEVER;
        }
        // The band's right edge moves on by one, onto a cell no row has
        // written.
        if self.high < m as i64 && to > 0 && i as i64 + self.high <= m as i64 {
            best[to - 1] = NEVER;
            down[to - 1] = NEVER;
        }
        let mut here = NEVER;
        let mut first = from;
        if from == 0 && to > 0 {
            diagonal = best[0];
            here = if free_a { 0.0 } else { *edge };
            best[0] = here;
            down[0] = here;
            steps[0] = if free_a { STOP } else { DOWN | if i > 1 { DOWN_ON } else { 0 } };
            first = 1;
        }
        let to = to.min(last + 1);
        if first >= to {
            return;
        }
        let cells = Cells {
            best: &mut best[first..to],
            down: &mut down[first..to],
            row: &row[first - 1..to - 1],
            gaps_b: &self.gaps_b[first - 1..to - 1],
            steps: &mut steps[first - from..to - from],
        };
        if self.mode != Mode::Local {
            cells.fill::<false>(gap_a, diagonal, here);
        } else if let Some((score, k)) = cells.fill::<true>(gap_a, diagonal, here).filter(|(score, _)| *score > end.0) {
            *end = (score, i, first + k);
        }
    }
}

/// The part of a row that has a cell to its left, all of one length.
struct Cells<'a> {
    best: &'a mut [f32],
    down: &'a mut [f32],
    row: &'a [f32],
    gaps_b: &'a [Gap],
    steps: &'a mut [u8],
}

impl Cells<'_> {
    /// `diagonal` and `here` are the cells above and to the left of the first.
    /// Gives the first of the best cells when a stretch may start anywhere.
    /// Every choice is worked out without a branch, because which way a path
    /// goes is close to random and a wrong guess costs more than the cell.
    fn fill<const LOCAL: bool>(self, gap_a: Gap, mut diagonal: f32, mut here: f32) -> Option<(f32, usize)> {
        let mut across = NEVER;
        let mut top = (0.0f32, None);
        let cells = self.best.iter_mut().zip(self.down).zip(self.row).zip(self.gaps_b).zip(self.steps);
        for (k, ((((best, down), pair), gap_b), step)) in cells.enumerate() {
            let (opened, extended) = (here - gap_b.open, across - gap_b.extend);
            let across_on = extended > opened;
            across = if across_on { extended } else { opened };
            let above = *best;
            let (opened, extended) = (above - gap_a.open, *down - gap_a.extend);
            let down_on = extended > opened;
            *down = if down_on { extended } else { opened };
            let mut score = diagonal + pair;
            let mut source = DIAGONAL;
            source = if *down > score { DOWN } else { source };
            score = if *down > score { *down } else { score };
            source = if across > score { ACROSS } else { source };
            score = if across > score { across } else { score };
            if LOCAL {
                source = if score <= 0.0 { STOP } else { source };
                score = if score <= 0.0 { 0.0 } else { score };
                if score > top.0 {
                    top = (score, Some(k));
                }
            }
            diagonal = above;
            *best = score;
            here = score;
            *step = source | (u8::from(across_on) * ACROSS_ON) | (u8::from(down_on) * DOWN_ON);
        }
        top.1.map(|k| (top.0, k))
    }
}

/// How many rows lie between two kept rows of scores, and the bytes that
/// takes. The way back needs the trace of one such block at a time, worked out
/// again from the scores above it, and the path is the one a full trace gives.
/// A block fills `small`, because the larger it is the less is worked out
/// twice. Past that it grows with the square root of the number of rows, which
/// is the least the trace and the kept scores can take between them.
fn blocks(n: usize, stride: usize, m: usize, small: usize) -> (usize, usize) {
    let whole = (n + 1).saturating_mul(stride);
    if whole <= small {
        return (n.max(1), whole);
    }
    let kept = (m + 1).saturating_mul(8);
    let ratio = kept as f64 / stride as f64;
    let least = (n as f64 * ratio).sqrt().ceil() as usize;
    let rows = least.max(small / stride.max(1)).clamp(1, n.max(1));
    (rows, rows.saturating_mul(stride).saturating_add(n.div_ceil(rows).saturating_mul(kept)))
}

/// Aligns `gaps_a.len()` symbols with `gaps_b.len()`. `fill` writes the
/// scores of symbol i against every symbol of the second, and may be asked for
/// the same symbol twice.
pub fn path(
    gaps_a: &[Gap],
    gaps_b: &[Gap],
    mode: Mode,
    band: Band,
    fill: impl FnMut(usize, &mut [f32]),
) -> Result<Path> {
    path_within(gaps_a, gaps_b, mode, band, SMALL, fill)
}

fn path_within(
    gaps_a: &[Gap],
    gaps_b: &[Gap],
    mode: Mode,
    band: Band,
    small: usize,
    mut fill: impl FnMut(usize, &mut [f32]),
) -> Result<Path> {
    let (n, m) = (gaps_a.len(), gaps_b.len());
    let (low, high) = band.map_or((-(n as i64), m as i64), |(l, h)| (l.max(-(n as i64)), h.min(m as i64)));
    let stride = ((high - low + 1).max(0) as usize).min(m + 1);
    let grid = Grid { gaps_a, gaps_b, mode, low, high };
    let (block, bytes) = blocks(n, stride, m, small);
    if bytes > MOST {
        return Err(Error::new(format!("aligning {n} with {m} symbols needs more than 1 GB"), 0)
            .hint("pass band: 500 to look only near the diagonal"));
    }
    let local = mode == Mode::Local;
    let free_b = mode != Mode::Global;
    let free_a = grid.free_a();
    let mut row = vec![0.0; m];
    let mut end = (NEVER, 0usize, 0usize);

    let mut top = vec![STOP; stride];
    let mut scores = grid.top(&mut top);
    let (_, to) = grid.span(0);
    if n == 0 || local {
        end = (0.0, 0, 0);
    }
    if free_a && to == m + 1 {
        end = (0.0, 0, m);
    }
    if n == 0 && mode == Mode::Global {
        end = (scores.best[m], 0, m);
    }

    let mut kept = vec![];
    let mut trace = vec![STOP; block * stride];
    for i in 1..=n {
        if i % 64 == 0 {
            check_interrupt()?;
        }
        let inside = (i - 1) % block;
        if inside == 0 {
            kept.push(scores.clone());
        }
        fill(i - 1, &mut row);
        let at = inside * stride;
        grid.next(i, m, &mut scores, &row, &mut trace[at..][..stride], &mut end);
        let (from, to) = grid.span(i);
        let best = &scores.best;
        if free_a && !local && to == m + 1 && best[m] > end.0 {
            end = (best[m], i, m);
        }
        if i == n && !local {
            if free_b {
                for j in from..to {
                    if best[j] > end.0 {
                        end = (best[j], n, j);
                    }
                }
            } else if to == m + 1 && from <= m {
                end = (best[m], n, m);
            }
        }
    }
    if end.0 <= NEVER / 2.0 {
        return Err(Error::new("no alignment fits inside the band", 0).hint("widen it"));
    }

    let (score, mut i, mut j) = end;
    let mut ops: Vec<(u8, u32)> = Vec::new();
    let mut push = |op: u8| match ops.last_mut() {
        Some((last, n)) if *last == op => *n += 1,
        _ => ops.push((op, 1)),
    };
    // The way down leaves the trace of the last block behind.
    let mut held = n.checked_sub(1).map(|i| i / block);
    let mut at = |i: usize, j: usize| -> Result<u8> {
        let column = j - grid.span(i).0;
        if i == 0 {
            return Ok(top[column]);
        }
        let (own, inside) = ((i - 1) / block, (i - 1) % block);
        if held != Some(own) {
            let mut scores = kept[own].clone();
            // Nothing under this row or right of this column is on the way
            // back.
            for k in own * block + 1..=i {
                if k % 64 == 0 {
                    check_interrupt()?;
                }
                fill(k - 1, &mut row);
                let at = (k - 1 - own * block) * stride;
                grid.next(k, j, &mut scores, &row, &mut trace[at..][..stride], &mut (0.0, 0, 0));
            }
            held = Some(own);
        }
        Ok(trace[inside * stride + column])
    };
    let mut state = at(i, j)? & 3;
    while state != STOP {
        let step = at(i, j)?;
        match state {
            DIAGONAL => {
                push(b'M');
                (i, j) = (i - 1, j - 1);
                state = at(i, j)? & 3;
            }
            ACROSS => {
                push(b'D');
                j -= 1;
                state = if step & ACROSS_ON != 0 { ACROSS } else { at(i, j)? & 3 };
            }
            _ => {
                push(b'I');
                i -= 1;
                state = if step & DOWN_ON != 0 { DOWN } else { at(i, j)? & 3 };
            }
        }
    }
    ops.reverse();
    Ok(Path { score, a: (i, end.1), b: (j, end.2), ops })
}

pub fn align(a: &[u8], b: &[u8], matrix: &Matrix, gap: Gap, mode: Mode, band: Band) -> Result<Path> {
    let mut profile: Vec<Option<Vec<f32>>> = vec![None; matrix.scores.len()];
    let columns: Vec<usize> = b.iter().map(|y| matrix.index[*y as usize] as usize).collect();
    path(&vec![gap; a.len()], &vec![gap; b.len()], mode, band, |i, row| {
        let x = matrix.index[a[i] as usize] as usize;
        let scores = profile[x].get_or_insert_with(|| columns.iter().map(|y| matrix.scores[x][*y]).collect());
        row.copy_from_slice(scores);
    })
}

/// A band of `width` diagonals either side of the ones that join the corners.
pub fn around_corners(a: usize, b: usize, width: usize) -> Band {
    let skew = b as i64 - a as i64;
    Some((skew.min(0) - width as i64, skew.max(0) + width as i64))
}

/// The two rows of an alignment, and between them `|` for a pair that is
/// equal, `:` for one that scores above zero and `.` for any other.
pub struct Rows {
    pub top: String,
    pub middle: String,
    pub bottom: String,
    pub same: usize,
    pub similar: usize,
    pub gaps: usize,
}

pub fn rows(path: &Path, a: &[u8], b: &[u8], matrix: &Matrix, letter: impl Fn(u8) -> char) -> Rows {
    let mut out =
        Rows { top: String::new(), middle: String::new(), bottom: String::new(), same: 0, similar: 0, gaps: 0 };
    let (mut i, mut j) = (path.a.0, path.b.0);
    for (op, n) in &path.ops {
        for _ in 0..*n {
            if *op != b'M' {
                out.gaps += 1;
                let inserted = *op == b'I';
                out.top.push(if inserted { letter(a[i]) } else { '-' });
                out.bottom.push(if inserted { '-' } else { letter(b[j]) });
                out.middle.push(' ');
                (i, j) = if inserted { (i + 1, j) } else { (i, j + 1) };
                continue;
            }
            let positive = matrix.score(a[i], b[j]) > 0.0;
            out.top.push(letter(a[i]));
            out.bottom.push(letter(b[j]));
            out.middle.push(if a[i] == b[j] {
                '|'
            } else if positive {
                ':'
            } else {
                '.'
            });
            out.same += usize::from(a[i] == b[j]);
            out.similar += usize::from(a[i] == b[j] || positive);
            (i, j) = (i + 1, j + 1);
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::super::seq::{dna, DNA_LETTERS};
    use super::*;

    pub const HBA: &[u8] = b"MVLSPADKTNVKAAWGKVGAHAGEYGAEALERMFLSFPTTKTYFPHFDLSHGSAQVKGHGKKVADALTNAVAHVDDMPNALSALSDLHAHKLRVDPVNFKLLSHCLLVTLAAHLPAEFTPAVHASLDKFLASVSTVLTSKYR";
    pub const HBB: &[u8] = b"MVHLTPEEKSAVTALWGKVNVDEVGGEALGRLLVVYPWTQRFFESFGDLSTPDAVMGNPKVKAHGKKVLGAFSDGLAHLDNLKGTFATLSELHCDKLHVDPENFRLLGNVLVCVLAHHFGKEFTPPVQAAYQKVVAGVANALAHKYH";
    const EMBOSS: Gap = Gap { open: 10.0, extend: 0.5 };

    fn protein(mode: Mode, matrix: &Matrix) -> (Path, Rows) {
        let p = align(HBA, HBB, matrix, EMBOSS, mode, None).unwrap();
        let r = rows(&p, HBA, HBB, matrix, |b| b as char);
        (p, r)
    }

    // The worked example of the EMBOSS 6.6 `needle` manual page: score 292.5,
    // identity 65/149, similarity 90/149, gaps 9/149. needle leaves end gaps
    // free, and its count of columns includes them.
    #[test]
    fn haemoglobin_chains_align_as_emboss_needle_aligns_them() {
        let (p, r) = protein(Mode::SemiGlobal, &Matrix::blosum62());
        assert_eq!(p.score, 292.5);
        assert_eq!((r.same, r.similar), (65, 90));
        let loose = p.a.0 + p.b.0 + HBA.len() - p.a.1 + HBB.len() - p.b.1;
        assert_eq!((r.gaps + loose, r.top.len() + loose), (9, 149));
    }

    // The `water` manual page, same pair: score 293.5, length 145, identity
    // 63/145, similarity 88/145, gaps 8/145.
    #[test]
    fn haemoglobin_chains_align_as_emboss_water_aligns_them() {
        let (p, r) = protein(Mode::Local, &Matrix::blosum62());
        assert_eq!(p.score, 293.5);
        assert_eq!((r.top.len(), r.same, r.similar, r.gaps), (145, 63, 88, 8));
    }

    fn rescore(p: &Path, a: &[u8], b: &[u8], m: &Matrix, gap: Gap) -> f32 {
        let (mut i, mut j, mut s) = (p.a.0, p.b.0, 0.0);
        for (op, n) in &p.ops {
            let n = *n as usize;
            match op {
                b'M' => {
                    s += (0..n).map(|k| m.score(a[i + k], b[j + k])).sum::<f32>();
                    (i, j) = (i + n, j + n);
                }
                op => {
                    s -= gap.open + (n - 1) as f32 * gap.extend;
                    if *op == b'I' { i += n } else { j += n }
                }
            }
        }
        assert_eq!((i, j), (p.a.1, p.b.1));
        s
    }

    // Scores from Bio.Align.PairwiseAligner in Biopython 1.89, written by
    // testdata/align.py.
    #[test]
    fn scores_match_biopython_in_every_mode() {
        for line in include_str!("testdata/align.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let mode = match f[0] {
                "global" => Mode::Global,
                "local" => Mode::Local,
                "fit" => Mode::Fit,
                _ => Mode::SemiGlobal,
            };
            let gap = Gap { open: f[2].parse().unwrap(), extend: f[3].parse().unwrap() };
            let (a, b, m) = match f[1] {
                "dna" => (dna(f[4]).unwrap().codes(), dna(f[5]).unwrap().codes(), Matrix::bases(5.0, -4.0)),
                "pam250" => (f[4].as_bytes().to_vec(), f[5].as_bytes().to_vec(), Matrix::pam250()),
                _ => (f[4].as_bytes().to_vec(), f[5].as_bytes().to_vec(), Matrix::blosum62()),
            };
            let p = align(&a, &b, &m, gap, mode, None).unwrap();
            assert_eq!(p.score, f[6].parse::<f32>().unwrap(), "{line}");
            assert_eq!(rescore(&p, &a, &b, &m, gap), p.score, "{line}");
            let wide = align(&a, &b, &m, gap, mode, Some((-(a.len() as i64), b.len() as i64))).unwrap();
            assert_eq!(wide.score, p.score, "banded {line}");
        }
    }

    #[test]
    fn a_band_that_holds_the_best_path_finds_it() {
        let a = dna(&"ACGTTGCAACGGATC".repeat(30)).unwrap().codes();
        let mut b = a.clone();
        b.splice(100..100, [A, C, G]);
        b.remove(300);
        let m = Matrix::bases(5.0, -4.0);
        for mode in [Mode::Global, Mode::Local, Mode::SemiGlobal, Mode::Fit] {
            let full = align(&a, &b, &m, EMBOSS, mode, None).unwrap();
            let near = align(&a, &b, &m, EMBOSS, mode, around_corners(a.len(), b.len(), 8)).unwrap();
            assert_eq!((near.score, near.a, near.b), (full.score, full.a, full.b));
            assert_eq!(rescore(&near, &a, &b, &m, EMBOSS), full.score);
        }
    }

    #[test]
    fn a_block_at_a_time_gives_the_path_of_the_whole_trace() {
        let mut seed = 7u64;
        let mut roll = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let m = Matrix::bases(5.0, -4.0);
        for round in 0..600 {
            let a: Vec<u8> = (0..roll(60)).map(|_| 1 << roll(4)).collect();
            let mut b = a.clone();
            b.truncate(roll(60) as usize);
            (0..roll(20)).for_each(|_| b.insert(roll(b.len() as u64 + 1) as usize, 1 << roll(4)));
            let gap = Gap { open: roll(12) as f32, extend: roll(4) as f32 / 2.0 };
            let band = if roll(2) == 0 { None } else { around_corners(a.len(), b.len(), roll(9) as usize) };
            let mode = [Mode::Global, Mode::Local, Mode::SemiGlobal, Mode::Fit][round % 4];
            let within = |small| {
                let fill = |i: usize, row: &mut [f32]| (0..b.len()).for_each(|j| row[j] = m.score(a[i], b[j]));
                path_within(&vec![gap; a.len()], &vec![gap; b.len()], mode, band, small, fill)
                    .map(|p| (p.score, p.a, p.b, p.ops))
                    .map_err(|e| e.message)
            };
            assert_eq!(within(0), within(usize::MAX), "round {round}");
            assert_eq!(within(roll(4000) as usize), within(usize::MAX), "round {round}");
        }
    }

    #[test]
    fn long_sequences_align_in_little_memory() {
        // A whole trace would be 100 GB.
        assert!(blocks(320_000, 320_001, 320_000, SMALL).1 <= MOST);
        assert!(blocks(400_000, 400_001, 400_000, SMALL).1 > MOST);
        let a: Vec<u8> = (0..12_000u32).map(|i| 1 << (i.wrapping_mul(2654435761) >> 30)).collect();
        let mut b = a.clone();
        b.drain(3000..3010);
        b.splice(9000..9000, [A, C, G]);
        let m = Matrix::bases(5.0, -4.0);
        let p = align(&a, &b, &m, EMBOSS, Mode::Global, None).unwrap();
        assert_eq!(p.score, 11_990.0 * 5.0 - 14.5 - 11.0);
        assert_eq!(rescore(&p, &a, &b, &m, EMBOSS), p.score);
    }

    #[test]
    fn empty_sequences_align() {
        let m = Matrix::bases(5.0, -4.0);
        let p = align(&[], &[A, C, G], &m, EMBOSS, Mode::Global, None).unwrap();
        assert_eq!((p.score, p.ops), (-11.0, vec![(b'D', 3)]));
        let p = align(&[A], &[], &m, EMBOSS, Mode::Global, None).unwrap();
        assert_eq!((p.score, p.ops), (-10.0, vec![(b'I', 1)]));
        assert_eq!(align(&[], &[], &m, EMBOSS, Mode::Global, None).unwrap().score, 0.0);
        assert_eq!(align(&[A], &[C], &m, EMBOSS, Mode::Local, None).unwrap().ops, vec![]);
    }

    #[test]
    fn the_printed_rows_mark_each_pair() {
        let (a, b) = (dna("ACGTAC").unwrap().codes(), dna("ACTAG").unwrap().codes());
        let m = Matrix::bases(5.0, -4.0);
        let p = align(&a, &b, &m, Gap { open: 3.0, extend: 1.0 }, Mode::Global, None).unwrap();
        let r = rows(&p, &a, &b, &m, |c| DNA_LETTERS[c as usize] as char);
        assert_eq!((r.top.as_str(), r.middle.as_str(), r.bottom.as_str()), ("ACGTAC", "|| ||.", "AC-TAG"));
    }
}
