//! Sequences. A nucleotide is a four bit set of the bases it may be, which is
//! the IUPAC alphabet and also the packing BAM uses, so a read moves between a
//! file and a value without being decoded.

use super::codes::Code;
use monty_vm::{Error, Result};
use std::sync::Arc;

pub const A: u8 = 1;
pub const C: u8 = 2;
pub const G: u8 = 4;
pub const T: u8 = 8;
pub const N: u8 = 15;

/// Letter of each base set. Index 0 is an empty set, which no sequence holds.
pub const DNA_LETTERS: &[u8; 16] = b"=ACMGRSVTWYHKDBN";
pub const RNA_LETTERS: &[u8; 16] = b"=ACMGRSVUWYHKDBN";

const BAD: u8 = 0xff;

const fn encoder(letters: &[u8; 16]) -> [u8; 256] {
    let mut out = [BAD; 256];
    let mut i = 1;
    while i < 16 {
        out[letters[i] as usize] = i as u8;
        out[letters[i].to_ascii_lowercase() as usize] = i as u8;
        i += 1;
    }
    out
}

pub static DNA_CODE: [u8; 256] = encoder(DNA_LETTERS);
static RNA_CODE: [u8; 256] = encoder(RNA_LETTERS);

const fn unpacker() -> [[u8; 2]; 256] {
    let mut out = [[0; 2]; 256];
    let mut i = 0;
    while i < 256 {
        out[i] = [(i >> 4) as u8, (i & 15) as u8];
        i += 1;
    }
    out
}

static UNPACK: [[u8; 2]; 256] = unpacker();

/// The set of bases that pair with a set of bases.
pub fn complement(code: u8) -> u8 {
    (code & A) << 3 | (code & C) << 1 | (code & G) >> 1 | (code & T) >> 3
}

/// 0 to 3 for A, C, G and T, which orders k-mers alphabetically.
pub fn two_bit(code: u8) -> Option<u8> {
    if code.is_power_of_two() { Some(code.trailing_zeros() as u8) } else { None }
}

/// Two bases a byte, the earlier one in the high half. A slice shares the
/// buffer of the sequence it came from.
#[derive(Clone)]
pub struct Nuc {
    data: Arc<[u8]>,
    start: usize,
    len: usize,
}

impl Nuc {
    pub fn from_codes(codes: &[u8]) -> Nuc {
        let data: Vec<u8> =
            codes.chunks(2).map(|c| c[0] << 4 | c.get(1).copied().unwrap_or(0)).collect();
        Nuc { data: data.into(), start: 0, len: codes.len() }
    }

    /// Bases already packed, `len` of them.
    pub fn from_packed(data: &[u8], len: usize) -> Nuc {
        Nuc { data: data.into(), start: 0, len }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, i: usize) -> u8 {
        let at = self.start + i;
        let byte = self.data[at / 2];
        if at.is_multiple_of(2) { byte >> 4 } else { byte & 15 }
    }

    pub fn slice(&self, a: usize, b: usize) -> Nuc {
        Nuc { data: self.data.clone(), start: self.start + a, len: b - a }
    }

    /// One base a byte, for a loop that visits them all.
    pub fn codes(&self) -> Vec<u8> {
        self.codes_in(0, self.len)
    }

    pub fn codes_in(&self, a: usize, b: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(b - a + 2);
        let (mut at, end) = (self.start + a, self.start + b);
        if at % 2 == 1 && at < end {
            out.push(self.data[at / 2] & 15);
            at += 1;
        }
        for byte in &self.data[at / 2..end.div_ceil(2).max(at / 2)] {
            out.extend_from_slice(&UNPACK[*byte as usize]);
        }
        out.truncate(b - a);
        out
    }

    /// The bases packed from an even start, for a file that wants them so.
    pub fn packed(&self) -> std::borrow::Cow<'_, [u8]> {
        if self.start.is_multiple_of(2) && self.len.is_multiple_of(2) {
            let a = self.start / 2;
            return self.data[a..a + self.len / 2].into();
        }
        self.codes().chunks(2).map(|c| c[0] << 4 | c.get(1).copied().unwrap_or(0)).collect()
    }

    pub fn letters(&self, alphabet: &[u8; 16]) -> String {
        self.codes().iter().map(|c| alphabet[*c as usize] as char).collect()
    }

    pub fn reverse_complement(&self) -> Nuc {
        let mut codes = self.codes();
        codes.reverse();
        codes.iter_mut().for_each(|c| *c = complement(*c));
        Nuc::from_codes(&codes)
    }

    pub fn complement(&self) -> Nuc {
        let mut codes = self.codes();
        codes.iter_mut().for_each(|c| *c = complement(*c));
        Nuc::from_codes(&codes)
    }

    /// How many times each of the sixteen base sets occurs.
    pub fn tally(&self) -> [usize; 16] {
        let mut out = [0; 16];
        self.codes().iter().for_each(|c| out[*c as usize] += 1);
        out
    }

    /// The share of G and C among the bases that are one or the other. A base
    /// that could be either counts on neither side.
    pub fn gc(&self) -> f64 {
        let t = self.tally();
        let strong = t[G as usize] + t[C as usize] + t[(G | C) as usize];
        let weak = t[A as usize] + t[T as usize] + t[(A | T) as usize];
        if strong + weak == 0 { 0.0 } else { strong as f64 / (strong + weak) as f64 }
    }

    pub fn translate(&self, code: &Code, to_stop: bool) -> Protein {
        let codes = self.codes();
        let mut out = Vec::with_capacity(codes.len() / 3);
        for c in codes.chunks_exact(3) {
            let aa = code.amino(c[0], c[1], c[2]);
            if to_stop && aa == b'*' {
                break;
            }
            out.push(aa);
        }
        Protein::from_letters(out)
    }
}

impl PartialEq for Nuc {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.codes() == other.codes()
    }
}

fn encode(text: &str, table: &[u8; 256], kind: &str) -> Result<Nuc> {
    let mut codes = Vec::with_capacity(text.len());
    for (i, byte) in text.bytes().enumerate() {
        let code = table[byte as usize];
        if code == BAD {
            let letter = text[..].chars().nth(i).unwrap_or('?');
            return Err(Error::new(format!("'{letter}' at position {i} is not {kind} base"), 0));
        }
        codes.push(code);
    }
    Ok(Nuc::from_codes(&codes))
}

pub fn dna(text: &str) -> Result<Nuc> {
    encode(text, &DNA_CODE, "a DNA").map_err(|e| {
        if text.contains(['U', 'u']) { e.hint("bio.rna reads a sequence written with U") } else { e }
    })
}

pub fn rna(text: &str) -> Result<Nuc> {
    encode(text, &RNA_CODE, "an RNA").map_err(|e| {
        if text.contains(['T', 't']) { e.hint("bio.dna(text).transcribe() turns DNA into RNA") } else { e }
    })
}

/// One letter a byte. Twenty amino acids, the ambiguity letters B, J, X and Z,
/// the rare O and U, and `*` for a stop.
#[derive(Clone)]
pub struct Protein {
    data: Arc<[u8]>,
    start: usize,
    len: usize,
}

impl Protein {
    /// Letters already known to be amino acids.
    pub fn from_letters(letters: Vec<u8>) -> Protein {
        Protein { start: 0, len: letters.len(), data: letters.into() }
    }

    pub fn parse(text: &str) -> Result<Protein> {
        let mut out = Vec::with_capacity(text.len());
        for (i, ch) in text.chars().enumerate() {
            if !ch.is_ascii_alphabetic() && ch != '*' {
                return Err(Error::new(format!("'{ch}' at position {i} is not an amino acid"), 0));
            }
            out.push(ch.to_ascii_uppercase() as u8);
        }
        Ok(Protein::from_letters(out))
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn letters(&self) -> &[u8] {
        &self.data[self.start..self.start + self.len]
    }

    pub fn text(&self) -> String {
        self.letters().iter().map(|b| *b as char).collect()
    }

    pub fn slice(&self, a: usize, b: usize) -> Protein {
        Protein { data: self.data.clone(), start: self.start + a, len: b - a }
    }
}

/// Phred scores, one byte each. A score q says the call is wrong with
/// probability 10^(-q/10).
#[derive(Clone)]
pub struct Quality(pub Arc<[u8]>);

pub fn error_rate(q: u8) -> f64 {
    10f64.powf(-f64::from(q) / 10.0)
}

impl Quality {
    pub fn parse(text: &[u8], offset: u8) -> std::result::Result<Quality, String> {
        let mut out = Vec::with_capacity(text.len());
        for b in text {
            if *b < offset || *b > b'~' {
                return Err(format!("'{}' is not a quality score", *b as char));
            }
            out.push(b - offset);
        }
        Ok(Quality(out.into()))
    }

    /// The scores as a FASTQ writes them. Its alphabet ends at 93.
    pub fn text(&self) -> String {
        self.0.iter().map(|q| ((*q).min(93) + 33) as char).collect()
    }

    pub fn expected_errors(&self) -> f64 {
        self.0.iter().map(|q| error_rate(*q)).sum()
    }

    /// Where to cut a read so the part kept has the best run of scores above
    /// `cutoff`, the rule `bwa -q` uses.
    pub fn trim_point(&self, cutoff: f64) -> usize {
        let (mut sum, mut best, mut at) = (0.0, 0.0, self.0.len());
        for (i, q) in self.0.iter().enumerate().rev() {
            sum += cutoff - f64::from(*q);
            if sum < 0.0 {
                break;
            }
            if sum > best {
                (best, at) = (sum, i);
            }
        }
        at
    }
}

/// A stretch from a start codon to the stop that closes it.
pub struct Orf {
    pub start: usize,
    pub end: usize,
    pub reverse: bool,
    pub frame: usize,
    pub protein: Protein,
}

/// Every reading frame of both strands, longest protein first. Each runs from
/// the first start codon after a stop to the next stop, which it includes.
pub fn orfs(seq: &Nuc, code: &Code, min: usize, any_start: bool) -> Vec<Orf> {
    let mut out = Vec::new();
    let n = seq.len();
    for reverse in [false, true] {
        let codes = if reverse { seq.reverse_complement().codes() } else { seq.codes() };
        for frame in 0..3.min(n) {
            let mut open: Option<usize> = None;
            for (k, c) in codes[frame..].chunks_exact(3).enumerate() {
                let at = frame + 3 * k;
                let starts = if any_start { code.is_start(c) } else { c == [A, T, G] };
                if open.is_none() && starts {
                    open = Some(at);
                } else if code.amino(c[0], c[1], c[2]) == b'*' {
                    let Some(from) = open.take() else { continue };
                    if (at - from) / 3 < min {
                        continue;
                    }
                    let mut protein: Vec<u8> = codes[from..at]
                        .chunks_exact(3)
                        .map(|c| code.amino(c[0], c[1], c[2]))
                        .collect();
                    // The initiator tRNA carries methionine whatever the codon.
                    protein[0] = b'M';
                    let (start, end) = if reverse { (n - at - 3, n - from) } else { (from, at + 3) };
                    out.push(Orf { start, end, reverse, frame, protein: Protein::from_letters(protein) });
                }
            }
        }
    }
    out.sort_by_key(|o| (std::cmp::Reverse(o.protein.len()), o.start));
    out
}

#[cfg(test)]
mod tests {
    use super::super::codes::code;
    use super::*;

    #[test]
    fn slices_agree_with_text_at_every_offset() {
        let text = "ACGTRYSWKMBDHVNACGTTGCA";
        let seq = dna(text).unwrap();
        for a in 0..=text.len() {
            for b in a..=text.len() {
                let part = seq.slice(a, b);
                assert_eq!(part.letters(DNA_LETTERS), text[a..b]);
                assert_eq!(Nuc::from_packed(&part.packed(), b - a).letters(DNA_LETTERS), text[a..b]);
            }
        }
    }

    // Biopython 1.89, Seq("ACGTRYSWKMBDHVN").reverse_complement().
    #[test]
    fn reverse_complement_covers_the_iupac_alphabet() {
        let seq = dna("ACGTRYSWKMBDHVN").unwrap();
        assert_eq!(seq.reverse_complement().letters(DNA_LETTERS), "NBDHVKMWSRYACGT");
    }

    // The example in the Biopython tutorial, section 3.8.
    #[test]
    fn translation_matches_the_biopython_tutorial() {
        let seq = dna("ATGGCCATTGTAATGGGCCGCTGAAAGGGTGCCCGATAG").unwrap();
        let standard = code(1).unwrap();
        assert_eq!(seq.translate(standard, false).text(), "MAIVMGR*KGAR*");
        assert_eq!(seq.translate(standard, true).text(), "MAIVMGR");
        assert_eq!(seq.translate(code(2).unwrap(), false).text(), "MAIVMGRWKGAR*");
    }

    #[test]
    fn an_ambiguous_codon_translates_when_every_reading_agrees() {
        let t = |s: &str| dna(s).unwrap().translate(code(1).unwrap(), false).text();
        assert_eq!(t("GGNMGRRAYSARYTANNNTAR"), "GRBZLX*");
        assert_eq!(t("ATHYTR"), "IL");
        assert_eq!(t("MTT"), "J");
    }

    #[test]
    fn a_letter_outside_the_alphabet_is_named() {
        let e = dna("ACGU").err().unwrap();
        assert_eq!(e.message, "'U' at position 3 is not a DNA base");
        assert!(e.hint.unwrap().contains("bio.rna"));
        assert!(dna("AC-é").is_err());
        assert!(Protein::parse("MK-").is_err());
    }

    #[test]
    fn open_reading_frames_are_found_on_both_strands() {
        let coding = "ATGAAACCCGGGTTTTAA";
        let forward = dna(&format!("CC{coding}CC")).unwrap();
        let found = orfs(&forward, code(1).unwrap(), 3, false);
        assert_eq!((found[0].start, found[0].end, found[0].reverse), (2, 20, false));
        assert_eq!(found[0].protein.text(), "MKPGF");
        let back = orfs(&forward.reverse_complement(), code(1).unwrap(), 3, false);
        assert_eq!((back[0].start, back[0].end, back[0].reverse), (2, 20, true));
        assert_eq!(back[0].protein.text(), "MKPGF");
    }

    // Li, bwa 0.7 `bwa_trim_read`: argmax over x of the sum of (INT - q) from x.
    #[test]
    fn quality_trimming_follows_bwa() {
        let q = Quality::parse(b"IIIII#####", 33).unwrap();
        assert_eq!(q.trim_point(20.0), 5);
        assert_eq!(Quality::parse(b"IIIII", 33).unwrap().trim_point(20.0), 5);
        assert!((q.expected_errors() - (5.0 * 1e-4 + 5.0 * 10f64.powf(-0.2))).abs() < 1e-12);
    }
}
