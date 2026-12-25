//! Placing reads on a genome. Minimisers the two share give the likely
//! places, and a banded alignment at each decides.

use super::align::{align, Gap, Matrix, Mode};
use super::fasta::Read;
use super::kmers::minimisers;
use super::sam::{Aligned, Header, REVERSE, UNMAPPED};
use super::seq::{Nuc, Quality};
use monty_vm::Result;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

/// A minimiser found in more places than this says little about any of them.
const COMMON: u32 = 200;
/// How many places are worth aligning.
const TRIES: usize = 6;
const GAP: Gap = Gap { open: 6.0, extend: 1.0 };
const REWARD: f32 = 2.0;
/// Twenty matching bases, below which a match is likely to be chance.
const LEAST: f32 = 40.0;

#[derive(Clone, Copy)]
struct Spot {
    contig: u32,
    start: u32,
    reverse: bool,
}

pub struct Index {
    pub k: usize,
    pub w: usize,
    pub header: Header,
    contigs: Vec<Nuc>,
    spots: Vec<Spot>,
    /// Where in `spots` a minimiser's places begin, and how many there are.
    places: FxHashMap<u64, (u32, u32)>,
    matrix: Matrix,
}

/// Seeds that agree on where a read lies.
struct Candidate {
    contig: usize,
    reverse: bool,
    /// The range of reference start less read start among the seeds.
    low: i64,
    high: i64,
    seeds: usize,
}

struct Found {
    score: f32,
    contig: usize,
    reverse: bool,
    start: usize,
    from: usize,
    to: usize,
    ops: Vec<(u8, u32)>,
    edits: usize,
}

impl Index {
    pub fn build(contigs: Vec<(String, Nuc)>, k: usize, w: usize) -> Index {
        let mut all: Vec<(u64, Spot)> = contigs
            .par_iter()
            .enumerate()
            .flat_map_iter(|(i, (_, seq))| {
                let spot = move |(start, hash, reverse)| (hash, Spot { contig: i as u32, start, reverse });
                minimisers(&seq.codes(), k, w).into_iter().map(spot)
            })
            .collect();
        all.par_sort_unstable_by_key(|(hash, s)| (*hash, s.contig, s.start));
        let mut places: FxHashMap<u64, (u32, u32)> = FxHashMap::default();
        for (i, (hash, _)) in all.iter().enumerate() {
            places.entry(*hash).or_insert((i as u32, 0)).1 += 1;
        }
        let header = Header {
            text: "@HD\tVN:1.6\tSO:unknown\n".into(),
            contigs: contigs.iter().map(|(n, s)| (n.clone(), s.len())).collect(),
        };
        Index {
            k,
            w,
            header,
            contigs: contigs.into_iter().map(|c| c.1).collect(),
            spots: all.into_iter().map(|s| s.1).collect(),
            places,
            matrix: Matrix::bases(REWARD, -4.0),
        }
    }

    fn candidates(&self, codes: &[u8]) -> Vec<Candidate> {
        let mut seeds: Vec<(u32, bool, i64)> = Vec::new();
        for (at, hash, reverse) in minimisers(codes, self.k, self.w) {
            let Some((first, count)) = self.places.get(&hash).filter(|p| p.1 <= COMMON) else { continue };
            for spot in &self.spots[*first as usize..][..*count as usize] {
                let flipped = spot.reverse != reverse;
                // On the other strand the seed's place is counted from the
                // read's far end.
                let own = if flipped { codes.len() - self.k - at as usize } else { at as usize };
                seeds.push((spot.contig, flipped, i64::from(spot.start) - own as i64));
            }
        }
        seeds.sort_unstable();
        // An insertion or a deletion moves the later seeds of a read a little
        // off the line of the earlier ones.
        let slack = (codes.len() / 10).clamp(10, 500) as i64;
        let mut out: Vec<Candidate> = Vec::new();
        for (contig, reverse, at) in seeds {
            match out.last_mut() {
                Some(c) if c.contig == contig as usize && c.reverse == reverse && at - c.high <= slack => {
                    c.high = at;
                    c.seeds += 1;
                }
                _ => out.push(Candidate { contig: contig as usize, reverse, low: at, high: at, seeds: 1 }),
            }
        }
        out.sort_by_key(|c| std::cmp::Reverse(c.seeds));
        out.truncate(TRIES);
        out
    }

    fn place(&self, c: &Candidate, codes: &[u8]) -> Result<Option<Found>> {
        let reference = &self.contigs[c.contig];
        let pad = 16 + codes.len() as i64 / 50;
        let from = (c.low - pad).clamp(0, reference.len() as i64) as usize;
        let to = (c.high + codes.len() as i64 + pad).clamp(0, reference.len() as i64) as usize;
        let window = reference.codes_in(from, to);
        let shift = from as i64;
        let band = Some((c.low - pad - shift, c.high + pad - shift));
        let p = align(codes, &window, &self.matrix, GAP, Mode::Local, band)?;
        if p.score < LEAST {
            return Ok(None);
        }
        let (mut i, mut j, mut edits) = (p.a.0, p.b.0, 0);
        for (op, n) in &p.ops {
            let n = *n as usize;
            match op {
                b'M' => {
                    edits += (0..n).filter(|k| codes[i + k] != window[j + k]).count();
                    (i, j) = (i + n, j + n);
                }
                b'I' => (i, edits) = (i + n, edits + n),
                _ => (j, edits) = (j + n, edits + n),
            }
        }
        Ok(Some(Found {
            score: p.score,
            contig: c.contig,
            reverse: c.reverse,
            start: from + p.b.0,
            from: p.a.0,
            to: p.a.1,
            ops: p.ops,
            edits,
        }))
    }

    pub fn map(&self, read: &Read) -> Result<Aligned> {
        let forward = read.seq.codes();
        let backward = read.seq.reverse_complement();
        let reverse_codes = backward.codes();
        let mut best: Option<Found> = None;
        let mut second = 0.0f32;
        for c in self.candidates(&forward) {
            let codes = if c.reverse { &reverse_codes } else { &forward };
            let Some(found) = self.place(&c, codes)? else { continue };
            match &best {
                Some(b) if found.score <= b.score => {
                    // Two seed groups can lead to one alignment.
                    if (found.contig, found.start, found.reverse) != (b.contig, b.start, b.reverse) {
                        second = second.max(found.score);
                    }
                }
                _ => {
                    second = best.map_or(0.0, |b| b.score);
                    best = Some(found);
                }
            }
        }
        let mut out = Aligned {
            name: read.name.clone(),
            flag: UNMAPPED,
            contig: None,
            start: 0,
            mapq: 0,
            cigar: Vec::new(),
            mate_contig: None,
            mate_start: 0,
            insert: 0,
            seq: read.seq.clone(),
            quality: read.quality.clone(),
            tags: String::new(),
        };
        let Some(b) = best else { return Ok(out) };
        if b.reverse {
            out.seq = backward;
            let mut scores = read.quality.0.to_vec();
            scores.reverse();
            out.quality = Quality(scores.into());
        }
        out.flag = if b.reverse { REVERSE } else { 0 };
        out.contig = Some(b.contig);
        out.start = b.start;
        // The runner-up decides how sure the place is. A tie is a coin toss,
        // and a lead of a quarter of the score is as sure as 60 can say.
        let lead = 1.0 - second / b.score;
        out.mapq = (lead * 240.0).clamp(0.0, 60.0) as u8;
        let clip = |n: usize| (n > 0).then_some((b'S', n as u32));
        out.cigar = clip(b.from).into_iter().chain(b.ops).chain(clip(forward.len() - b.to)).collect();
        out.tags = format!("NM:i:{}\tAS:i:{}", b.edits, b.score);
        Ok(out)
    }

    /// Maps a batch, one thread to a read, in the order given.
    pub fn map_all(&self, reads: &[Read]) -> Result<Vec<Aligned>> {
        reads.par_iter().map(|r| self.map(r)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::kmers::scramble;
    use super::super::sam::{cigar_text, tag};
    use super::*;

    pub fn random_codes(n: usize, seed: &mut u64) -> Vec<u8> {
        (0..n)
            .map(|_| {
                *seed = scramble(*seed);
                1 << (*seed & 3)
            })
            .collect()
    }

    fn read(name: &str, codes: &[u8]) -> Read {
        Read {
            name: name.into(),
            description: String::new(),
            seq: Nuc::from_codes(codes),
            quality: Quality((0..codes.len()).map(|i| (i % 40) as u8).collect()),
        }
    }

    // Reads cut from a known place with errors put in, so the simulation is
    // the reference: 1500 reads of 150 bases with 2% substitutions and an
    // insertion or deletion in a third of them.
    #[test]
    fn simulated_reads_return_to_where_they_came_from() {
        let mut seed = 9u64;
        let contigs: Vec<(String, Nuc)> = [60_000, 40_000]
            .iter()
            .enumerate()
            .map(|(i, n)| (format!("c{i}"), Nuc::from_codes(&random_codes(*n, &mut seed))))
            .collect();
        let index = Index::build(contigs.clone(), 15, 10);
        let (mut reads, mut truth) = (Vec::new(), Vec::new());
        let mut next = |n: usize| {
            seed = scramble(seed);
            (seed % n as u64) as usize
        };
        for i in 0..1500 {
            let contig = next(2);
            let at = next(contigs[contig].1.len() - 160);
            let mut codes = contigs[contig].1.codes_in(at, at + 150);
            for c in &mut codes {
                if next(50) == 0 {
                    *c = 1 << next(4);
                }
            }
            match next(6) {
                0 => {
                    codes.remove(75);
                }
                1 => codes.insert(75, 1 << next(4)),
                _ => {}
            }
            let mut r = read(&i.to_string(), &codes);
            let reverse = next(2) == 1;
            if reverse {
                r.seq = r.seq.reverse_complement();
            }
            reads.push(r);
            truth.push((contig, at, reverse));
        }
        let mapped = index.map_all(&reads).unwrap();
        let right = mapped
            .iter()
            .zip(&truth)
            .filter(|(m, (contig, at, reverse))| {
                let clip = m.cigar.first().filter(|c| c.0 == b'S').map_or(0, |c| c.1 as usize);
                m.contig == Some(*contig)
                    && m.start.abs_diff(at + clip) <= 1
                    && (m.flag & REVERSE != 0) == *reverse
                    && m.mapq >= 50
            })
            .count();
        assert!(right >= 1495, "{right} of 1500");
    }

    #[test]
    fn an_exact_read_has_an_exact_record() {
        let mut seed = 21u64;
        let codes = random_codes(5000, &mut seed);
        let index = Index::build(vec![("c".into(), Nuc::from_codes(&codes))], 15, 10);
        let m = index.map(&read("r", &codes[1000..1100])).unwrap();
        assert_eq!((m.start, cigar_text(&m.cigar).as_str(), m.mapq), (1000, "100M", 60));
        assert_eq!((tag(&m.tags, "NM"), tag(&m.tags, "AS")), (Some("0"), Some("200")));
        let back = Nuc::from_codes(&codes[1000..1100]).reverse_complement();
        let m = index.map(&read("r", &back.codes())).unwrap();
        assert_eq!((m.flag, m.start, m.quality.0[0]), (REVERSE, 1000, 19));
        assert!(m.seq.codes() == codes[1000..1100]);
        let stranger = index.map(&read("x", &random_codes(100, &mut seed))).unwrap();
        assert_eq!((stranger.flag, stranger.contig), (UNMAPPED, None));
        assert_eq!(index.map(&read("tiny", &codes[..5])).unwrap().flag, UNMAPPED);
    }

    #[test]
    fn a_read_from_a_repeat_has_no_mapping_quality() {
        let mut seed = 33u64;
        let repeat = random_codes(400, &mut seed);
        let mut codes = random_codes(1000, &mut seed);
        codes.extend(&repeat);
        codes.extend(random_codes(1000, &mut seed));
        codes.extend(&repeat);
        let index = Index::build(vec![("c".into(), Nuc::from_codes(&codes))], 15, 10);
        assert_eq!(index.map(&read("r", &repeat[100..250])).unwrap().mapq, 0);
    }
}
