//! Coding changes and the statistics of alleles in a population.

use super::codes::Code;
use super::seq::{Nuc, DNA_LETTERS};
use crate::math::special::binomial_raw;
use crate::stats::dist::count_tail;
use monty_vm::{Error, Result};

pub struct Change {
    pub kind: &'static str,
    /// The first amino acid that differs, or the one the change falls in,
    /// counted from 1 as HGVS counts.
    pub residue: usize,
    pub before: String,
    pub after: String,
    /// The change to the coding sequence and to the protein in HGVS notation.
    pub coding: String,
    pub protein: String,
}

fn three(aa: u8) -> &'static str {
    match aa {
        b'A' => "Ala",
        b'R' => "Arg",
        b'N' => "Asn",
        b'D' => "Asp",
        b'C' => "Cys",
        b'Q' => "Gln",
        b'E' => "Glu",
        b'G' => "Gly",
        b'H' => "His",
        b'I' => "Ile",
        b'L' => "Leu",
        b'K' => "Lys",
        b'M' => "Met",
        b'F' => "Phe",
        b'P' => "Pro",
        b'S' => "Ser",
        b'T' => "Thr",
        b'W' => "Trp",
        b'Y' => "Tyr",
        b'V' => "Val",
        b'U' => "Sec",
        b'O' => "Pyl",
        b'*' => "Ter",
        _ => "Xaa",
    }
}

fn long(aas: &[u8]) -> String {
    aas.iter().map(|a| three(*a)).collect()
}

/// The part of two sequences between the prefix and the suffix they share, as
/// (start, end in the first, end in the second). The prefix is taken first,
/// which puts a change in a repeat as far right as it goes, as HGVS asks.
fn difference(a: &[u8], b: &[u8]) -> (usize, usize, usize) {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    (start, a.len() - tail, b.len() - tail)
}

/// `start` to `end` counted from 1, as one number when it is one place.
fn places(start: usize, end: usize, name: impl Fn(usize) -> String) -> String {
    if end - start == 1 { name(start) } else { format!("{}_{}", name(start), name(end - 1)) }
}

/// Writes a difference between two sequences the way HGVS does, after the
/// `c.` or `p.`.
fn describe(
    before: &[u8],
    after: &[u8],
    (start, end, new_end): (usize, usize, usize),
    name: impl Fn(usize) -> String,
    spell: impl Fn(&[u8]) -> String,
) -> String {
    let new = &after[start..new_end];
    if end > start {
        let gone = places(start, end, name);
        return if new.is_empty() { format!("{gone}del") } else { format!("{gone}delins{}", spell(new)) };
    }
    if start >= new.len() && before[start - new.len()..start] == *new {
        return format!("{}dup", places(start - new.len(), start, name));
    }
    if start == 0 || start == before.len() {
        return format!("{}ins{}", name(start.min(before.len() - 1)), spell(new));
    }
    format!("{}_{}ins{}", name(start - 1), name(start), spell(new))
}

fn protein_of(codes: &[u8], code: &Code) -> Vec<u8> {
    let mut out = Vec::with_capacity(codes.len() / 3);
    for c in codes.chunks_exact(3) {
        out.push(code.amino(c[0], c[1], c[2]));
        if out.last() == Some(&b'*') {
            break;
        }
    }
    out
}

/// What replacing `reference` with `alternative` at `start` of a coding
/// sequence does to its protein.
pub fn coding_change(cds: &Nuc, start: usize, reference: &Nuc, alternative: &Nuc, code: &Code) -> Result<Change> {
    let end = start + reference.len();
    if end > cds.len() {
        return Err(Error::new(format!("the coding sequence is {} bases long, so {end} is outside it", cds.len()), 0));
    }
    let codes = cds.codes();
    if codes[start..end] != reference.codes() {
        let found = cds.slice(start, end).letters(DNA_LETTERS);
        return Err(Error::new(
            format!("the coding sequence has {found} at {start}, not {}", reference.letters(DNA_LETTERS)),
            0,
        )
        .hint("a gene on the reverse strand wants its alleles reverse complemented"));
    }
    let mut mutant = codes.clone();
    mutant.splice(start..end, alternative.codes());
    let (from, to, new_to) = difference(&codes, &mutant);
    if from == to && from == new_to {
        return Err(Error::new("the reference and the alternative are the same", 0));
    }
    let letters = |c: &[u8]| Nuc::from_codes(c).letters(DNA_LETTERS);
    let coding = if to - from == 1 && new_to - from == 1 {
        format!("c.{}{}>{}", from + 1, letters(&codes[from..to]), letters(&mutant[from..new_to]))
    } else {
        format!("c.{}", describe(&codes, &mutant, (from, to, new_to), |i| (i + 1).to_string(), letters))
    };

    let (old, new) = (protein_of(&codes, code), protein_of(&mutant, code));
    let shift = !codes.len().abs_diff(mutant.len()).is_multiple_of(3);
    let (p, p_end, p_new) = difference(&old, &new);
    let one = |a: &[u8]| a.iter().map(|b| *b as char).collect::<String>();
    let change = |kind, residue: usize, before: &[u8], after: &[u8], protein: String| Change {
        kind,
        residue: residue + 1,
        before: one(before),
        after: one(after),
        coding: coding.clone(),
        protein: format!("p.{protein}"),
    };
    if p == p_end && p == p_new {
        // Past an early stop there is no residue to name.
        let at = (from / 3).min(old.len().saturating_sub(1));
        let same = &old[at..(at + 1).min(old.len())];
        return Ok(change("synonymous", at, same, same, format!("{}{}=", long(same), at + 1)));
    }
    let name = |i: usize| format!("{}{}", three(old[i]), i + 1);
    if p == 0 && from < 3 {
        return Ok(change("start_lost", 0, &old[..1], &new[..new.len().min(1)], "Met1?".into()));
    }
    if p >= old.len() || old[p] == b'*' {
        let after = new.get(p).copied().unwrap_or(b'X');
        let stop = new[p.min(new.len())..].iter().position(|a| *a == b'*');
        let tail = stop.map_or("?".to_string(), |n| n.to_string());
        let text = format!("Ter{}{}extTer{tail}", p + 1, three(after));
        return Ok(change("stop_lost", p, b"*", &[after], text));
    }
    let after = new.get(p).copied().unwrap_or(b'X');
    if after == b'*' {
        return Ok(change("nonsense", p, &old[p..=p], b"*", format!("{}Ter", name(p))));
    }
    if shift {
        let stop = new[p.min(new.len())..].iter().position(|a| *a == b'*');
        let tail = stop.map_or("?".to_string(), |n| (n + 1).to_string());
        let text = format!("{}{}fsTer{tail}", name(p), three(after));
        return Ok(change("frameshift", p, &old[p..=p], &[after], text));
    }
    let (before, now) = (&old[p..p_end], &new[p..p_new]);
    if codes.len() == mutant.len() && before.len() == 1 && now.len() == 1 {
        return Ok(change("missense", p, before, now, format!("{}{}", name(p), three(now[0]))));
    }
    let kind = match codes.len().cmp(&mutant.len()) {
        std::cmp::Ordering::Equal => "missense",
        std::cmp::Ordering::Greater => "inframe_deletion",
        std::cmp::Ordering::Less => "inframe_insertion",
    };
    Ok(change(kind, p, before, now, describe(&old, &new, (p, p_end, p_new), name, long)))
}

pub struct Balance {
    pub expected: [f64; 3],
    pub chi2: f64,
    pub chi2_p: f64,
    pub exact_p: f64,
    /// 1 less the heterozygotes seen over those expected.
    pub inbreeding: f64,
}

/// Whether the counts of AA, Aa and aa fit random mating. The exact p is that
/// of Wigginton, Cutler and Abecasis 2005: the chance of a count of
/// heterozygotes no likelier than the one seen, given the alleles.
pub fn hardy_weinberg(aa: usize, ab: usize, bb: usize) -> Option<Balance> {
    if aa.max(ab).max(bb) == 0 {
        return None;
    }
    // Counts this large square past what a whole number holds.
    let [aa, ab, bb] = [aa, ab, bb].map(|n| n as f64);
    let total = aa + ab + bb;
    let p = (2.0 * aa + ab) / (2.0 * total);
    let q = 1.0 - p;
    let expected = [p * p * total, 2.0 * p * q * total, q * q * total];
    let chi2: f64 = [aa, ab, bb]
        .iter()
        .zip(&expected)
        .filter(|(_, e)| **e > 0.0)
        .map(|(o, e)| (o - e).powi(2) / e)
        .sum();
    // The alleles fix every count once the rarer homozygotes are known.
    let (rare, common) = (aa.min(bb), aa.max(bb));
    let share = (2.0 * rare + ab) / (2.0 * total);
    let rest = 1.0 - share;
    let same = share * share + rest * rest;
    let alleles = binomial_raw(2.0 * rare + ab, 2.0 * common + ab, share, rest);
    let mass = |r: f64| {
        let (hets, c) = (ab - 2.0 * (r - rare), common + (r - rare));
        binomial_raw(hets, r + c, 2.0 * share * rest, same) * binomial_raw(r, c, share * share / same, rest * rest / same)
            / alleles
    };
    let step_up = |r: f64| {
        let (hets, c) = (ab - 2.0 * (r - rare), common + (r - rare));
        hets * (hets - 1.0) / (4.0 * (r + 1.0) * (c + 1.0))
    };
    let tail = |r: f64, side: f64| count_tail(r, side, total * (share * rest).powi(2), mass, step_up);
    // Rounding must not part two counts that are equally likely.
    let as_rare = |r: f64| mass(r) <= mass(rare) * (1.0 + 1e-11);
    let side = if step_up(rare) < 1.0 { 1.0 } else { -1.0 };
    // The count seen lies on one slope of the peak. On the other slope, halving
    // finds the nearest count that is as rare.
    let end = if side > 0.0 { -1.0 } else { rare + (ab / 2.0).floor() + 1.0 };
    let (mut outside, mut inside) = (end, rare);
    while (inside - outside).abs() > 1.0 {
        let middle = ((inside + outside) / 2.0).floor();
        if as_rare(middle) { outside = middle } else { inside = middle }
    }
    let other = if outside == end { 0.0 } else { tail(outside, -side) };
    let exact = tail(rare, side) + other;
    Some(Balance {
        chi2,
        // The upper tail of chi-squared with one degree of freedom.
        chi2_p: libm::erfc((chi2 / 2.0).sqrt()),
        exact_p: exact.min(1.0),
        inbreeding: if expected[1] > 0.0 { 1.0 - ab / expected[1] } else { 0.0 },
        expected,
    })
}

pub struct Linkage {
    pub d: f64,
    pub d_prime: f64,
    pub r2: f64,
}

/// Lewontin's D' and Hill and Robertson's r squared from the frequencies of
/// the haplotypes AB, Ab, aB and ab. None when either site does not vary.
pub fn linkage(f: [f64; 4]) -> Option<Linkage> {
    let total: f64 = f.iter().sum();
    let [ab, a_, b_, _] = f.map(|x| x / total);
    let (a, b) = (ab + a_, ab + b_);
    let spread = a * (1.0 - a) * b * (1.0 - b);
    if spread.is_nan() || spread <= 1e-15 {
        return None;
    }
    let d = ab - a * b;
    let most = if d >= 0.0 { (a * (1.0 - b)).min((1.0 - a) * b) } else { (a * b).min((1.0 - a) * (1.0 - b)) };
    Some(Linkage { d, d_prime: if most > 0.0 { d / most } else { 0.0 }, r2: d * d / spread })
}

/// Haplotype frequencies behind genotypes whose phase is not known, by the
/// expectation maximisation of Excoffier and Slatkin 1995. A genotype counts
/// copies of the second allele, so the answer is for 0-0, 0-1, 1-0 and 1-1.
pub fn haplotypes(x: &[usize], y: &[usize]) -> [f64; 4] {
    let mut sure = [0.0; 4];
    let mut doubtful = 0.0;
    for (a, b) in x.iter().zip(y) {
        match (a, b) {
            // Two heterozygotes are 00 with 11, or 01 with 10.
            (1, 1) => doubtful += 1.0,
            (a, b) => {
                let first = (a / 2, b / 2);
                let second = (a - a / 2, b - b / 2);
                sure[first.0 * 2 + first.1] += 1.0;
                sure[second.0 * 2 + second.1] += 1.0;
            }
        }
    }
    let total = 2.0 * x.len() as f64;
    let mut f = [0.25; 4];
    for _ in 0..1000 {
        let (cis, trans) = (f[0] * f[3], f[1] * f[2]);
        let share = if cis + trans > 0.0 { cis / (cis + trans) } else { 0.5 };
        let next = [
            (sure[0] + doubtful * share) / total,
            (sure[1] + doubtful * (1.0 - share)) / total,
            (sure[2] + doubtful * (1.0 - share)) / total,
            (sure[3] + doubtful * share) / total,
        ];
        let moved: f64 = next.iter().zip(&f).map(|(a, b)| (a - b).abs()).sum();
        f = next;
        if moved < 1e-13 {
            break;
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::super::codes::code;
    use super::super::seq::dna;
    use super::*;

    fn close(a: f64, b: f64, within: f64) {
        assert!((a - b).abs() <= within, "{a} is not within {within} of {b}");
    }

    fn change(cds: &str, at: usize, reference: &str, alternative: &str) -> (String, String, String) {
        let c = coding_change(
            &dna(cds).unwrap(),
            at,
            &dna(reference).unwrap(),
            &dna(alternative).unwrap(),
            code(1).unwrap(),
        )
        .unwrap();
        (c.kind.to_string(), c.coding, c.protein)
    }

    fn strings(a: &str, b: &str, c: &str) -> (String, String, String) {
        (a.into(), b.into(), c.into())
    }

    // Exon 1 of HBB (NM_000518.5) and changes that ClinVar names: HbS, HbC,
    // the codon 17 nonsense change and the codon 8 frameshift.
    #[test]
    fn haemoglobin_variants_have_their_published_names() {
        let hbb = "ATGGTGCATCTGACTCCTGAGGAGAAGTCTGCCGTTACTGCCCTGTGGGGCAAGGTGAACGTGGATGAAGTTGGTGGTGAGGCCCTGGGCAGG";
        assert_eq!(change(hbb, 19, "A", "T"), strings("missense", "c.20A>T", "p.Glu7Val"));
        assert_eq!(change(hbb, 18, "G", "A"), strings("missense", "c.19G>A", "p.Glu7Lys"));
        assert_eq!(change(hbb, 51, "A", "T"), strings("nonsense", "c.52A>T", "p.Lys18Ter"));
        assert_eq!(change(hbb, 24, "AAG", "G"), strings("frameshift", "c.25_26del", "p.Lys9ValfsTer14"));
        assert_eq!(change(hbb, 26, "G", "GG").0, "frameshift");
        assert_eq!(change(hbb, 8, "T", "C"), strings("synonymous", "c.9T>C", "p.His3="));
        assert_eq!(change(hbb, 0, "A", "G"), strings("start_lost", "c.1A>G", "p.Met1?"));
    }

    // The notation follows the HGVS recommendations 21.0 for deletion,
    // duplication, insertion and extension.
    #[test]
    fn length_changes_follow_hgvs() {
        let cds = "ATGAAACCCGGGTTTTAACCCTGA";
        assert_eq!(change(cds, 2, "GAAA", "G"), strings("inframe_deletion", "c.4_6del", "p.Lys2del"));
        assert_eq!(change(cds, 5, "A", "ACCC"), strings("inframe_insertion", "c.7_9dup", "p.Pro3dup"));
        assert_eq!(change(cds, 5, "A", "ATGG"), strings("inframe_insertion", "c.6_7insTGG", "p.Lys2_Pro3insTrp"));
        assert_eq!(change(cds, 15, "T", "C"), strings("stop_lost", "c.16T>C", "p.Ter6GlnextTer2"));
        let wrong = coding_change(
            &dna(cds).unwrap(),
            3,
            &dna("C").unwrap(),
            &dna("T").unwrap(),
            code(1).unwrap(),
        );
        assert!(wrong.err().unwrap().message.contains("has A at 3, not C"));
    }

    // Ford's scarlet tiger moths, as worked in the Wikipedia article on the
    // Hardy-Weinberg principle: expected 1467.4, 141.2 and 3.4, chi squared
    // 0.83. The exact values are from testdata/population.py.
    #[test]
    fn hardy_weinberg_on_the_scarlet_tiger_moth() {
        let b = hardy_weinberg(1469, 138, 5).unwrap();
        for (got, want) in b.expected.iter().zip([1467.4, 141.2, 3.4]) {
            close(*got, want, 0.05);
        }
        close(b.chi2, 0.83, 0.005);
        for line in include_str!("testdata/hardy_weinberg.tsv").lines() {
            let f: Vec<f64> = line.split('\t').map(|x| x.parse().unwrap()).collect();
            let b = hardy_weinberg(f[0] as usize, f[1] as usize, f[2] as usize).unwrap();
            close(b.chi2_p, f[3], 1e-12);
            close(b.exact_p, f[4], 1e-10);
        }
        assert!(hardy_weinberg(0, 0, 0).is_none());
    }

    #[test]
    fn hardy_weinberg_needs_no_more_for_huge_counts() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let p = |a, b, c| hardy_weinberg(a, b, c).map(|b| b.exact_p);
            let _ = done.send([
                p(3, 1_000_000_000_000_000, 0),
                p(1_000_000_000_000_000, 2_000_000_000_000_000, 1_000_000_000_000_000),
                p(25_001_000, 49_998_000, 25_001_000),
                p(500_015_000, 999_970_000, 500_015_000),
            ]);
        });
        let [mixed, even, near, off] =
            wait.recv_timeout(std::time::Duration::from_secs(10)).expect("the test ends").map(|p| p.unwrap());
        assert_eq!(mixed, 0.0);
        close(even, 1.0, 1e-6);
        // Summed term by term in numpy's long doubles.
        close(near, 0.6891565195634625, 1e-9);
        close(off, 0.17971249505481904, 1e-9);
    }

    // Tables worked in fractions, and genotypes whose likelihood was
    // maximised with scipy, by testdata/population.py.
    #[test]
    fn linkage_matches_the_definitions() {
        let l = linkage([474.0, 611.0, 142.0, 773.0]).unwrap();
        close(l.d, 0.06991, 1e-12);
        close(l.d_prime, 0.496_132_283_017_528_93, 1e-12);
        close(l.r2, 0.092_391_273_289_884_25, 1e-12);
        assert!(linkage([1.0, 0.0, 1.0, 0.0]).is_none());
        let full = linkage([0.5, 0.0, 0.0, 0.5]).unwrap();
        assert_eq!((full.d_prime, full.r2), (1.0, 1.0));
    }

    #[test]
    fn unphased_genotypes_give_the_likeliest_haplotypes() {
        for line in include_str!("testdata/haplotypes.tsv").lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let digits = |s: &str| s.bytes().map(|b| usize::from(b - b'0')).collect::<Vec<_>>();
            let got = haplotypes(&digits(f[0]), &digits(f[1]));
            for (g, w) in got.iter().zip(&f[2..]) {
                close(*g, w.parse().unwrap(), 2e-5);
            }
        }
    }
}
