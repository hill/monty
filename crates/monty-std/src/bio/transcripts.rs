//! Coding sequences put together from an annotation, and what a change to the
//! genome does to the protein of one.

use super::codes::Code;
use super::popgen::{coding_change, Change};
use super::seq::Nuc;
use super::tables::Feature;
use monty_vm::{Error, Result};
use std::collections::HashMap;

pub struct Transcript {
    pub id: String,
    pub gene: Option<String>,
    pub chrom: String,
    pub reverse: bool,
    /// Coding ranges in the order of the genome, none touching the next.
    pub coding: Vec<(usize, usize)>,
    /// Bases before the first whole codon, in a gene model with no start.
    pub skip: usize,
}

fn attribute<'a>(f: &'a Feature, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| f.attributes.iter().find(|a| a.0 == *n)).map(|a| a.1.as_str())
}

/// The transcripts that code for something, in the order they first appear.
pub fn transcripts(features: &[Feature]) -> Result<Vec<Transcript>> {
    let parents: HashMap<&str, &str> = features
        .iter()
        .filter_map(|f| Some((attribute(f, &["ID"])?, attribute(f, &["gene_name", "gene", "Parent"])?)))
        .collect();
    let mut order: Vec<&str> = Vec::new();
    let mut parts: HashMap<&str, Vec<&Feature>> = HashMap::new();
    // GTF leaves the stop codon out of the CDS and gives it a line of its own.
    for f in features.iter().filter(|f| f.kind == "CDS" || f.kind == "stop_codon") {
        // GFF3 lets one line belong to several transcripts.
        for id in attribute(f, &["transcript_id", "Parent"]).unwrap_or("").split(',').filter(|id| !id.is_empty()) {
            let entry = parts.entry(id).or_default();
            if entry.is_empty() {
                order.push(id);
            }
            entry.push(f);
        }
    }
    let build = |id: &str| {
        let mut own = parts[id].clone();
        own.sort_by_key(|f| (f.start, f.end));
        let first = own[0];
        if own.iter().any(|f| f.chrom != first.chrom || f.strand != first.strand) {
            return Err(Error::new(format!("the coding parts of '{id}' are on different strands or chromosomes"), 0));
        }
        let reverse = first.strand.as_deref() == Some("-");
        let mut coding: Vec<(usize, usize)> = Vec::new();
        for f in &own {
            match coding.last_mut() {
                Some(last) if f.start <= last.1 => last.1 = last.1.max(f.end),
                _ => coding.push((f.start, f.end)),
            }
        }
        let opening = if reverse { own.iter().rev().find(|f| f.kind == "CDS") } else { own.iter().find(|f| f.kind == "CDS") };
        let gene = attribute(first, &["gene_name", "gene", "gene_id"]).or(parents.get(id).copied());
        Ok(Transcript {
            id: id.to_string(),
            gene: gene.map(String::from),
            chrom: first.chrom.clone(),
            reverse,
            coding,
            skip: opening.and_then(|f| f.phase).unwrap_or(0),
        })
    };
    order.into_iter().map(build).collect()
}

impl Transcript {
    pub fn sequence(&self, mut fetch: impl FnMut(&str, usize, usize) -> Result<Nuc>) -> Result<Nuc> {
        let mut codes = Vec::new();
        for (start, end) in &self.coding {
            codes.extend(fetch(&self.chrom, *start, *end)?.codes());
        }
        let whole = Nuc::from_codes(&codes);
        let whole = if self.reverse { whole.reverse_complement() } else { whole };
        Ok(whole.slice(self.skip.min(whole.len()), whole.len()))
    }

    /// Where a position of the genome falls in the coding sequence.
    pub fn position(&self, at: usize) -> Option<usize> {
        let mut before = 0;
        let mut found = None;
        for (start, end) in &self.coding {
            if (*start..*end).contains(&at) {
                found = Some(before + at - start);
            }
            before += end - start;
        }
        let along = found?;
        if self.reverse { before - 1 - along } else { along }.checked_sub(self.skip)
    }

    /// None for a change that touches no coding base. `cds` is what `sequence`
    /// gives.
    pub fn annotate(&self, cds: &Nuc, start: usize, before: &Nuc, after: &Nuc, code: &Code) -> Result<Option<Change>> {
        // VCF anchors an insertion or deletion on the base in front of it,
        // which may lie outside the exon.
        let same = (0..before.len().min(after.len())).take_while(|i| before.get(*i) == after.get(*i)).count();
        let (before, after) = (before.slice(same, before.len()), after.slice(same, after.len()));
        let (start, end) = (start + same, start + same + before.len());
        if before.is_empty() && after.is_empty() {
            return Err(Error::new("the reference and the alternative are the same", 0));
        }
        let touched = self.coding.iter().find(|c| {
            if before.is_empty() { c.0 <= start && start <= c.1 } else { c.0 < end && start < c.1 }
        });
        let Some(exon) = touched else { return Ok(None) };
        let inside = if before.is_empty() { exon.0 < start && start < exon.1 } else { exon.0 <= start && end <= exon.1 };
        let first = if self.reverse { end - 1 } else { start };
        let Some(at) = self.position(first).filter(|_| inside) else {
            return Ok(Some(Change {
                kind: "exon_boundary",
                residue: self.position(start.clamp(exon.0, exon.1 - 1)).unwrap_or(0) / 3 + 1,
                before: String::new(),
                after: String::new(),
                coding: "c.?".into(),
                protein: "p.?".into(),
            }));
        };
        let turned = |s: &Nuc| if self.reverse { s.reverse_complement() } else { s.clone() };
        coding_change(cds, at, &turned(&before), &turned(&after), code).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::super::codes::code;
    use super::super::seq::{dna, DNA_LETTERS};
    use super::*;

    fn feature(kind: &str, start: usize, end: usize, strand: &str, phase: usize, attributes: &[(&str, &str)]) -> Feature {
        Feature {
            chrom: "c".into(),
            source: None,
            kind: kind.into(),
            start,
            end,
            score: None,
            strand: Some(strand.into()),
            phase: Some(phase),
            attributes: attributes.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    // ATG GCC | AAA TGG TAA, split across two exons, with the split inside
    // the second codon. Worked by hand from the standard code.
    const GENOME: &str = "TTATGGCGTAAGTCAGCAAATGGTAACC";

    #[test]
    fn a_gene_reads_the_same_on_either_strand() {
        let forward = dna(GENOME).unwrap();
        let n = forward.len();
        let backward = forward.reverse_complement();
        let own = [("transcript_id", "t1"), ("gene_name", "G")];
        let f = [
            feature("CDS", 2, 7, "+", 0, &own),
            feature("CDS", 16, 23, "+", 1, &own),
            feature("stop_codon", 23, 26, "+", 0, &own),
        ];
        let r = [
            feature("CDS", n - 23, n - 16, "-", 1, &own),
            feature("CDS", n - 7, n - 2, "-", 0, &own),
            feature("stop_codon", n - 26, n - 23, "-", 0, &own),
        ];
        let (f, r) = (transcripts(&f).unwrap().remove(0), transcripts(&r).unwrap().remove(0));
        assert_eq!((f.coding.len(), r.coding.len(), f.gene.as_deref()), (2, 2, Some("G")));
        let fs = f.sequence(|_, a, b| Ok(forward.slice(a, b))).unwrap();
        let rs = r.sequence(|_, a, b| Ok(backward.slice(a, b))).unwrap();
        assert_eq!(fs.letters(DNA_LETTERS), "ATGGCCAAATGGTAA");
        assert!(fs == rs);
        let standard = code(1).unwrap();
        for (at, before, after, kind, protein) in [
            (2 + 3, "G", "A", "missense", "p.Ala2Thr"),
            (16, "C", "T", "synonymous", "p.Ala2="),
            (21, "G", "A", "nonsense", "p.Trp4Ter"),
            (5, "GC", "G", "frameshift", ""),
        ] {
            let (b, a) = (dna(before).unwrap(), dna(after).unwrap());
            let x = f.annotate(&fs, at, &b, &a, standard).unwrap().unwrap();
            let there = n - at - b.len();
            let y = r.annotate(&rs, there, &b.reverse_complement(), &a.reverse_complement(), standard);
            let y = y.unwrap().unwrap();
            assert_eq!((x.kind, &x.coding, &x.protein), (y.kind, &y.coding, &y.protein));
            assert_eq!(x.kind, kind);
            assert!(protein.is_empty() || x.protein == protein, "{}", x.protein);
        }
        let intron = f.annotate(&fs, 9, &dna("A").unwrap(), &dna("C").unwrap(), standard).unwrap();
        assert!(intron.is_none());
        let edge = f.annotate(&fs, 5, &dna("GCGT").unwrap(), &dna("G").unwrap(), standard).unwrap().unwrap();
        assert_eq!(edge.kind, "exon_boundary");
    }
}
