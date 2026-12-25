//! What every read says about each base of a reference, and what that makes of
//! the genotype there.

use super::sam::{consumes_read, Aligned, Reader, REVERSE, SKIPPED};
use super::seq::{error_rate, two_bit};
use monty_vm::{Error, Result};
use std::collections::VecDeque;
use std::hash::{BuildHasher, BuildHasherDefault};

/// A mapping quality of 255 says the aligner gave none.
const NO_MAPQ: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Call {
    /// 0 to 3 for A, C, G and T.
    pub base: u8,
    /// The score, held down to the read's mapping quality, since a base from a
    /// misplaced read says nothing about this position.
    pub quality: u8,
    pub reverse: bool,
    /// The same for both reads of a pair that may overlap, or 0.
    pair: u32,
}

impl Call {
    pub fn new(base: u8, quality: u8) -> Call {
        Call { base, quality, reverse: false, pair: 0 }
    }
}

#[derive(Default, Clone)]
pub struct Column {
    pub contig: usize,
    pub start: usize,
    pub calls: Vec<Call>,
    /// Reads with bases between this position and the next.
    pub insertions: u32,
    /// Reads that skip this position.
    pub deletions: u32,
}

impl Column {
    pub fn counts(&self) -> [usize; 4] {
        let mut out = [0; 4];
        self.calls.iter().for_each(|c| out[c.base as usize] += 1);
        out
    }
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub min_mapq: u8,
    pub min_quality: u8,
}

/// Walks a file sorted by position, holding only the columns that a later
/// read could still add to.
pub struct Pileup {
    pub reader: Reader,
    limits: Limits,
    window: VecDeque<Column>,
    /// Columns done with, kept for their buffers.
    spare: Vec<Column>,
    ready: VecDeque<Column>,
    place: (usize, usize),
    done: bool,
}

impl Pileup {
    pub fn open(path: &str, limits: Limits) -> Result<Pileup> {
        Ok(Pileup {
            reader: Reader::open(path)?,
            limits,
            window: VecDeque::new(),
            spare: Vec::new(),
            ready: VecDeque::new(),
            place: (0, 0),
            done: false,
        })
    }

    pub fn recycle(&mut self, mut column: Column) {
        column.calls.clear();
        self.spare.push(column);
    }

    /// The next position that any read covers.
    pub fn next(&mut self) -> Result<Option<Column>> {
        loop {
            while let Some(c) = self.ready.pop_front() {
                if !c.calls.is_empty() || c.deletions > 0 || c.insertions > 0 {
                    return Ok(Some(c));
                }
                self.recycle(c);
            }
            if self.done {
                return Ok(None);
            }
            match self.reader.next()? {
                None => {
                    self.done = true;
                    self.ready.extend(self.window.drain(..));
                }
                Some(read) => self.add(&read)?,
            }
        }
    }

    fn add(&mut self, read: &Aligned) -> Result<()> {
        let Some(contig) = read.contig.filter(|_| read.flag & SKIPPED == 0) else { return Ok(()) };
        if (contig, read.start) < self.place {
            return Err(Error::new(format!("the read '{}' comes before the one above it", read.name), 0)
                .hint("a pileup wants reads in order of position, as samtools sort leaves them"));
        }
        let moved = contig != self.place.0;
        self.place = (contig, read.start);
        while self.window.front().is_some_and(|c| moved || c.start < read.start) {
            self.ready.extend(self.window.pop_front());
        }
        if read.mapq < self.limits.min_mapq || read.seq.is_empty() {
            return Ok(());
        }
        let mate_near = read.flag & 1 != 0
            && read.mate_contig == Some(contig)
            && read.mate_start.abs_diff(read.start) < read.end() - read.start + 2 * read.seq.len();
        let pair = if mate_near {
            BuildHasherDefault::<rustc_hash::FxHasher>::default().hash_one(&read.name) as u32 | 1
        } else {
            0
        };
        // The window has to begin where the read does, even when its first
        // bases are too poor to count.
        self.column(contig, read.start);
        let codes = read.seq.codes();
        let cap = if read.mapq == NO_MAPQ { u8::MAX } else { read.mapq };
        let (mut at, mut i) = (read.start, 0usize);
        for (op, n) in &read.cigar {
            let n = *n as usize;
            match op {
                b'M' | b'=' | b'X' => {
                    for k in 0..n {
                        // With no scores there is no evidence of error, and
                        // samtools takes such a base at its lowest.
                        let quality = read.quality.0.get(i + k).copied().unwrap_or(0);
                        let Some(base) = two_bit(codes[i + k]) else { continue };
                        if quality < self.limits.min_quality {
                            continue;
                        }
                        let reverse = read.flag & REVERSE != 0;
                        let call = Call { base, quality: quality.min(cap), reverse, pair };
                        let column = self.column(contig, at + k);
                        // Two reads of one fragment are one observation, so
                        // the better of them speaks for both.
                        let twin = column.calls.iter_mut().find(|c| pair != 0 && c.pair == pair);
                        match twin {
                            Some(other) if other.quality >= call.quality => {}
                            Some(other) => *other = call,
                            None => column.calls.push(call),
                        }
                    }
                }
                b'D' => (0..n).for_each(|k| self.column(contig, at + k).deletions += 1),
                b'I' if at > read.start => self.column(contig, at - 1).insertions += 1,
                _ => {}
            }
            if consumes_read(*op) {
                i += n;
            }
            if matches!(op, b'M' | b'=' | b'X' | b'D' | b'N') {
                at += n;
            }
        }
        Ok(())
    }

    fn column(&mut self, contig: usize, start: usize) -> &mut Column {
        let first = self.window.front().map_or(start, |c| c.start);
        while self.window.len() <= start - first {
            let mut fresh = self.spare.pop().unwrap_or_default();
            (fresh.contig, fresh.start) = (contig, first + self.window.len());
            (fresh.insertions, fresh.deletions) = (0, 0);
            self.window.push_back(fresh);
        }
        &mut self.window[start - first]
    }
}

/// How sure the reads make each genotype: no copy, one copy or only copies of
/// the alternative.
#[derive(Clone, Copy, Debug)]
pub struct Posterior {
    pub chances: [f64; 3],
    /// Phred scaled chance that there is no variant here, which stays exact
    /// after the chance itself has rounded to zero.
    pub quality: f64,
}

/// The chance of a genotype before any read is seen, from how often two copies
/// of a chromosome differ at a base.
pub fn prior(heterozygosity: f64, ploidy: usize) -> [f64; 3] {
    let h = heterozygosity;
    if ploidy == 1 { [1.0 - h, 0.0, h] } else { [1.0 - 1.5 * h, h, h / 2.0] }
}

/// The model of McKenna et al. 2010 and DePristo et al. 2011. A read comes
/// from either chromosome with an even chance, and a wrong call lands on each
/// of the other three bases alike.
pub fn genotype(calls: &[Call], reference: u8, alternative: u8, prior: [f64; 3]) -> Posterior {
    let mut logs = prior.map(f64::ln);
    for c in calls {
        // A score of 0 would say the call is certainly wrong, which is more
        // than a machine that has no idea means by it.
        let e = error_rate(c.quality).min(0.75);
        let from = |allele: u8| if c.base == allele { 1.0 - e } else { e / 3.0 };
        let (r, a) = (from(reference), from(alternative));
        logs[0] += r.ln();
        logs[1] += ((r + a) / 2.0).ln();
        logs[2] += a.ln();
    }
    normalise(logs)
}

pub fn normalise(logs: [f64; 3]) -> Posterior {
    let top = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if top == f64::NEG_INFINITY {
        return Posterior { chances: [1.0 / 3.0; 3], quality: 0.0 };
    }
    let total: f64 = logs.iter().map(|l| (l - top).exp()).sum();
    let chances = logs.map(|l| (l - top).exp() / total);
    let quality = -10.0 * (logs[0] - top - total.ln()) / std::f64::consts::LN_10;
    Posterior { chances, quality: quality.clamp(0.0, 9999.0) }
}

/// The base with the most evidence behind it among those that are not the
/// reference.
pub fn alternative(calls: &[Call], reference: u8) -> Option<u8> {
    let mut weight = [0u32; 4];
    calls.iter().filter(|c| c.base != reference).for_each(|c| weight[c.base as usize] += u32::from(c.quality));
    let best = (0..4u8).max_by_key(|b| (weight[*b as usize], std::cmp::Reverse(*b)))?;
    (weight[best as usize] > 0).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::super::io::tests::Temp;
    use super::*;

    // testdata/pileup.tsv holds the counts of `samtools mpileup -B -A -x -Q 13
    // -q 5` from samtools 1.24 on testdata/reads.bam, which testdata/pileup.py
    // simulated.
    #[test]
    fn counts_match_samtools_mpileup() {
        let t = Temp::with("reads.bam", include_bytes!("testdata/reads.bam"));
        let mut p = Pileup::open(&t.0, Limits { min_mapq: 5, min_quality: 13 }).unwrap();
        let mut lines = Vec::new();
        while let Some(c) = p.next().unwrap() {
            if c.calls.is_empty() {
                continue;
            }
            let [a, cc, g, t] = c.counts();
            let reverse = c.calls.iter().filter(|c| c.reverse).count();
            let chrom = &p.reader.header.contigs[c.contig].0;
            lines.push(format!("{chrom}\t{}\t{a}\t{cc}\t{g}\t{t}\t{reverse}", c.start));
        }
        let want: Vec<&str> = include_str!("testdata/pileup.tsv").lines().collect();
        assert!(want.len() > 500);
        assert_eq!(lines, want);
    }

    #[test]
    fn overlapping_mates_count_once() {
        let sam = "@SQ\tSN:c\tLN:100\n\
                   p\t99\tc\t1\t60\t4M\t=\t3\t6\tACGT\tIIII\n\
                   p\t147\tc\t3\t60\t4M\t=\t1\t-6\tGAAA\tJ5II\n";
        let t = Temp::with("mates.sam", sam);
        let mut p = Pileup::open(&t.0, Limits { min_mapq: 0, min_quality: 0 }).unwrap();
        let mut seen = Vec::new();
        while let Some(c) = p.next().unwrap() {
            seen.push((c.start, c.calls.len(), c.calls[0].base, c.calls[0].quality));
        }
        assert_eq!(seen, [(0, 1, 0, 40), (1, 1, 1, 40), (2, 1, 2, 41), (3, 1, 3, 40), (4, 1, 0, 40), (5, 1, 0, 40)]);
    }

    #[test]
    fn an_unsorted_file_is_refused() {
        let sam = "@SQ\tSN:c\tLN:100\na\t0\tc\t9\t60\t1M\t*\t0\t0\tA\tI\nb\t0\tc\t2\t60\t1M\t*\t0\t0\tA\tI\n";
        let t = Temp::with("unsorted.sam", sam);
        let mut p = Pileup::open(&t.0, Limits { min_mapq: 0, min_quality: 0 }).unwrap();
        let e = loop {
            match p.next() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("the order was not checked"),
                Err(e) => break e,
            }
        };
        assert!(e.message.contains("'b' comes before"));
    }

    // Values of the DePristo et al. 2011 likelihood worked out in exact
    // fractions by testdata/genotype.py.
    #[test]
    fn genotype_posteriors_match_exact_arithmetic() {
        for line in include_str!("testdata/genotype.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let calls: Vec<Call> = f[0]
                .bytes()
                .zip(f[1].bytes())
                .map(|(b, q)| Call::new(b"ACGT".iter().position(|x| *x == b).unwrap() as u8, q - 33))
                .collect();
            let p = genotype(&calls, 0, 2, prior(0.001, f[2].parse().unwrap()));
            for (got, want) in p.chances.iter().zip(&f[3..6]) {
                let want: f64 = want.parse().unwrap();
                assert!((got - want).abs() <= 1e-9 * want.max(1e-3), "{line}: {got}");
            }
            let quality: f64 = f[6].parse().unwrap();
            assert!((p.quality - quality).abs() < 1e-6, "{line}: {}", p.quality);
        }
    }

    #[test]
    fn the_alternative_is_the_best_supported_base() {
        let calls = [Call::new(0, 40), Call::new(2, 10), Call::new(2, 10), Call::new(3, 30)];
        assert_eq!(alternative(&calls, 0), Some(3));
        assert_eq!(alternative(&calls[..1], 0), None);
    }
}
