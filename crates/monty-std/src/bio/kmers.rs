//! K-mers in two bits a base, counted in partitions so threads never share a
//! table, and minimisers for seeding a read mapper.

use super::seq::{two_bit, Nuc};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

pub const MAX_K: usize = 32;
const PARTS: usize = 64;

pub fn mask(k: usize) -> u64 {
    if k == 32 { u64::MAX } else { (1 << (2 * k)) - 1 }
}

/// Visits every k-mer that holds only A, C, G and T, as its start, its value
/// and the value of its reverse complement.
pub fn each(codes: &[u8], k: usize, mut visit: impl FnMut(usize, u64, u64)) {
    let (mask, top) = (mask(k), 2 * (k - 1));
    let (mut forward, mut reverse, mut run) = (0u64, 0u64, 0usize);
    for (i, code) in codes.iter().enumerate() {
        let Some(b) = two_bit(*code) else {
            run = 0;
            continue;
        };
        forward = (forward << 2 | u64::from(b)) & mask;
        reverse = reverse >> 2 | u64::from(3 - b) << top;
        run += 1;
        if run >= k {
            visit(i + 1 - k, forward, reverse);
        }
    }
}

pub fn text(mut kmer: u64, k: usize) -> String {
    let mut out = vec![0; k];
    for slot in out.iter_mut().rev() {
        *slot = b"ACGT"[(kmer & 3) as usize];
        kmer >>= 2;
    }
    out.iter().map(|b| *b as char).collect()
}

/// An invertible scramble, so neighbouring k-mers land far apart. Thomas
/// Wang's 64 bit mix.
pub fn scramble(mut x: u64) -> u64 {
    x = (!x).wrapping_add(x << 21);
    x ^= x >> 24;
    x = x.wrapping_add(x << 3).wrapping_add(x << 8);
    x ^= x >> 14;
    x = x.wrapping_add(x << 2).wrapping_add(x << 4);
    x ^= x >> 28;
    x.wrapping_add(x << 31)
}

pub struct Counts {
    pub k: usize,
    /// Whether a k-mer and its reverse complement count as one.
    pub canonical: bool,
    parts: Vec<FxHashMap<u64, u32>>,
}

impl Counts {
    pub fn new(k: usize, canonical: bool) -> Counts {
        Counts { k, canonical, parts: (0..PARTS).map(|_| FxHashMap::default()).collect() }
    }

    fn part(kmer: u64) -> usize {
        (scramble(kmer) >> 58) as usize
    }

    /// Adds every k-mer of a batch of sequences.
    pub fn add(&mut self, seqs: &[Nuc]) {
        const PIECE: usize = 1 << 18;
        let k = self.k;
        // Pieces overlap by k - 1 bases, so a k-mer on a boundary counts once.
        let pieces: Vec<(&Nuc, usize, usize)> = seqs
            .iter()
            .filter(|s| s.len() >= k)
            .flat_map(|s| {
                (0..=s.len() - k).step_by(PIECE).map(move |a| (s, a, (a + PIECE + k - 1).min(s.len())))
            })
            .collect();
        let canonical = self.canonical;
        for group in pieces.chunks(256) {
            let split: Vec<Vec<Vec<u64>>> = group
                .par_chunks(group.len().div_ceil(rayon::current_num_threads() * 4).max(1))
                .map(|pieces| {
                    let mut out = vec![Vec::new(); PARTS];
                    for (seq, a, b) in pieces {
                        each(&seq.codes_in(*a, *b), k, |_, f, r| {
                            let kmer = if canonical { f.min(r) } else { f };
                            out[Counts::part(kmer)].push(kmer);
                        });
                    }
                    out
                })
                .collect();
            self.parts.par_iter_mut().enumerate().for_each(|(p, table)| {
                for kmer in split.iter().flat_map(|s| &s[p]) {
                    *table.entry(*kmer).or_insert(0) += 1;
                }
            });
        }
    }

    pub fn get(&self, kmer: &Nuc) -> Option<u32> {
        if kmer.len() != self.k {
            return None;
        }
        let mut found = 0;
        each(&kmer.codes(), self.k, |_, f, r| {
            let key = if self.canonical { f.min(r) } else { f };
            found = self.parts[Counts::part(key)].get(&key).copied().unwrap_or(0);
        });
        Some(found)
    }

    pub fn distinct(&self) -> usize {
        self.parts.iter().map(FxHashMap::len).sum()
    }

    pub fn total(&self) -> u64 {
        self.parts.iter().flat_map(FxHashMap::values).map(|n| u64::from(*n)).sum()
    }

    /// The commonest first, ties in alphabetical order.
    pub fn top(&self, n: usize) -> Vec<(String, u32)> {
        let mut all: Vec<(u64, u32)> = self.parts.iter().flatten().map(|(k, n)| (*k, *n)).collect();
        let order = |a: &(u64, u32), b: &(u64, u32)| b.1.cmp(&a.1).then(a.0.cmp(&b.0));
        if n < all.len() && n > 0 {
            all.select_nth_unstable_by(n - 1, order);
        }
        all.truncate(n);
        all.sort_unstable_by(order);
        all.into_iter().map(|(kmer, count)| (text(kmer, self.k), count)).collect()
    }

    /// How many k-mers were seen once, twice, and so on up to `most`, which
    /// gathers everything commoner.
    pub fn spectrum(&self, most: usize) -> Vec<f64> {
        let mut out = vec![0.0; most];
        for n in self.parts.iter().flat_map(FxHashMap::values) {
            out[(*n as usize).min(most) - 1] += 1.0;
        }
        out
    }

    /// Shared k-mers over all k-mers seen in either.
    pub fn jaccard(&self, other: &Counts) -> f64 {
        let shared: usize = self
            .parts
            .par_iter()
            .zip(&other.parts)
            .map(|(a, b)| a.keys().filter(|k| b.contains_key(k)).count())
            .sum();
        let all = self.distinct() + other.distinct() - shared;
        if all == 0 { 0.0 } else { shared as f64 / all as f64 }
    }
}

/// The smallest scrambled k-mer of every window of `w`, as (start, value,
/// strand). A k-mer that is its own reverse complement has no strand to
/// report, so it is passed over.
pub fn minimisers(codes: &[u8], k: usize, w: usize) -> Vec<(u32, u64, bool)> {
    let mut out: Vec<(u32, u64, bool)> = Vec::new();
    let mut window: std::collections::VecDeque<(usize, u64, bool)> = std::collections::VecDeque::new();
    let mut previous = None;
    let mut run_start = 0;
    each(codes, k, |at, f, r| {
        if previous.is_some_and(|p| p + 1 != at) {
            window.clear();
        }
        if previous.is_none_or(|p| p + 1 != at) {
            run_start = at;
        }
        previous = Some(at);
        if f != r {
            let hash = scramble(f.min(r)) & mask(k.max(16));
            while window.back().is_some_and(|b| b.1 > hash) {
                window.pop_back();
            }
            window.push_back((at, hash, f > r));
        }
        while window.front().is_some_and(|b| b.0 + w <= at) {
            window.pop_front();
        }
        if at + 1 < run_start + w {
            return;
        }
        if let Some((start, hash, strand)) = window.front() {
            if out.last().is_none_or(|l| l.0 != *start as u32) {
                out.push((*start as u32, *hash, *strand));
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::super::seq::dna;
    use super::*;

    fn count(s: &str, k: usize, canonical: bool) -> Counts {
        let mut c = Counts::new(k, canonical);
        c.add(&[dna(s).unwrap()]);
        c
    }

    // From Python's collections.Counter over the ten windows with no N.
    #[test]
    fn counts_match_a_direct_tally() {
        let text = "ATCGATCGNATTACA";
        let c = count(text, 3, false);
        assert_eq!(c.total(), 10);
        assert_eq!(c.get(&dna("ATC").unwrap()), Some(2));
        assert_eq!(c.get(&dna("CGN").unwrap()), Some(0));
        assert_eq!(c.top(2), [("ATC".to_string(), 2), ("TCG".to_string(), 2)]);
        assert_eq!(c.spectrum(3), [6.0, 2.0, 0.0]);
    }

    #[test]
    fn both_strands_share_canonical_counts() {
        let seq = dna("ACGGTTACAGGATCCA").unwrap();
        let mut c = Counts::new(5, true);
        c.add(&[seq.clone(), seq.reverse_complement()]);
        assert_eq!(c.total(), 24);
        assert_eq!(c.get(&dna("ACGGT").unwrap()), c.get(&dna("ACCGT").unwrap()));
        assert_eq!(count("ACGGTTACAGGATCCA", 5, true).jaccard(&c), 1.0);
    }

    #[test]
    fn a_kmer_on_a_piece_boundary_counts_once() {
        let text = "ACGTTGCAACGGTA".repeat(40_000);
        assert_eq!(count(&text, 21, true).total() as usize, text.len() - 20);
    }

    // Roberts et al. 2004: two sequences sharing w + k - 1 bases share a
    // minimiser.
    #[test]
    fn a_shared_window_shares_a_minimiser() {
        let (k, w) = (7, 5);
        let mut seed = 3u64;
        let codes: Vec<u8> = (0..500)
            .map(|_| {
                seed = scramble(seed);
                1 << (seed & 3)
            })
            .collect();
        let all: Vec<u64> = minimisers(&codes, k, w).iter().map(|m| m.1).collect();
        for part in codes.windows(w + k - 1) {
            let mine = minimisers(part, k, w);
            assert!(mine.iter().any(|m| all.contains(&m.1)));
        }
    }
}
