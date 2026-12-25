//! Sequences, their chemistry and their k-mers.

use super::super::codes::{Code, CODES};
use super::super::io::Source;
use super::super::kmers::{self, Counts};
use super::super::seq::{self, orfs, Nuc, Protein, Quality, A, C, DNA_LETTERS, G, RNA_LETTERS, T};
use super::super::{chemistry, fasta, search};
use super::glue::*;
use monty_vm::{Result, Value};

fn protein(v: &Value) -> Result<&Protein> {
    v.downcast::<Protein>()
}

pub fn quality(v: &Value) -> Result<&Quality> {
    v.downcast::<Quality>()
}

fn put(p: Protein) -> Value {
    Value::object(p)
}

fn hits(found: Vec<(usize, usize)>) -> Value {
    Value::list(found.into_iter().map(|(at, off)| record(&["start", "mismatches"], vec![num(at), num(off)])).collect())
}

fn apart(a: &[u8], b: &[u8]) -> Result<Value> {
    if a.len() != b.len() {
        return err(format!("hamming wants equal lengths, and these are {} and {}", a.len(), b.len()));
    }
    Ok(num(search::hamming(a, b)))
}

fn salt(a: &[Value]) -> Result<chemistry::Salt> {
    Ok(chemistry::Salt { sodium: a[0].as_num()?, magnesium: a[1].as_num()?, dntp: a[2].as_num()? })
}

/// Counts a whole FASTA or FASTQ without making a value of each record.
fn count_file(path: &str, k: usize, canonical: bool) -> Result<Counts> {
    const ENOUGH: usize = 1 << 25;
    let mut src = Source::open(path)?;
    let scored = src.peek()?.first() == Some(&b'@');
    let mut counts = Counts::new(k, canonical);
    let (mut waiting, mut bases): (Vec<Nuc>, usize) = (Vec::new(), 0);
    loop {
        let next = if scored {
            fasta::next_fastq(&mut src)?.map(|r| r.seq)
        } else {
            fasta::next_fasta(&mut src, false)?.map(|e| Nuc::from_codes(&e.symbols))
        };
        let last = next.is_none();
        if let Some(seq) = next {
            bases += seq.len();
            waiting.push(seq);
        }
        if last || bases >= ENOUGH {
            counts.add(&waiting);
            waiting.clear();
            bases = 0;
        }
        if last {
            return Ok(counts);
        }
    }
}

pub const NATIVES: &Natives = &[
    ("dna", |_, a| Ok(put_dna(seq::dna(a[0].as_str()?)?))),
    ("rna", |_, a| Ok(put_rna(seq::rna(a[0].as_str()?)?))),
    ("protein", |_, a| Ok(put(Protein::parse(a[0].as_str()?)?))),
    ("text", |_, a| Ok(text(&dna(&a[0])?.letters(DNA_LETTERS)))),
    ("size", |_, a| Ok(num(dna(&a[0])?.len()))),
    ("slice", |_, a| {
        let s = dna(&a[0])?;
        let (x, y) = ends(&a[1], &a[2], s.len())?;
        Ok(put_dna(s.slice(x, y)))
    }),
    ("joined", |_, a| {
        let mut codes = Vec::new();
        for part in a[0].to_values()? {
            codes.extend(dna(&part)?.codes());
        }
        Ok(put_dna(Nuc::from_codes(&codes)))
    }),
    ("gc", |_, a| Ok(Value::Num(dna(&a[0])?.gc()))),
    ("composition", |_, a| {
        let t = dna(&a[0])?.tally();
        let plain = [A, C, G, T].map(|b| t[b as usize]);
        let mut row: Vec<Value> = plain.iter().map(|n| num(*n)).collect();
        row.push(num(t.iter().sum::<usize>() - plain.iter().sum::<usize>()));
        Ok(record(&["a", "c", "g", "t", "other"], row))
    }),
    ("reverse_complement", |_, a| Ok(put_dna(dna(&a[0])?.reverse_complement()))),
    ("complement", |_, a| Ok(put_dna(dna(&a[0])?.complement()))),
    // The packed form is the same for both, since U stands where T does.
    ("transcribe", |_, a| Ok(put_rna(dna(&a[0])?.clone()))),
    ("translate", |_, a| Ok(put(dna(&a[0])?.translate(genetic_code(&a[1])?, a[2].as_bool()?)))),
    ("find", |_, a| {
        let (s, p) = (dna(&a[0])?.codes(), dna(&a[1])?.codes());
        Ok(hits(search::find(&s, &p, a[2].as_count("mismatches")?, search::accepts_base)))
    }),
    ("hamming", |_, a| apart(&dna(&a[0])?.codes(), &dna(&a[1])?.codes())),
    ("edit_distance", |_, a| Ok(num(search::edit_distance(&dna(&a[0])?.codes(), &dna(&a[1])?.codes())))),
    ("orfs", |_, a| {
        let names = ["start", "end", "strand", "frame", "protein"];
        let found = orfs(dna(&a[0])?, genetic_code(&a[2])?, a[1].as_count("a length")?, a[3].as_bool()?);
        let row = |o: seq::Orf| {
            record(&names, vec![num(o.start), num(o.end), strand(o.reverse), num(o.frame), put(o.protein)])
        };
        Ok(Value::list(found.into_iter().map(row).collect()))
    }),
    ("genetic_codes", |_, _| {
        let row = |c: &Code| record(&["code", "name"], vec![num(c.id as usize), text(c.name)]);
        Ok(Value::list(CODES.iter().map(row).collect()))
    }),
    ("codon_usage", |_, a| {
        let rows = chemistry::codon_usage(dna(&a[0])?, genetic_code(&a[1])?);
        let row = |(codon, aa, n): (String, u8, usize)| {
            record(&["codon", "amino", "count"], vec![text(&codon), text(&(aa as char).to_string()), num(n)])
        };
        Ok(Value::list(rows.into_iter().map(row).collect()))
    }),
    ("melting_temperature", |_, a| {
        chemistry::melting(dna(&a[0])?, &salt(&a[1..4])?, a[4].as_num()?, a[5].as_num()?).map(Value::Num)
    }),
    ("melting_wallace", |_, a| chemistry::wallace(dna(&a[0])?).map(Value::Num)),
    ("melting_gc", |_, a| chemistry::melting_by_gc(dna(&a[0])?, &salt(&a[1..4])?).map(Value::Num)),
    ("mass", |_, a| chemistry::nucleotide_mass(dna(&a[0])?, false).map(Value::Num)),
    ("rna_text", |_, a| Ok(text(&rna(&a[0])?.letters(RNA_LETTERS)))),
    ("rna_size", |_, a| Ok(num(rna(&a[0])?.len()))),
    ("rna_slice", |_, a| {
        let s = rna(&a[0])?;
        let (x, y) = ends(&a[1], &a[2], s.len())?;
        Ok(put_rna(s.slice(x, y)))
    }),
    ("rna_reverse_complement", |_, a| Ok(put_rna(rna(&a[0])?.reverse_complement()))),
    ("rna_translate", |_, a| Ok(put(rna(&a[0])?.translate(genetic_code(&a[1])?, a[2].as_bool()?)))),
    ("reverse_transcribe", |_, a| Ok(put_dna(rna(&a[0])?.clone()))),
    ("rna_mass", |_, a| chemistry::nucleotide_mass(rna(&a[0])?, true).map(Value::Num)),
    ("protein_text", |_, a| Ok(text(&protein(&a[0])?.text()))),
    ("protein_size", |_, a| Ok(num(protein(&a[0])?.len()))),
    ("protein_slice", |_, a| {
        let s = protein(&a[0])?;
        let (x, y) = ends(&a[1], &a[2], s.len())?;
        Ok(put(s.slice(x, y)))
    }),
    ("protein_find", |_, a| {
        let (s, p) = (protein(&a[0])?, protein(&a[1])?);
        Ok(hits(search::find(s.letters(), p.letters(), a[2].as_count("mismatches")?, search::accepts_amino)))
    }),
    ("protein_hamming", |_, a| apart(protein(&a[0])?.letters(), protein(&a[1])?.letters())),
    ("protein_edit_distance", |_, a| {
        Ok(num(search::edit_distance(protein(&a[0])?.letters(), protein(&a[1])?.letters())))
    }),
    ("protein_mass", |_, a| chemistry::protein_mass(protein(&a[0])?.letters()).map(Value::Num)),
    ("hydropathy", |_, a| Ok(Value::Num(chemistry::hydropathy(protein(&a[0])?.letters())))),
    ("charge", |_, a| Ok(Value::Num(chemistry::charge(protein(&a[0])?.letters(), a[1].as_num()?)))),
    ("isoelectric_point", |_, a| Ok(Value::Num(chemistry::isoelectric_point(protein(&a[0])?.letters())))),
    ("quality", |_, a| match Quality::parse(a[0].as_str()?.as_bytes(), small(&a[1], "an offset")?) {
        Ok(q) => Ok(Value::object(q)),
        Err(message) => err(message),
    }),
    ("quality_text", |_, a| Ok(text(&quality(&a[0])?.text()))),
    ("scores", |_, a| Ok(Value::nums(quality(&a[0])?.0.iter().map(|q| f64::from(*q)).collect()))),
    ("expected_errors", |_, a| Ok(Value::Num(quality(&a[0])?.expected_errors()))),
    ("trim_point", |_, a| Ok(num(quality(&a[0])?.trim_point(a[1].as_num()?)))),
    ("quality_slice", |_, a| {
        let q = quality(&a[0])?;
        let (x, y) = ends(&a[1], &a[2], q.0.len())?;
        Ok(Value::object(Quality(q.0[x..y].into())))
    }),
    ("base_call", |host, a| {
        let (s, q, i) = (dna(&a[0])?, quality(&a[1])?, a[2].as_count("a position")?);
        if i >= s.len() || i >= q.0.len() {
            return err(format!("position {i} is outside a read of {}", s.len()));
        }
        let options = ["A", "C", "G", "T"].map(text);
        // With no call, or a score of 0, any base is as likely as another.
        let chances = match seq::two_bit(s.get(i)) {
            None => [0.25; 4],
            Some(b) => {
                let e = seq::error_rate(q.0[i]).min(0.75);
                std::array::from_fn(|k| if k == b as usize { 1.0 - e } else { e / 3.0 })
            }
        };
        Ok(weighted(host, &options, &chances, "base"))
    }),
    ("kmers", |_, a| {
        let k = word_size(&a[1])?;
        let mut out = Vec::new();
        kmers::each(&dna(&a[0])?.codes(), k, |_, f, _| out.push(text(&kmers::text(f, k))));
        Ok(Value::list(out))
    }),
    ("count_kmers", |_, a| {
        let mut counts = Counts::new(word_size(&a[1])?, a[2].as_bool()?);
        let seqs = a[0].to_values()?;
        counts.add(&seqs.iter().map(|s| dna(s).cloned()).collect::<Result<Vec<Nuc>>>()?);
        Ok(hold("Kmers", counts))
    }),
    ("count_file_kmers", |_, a| Ok(hold("Kmers", count_file(a[0].as_str()?, word_size(&a[1])?, a[2].as_bool()?)?))),
    ("kmer_count", |_, a| {
        let counts = held::<Counts>(&a[0])?;
        let kmer = dna(&a[1])?;
        match counts.get(kmer) {
            Some(n) => Ok(num(n as usize)),
            None => err(format!("these are counts of {} bases at a time, not {}", counts.k, kmer.len())),
        }
    }),
    ("distinct", |_, a| Ok(num(held::<Counts>(&a[0])?.distinct()))),
    ("total", |_, a| Ok(Value::Num(held::<Counts>(&a[0])?.total() as f64))),
    ("commonest", |_, a| {
        let top = held::<Counts>(&a[0])?.top(a[1].as_count("a count")?);
        let row = |(kmer, n): (String, u32)| record(&["kmer", "count"], vec![text(&kmer), num(n as usize)]);
        Ok(Value::list(top.into_iter().map(row).collect()))
    }),
    ("spectrum", |_, a| match a[1].as_count("a count")? {
        0 => err("a spectrum wants at least one bin"),
        bins if bins > 1_000_000 => err(format!("a spectrum holds up to 1000000 bins, not {bins}")),
        most => Ok(Value::nums(held::<Counts>(&a[0])?.spectrum(most))),
    }),
    ("similarity", |_, a| {
        if a[0].downcast::<Held<Counts>>().map(std::ptr::from_ref)? == a[1].downcast::<Held<Counts>>().map(std::ptr::from_ref)? {
            return Ok(Value::Num(1.0));
        }
        let (x, y) = (held::<Counts>(&a[0])?, held::<Counts>(&a[1])?);
        if (x.k, x.canonical) != (y.k, y.canonical) {
            return err("two sets of k-mers compare only when both were counted the same way");
        }
        Ok(Value::Num(x.jaccard(&y)))
    }),
];
