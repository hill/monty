//! Alignment, trees, intervals, variants, populations and expression.

use super::super::align::{align, around_corners, rows, Gap, Matrix, Mode};
use super::super::expression::{benjamini_hochberg, differential, Counts};
use super::super::fasta::{self, Genome};
use super::super::intervals::{Intervals, Region};
use super::super::io::Source;
use super::super::mapper::Index;
use super::super::msa::{progressive, Model, Msa, GAP};
use super::super::pileup::{alternative, genotype, normalise, prior, Call, Limits, Pileup, Posterior};
use super::super::popgen::{self, Change};
use super::super::sam::cigar_text;
use super::super::seq::{self, two_bit, Nuc, Protein, DNA_LETTERS};
use super::super::tables::alleles;
use super::super::transcripts::{transcripts, Transcript};
use super::super::tree::{self, Tree};
use super::super::chemistry::is_transition;
use super::files::{feature_of, read_of, Placer};
use super::glue::*;
use monty_vm::native::Host;
use monty_vm::value::Shape;
use monty_vm::{Error, Result, Value};

const REGION: [&str; 4] = ["chrom", "start", "end", "name"];
const BASES: [u8; 4] = [seq::A, seq::C, seq::G, seq::T];

fn gap(open: &Value, extend: &Value) -> Result<Gap> {
    let (open, extend) = (open.as_num()?, extend.as_num()?);
    if !(open >= extend && extend >= 0.0) {
        return err(format!("a gap costs {open} to open and {extend} to extend, and opening has to cost at least as much"));
    }
    Ok(Gap { open: open as f32, extend: extend as f32 })
}

fn protein_matrix(name: &Value) -> Result<Matrix> {
    match name.as_str()? {
        "blosum62" => Ok(Matrix::blosum62()),
        "pam250" => Ok(Matrix::pam250()),
        other => err(format!("no matrix is called '{other}'")),
    }
}

fn aligned(a: &[u8], b: &[u8], mode: &Value, matrix: &Matrix, gap: Gap, band: &Value, letter: fn(u8) -> char) -> Result<Value> {
    let mode = match mode.as_str()? {
        "global" => Mode::Global,
        "local" => Mode::Local,
        "semiglobal" => Mode::SemiGlobal,
        "fit" => Mode::Fit,
        other => return err(format!("no alignment is called '{other}'")),
    };
    let band = match band.as_count("a band")? {
        0 => None,
        width => around_corners(a.len(), b.len(), width),
    };
    let p = align(a, b, matrix, gap, mode, band)?;
    let r = rows(&p, a, b, matrix, letter);
    let length = r.top.len().max(1) as f64;
    let names = [
        "score", "a_start", "a_end", "b_start", "b_end", "cigar", "identity", "similarity", "gaps", "top", "middle", "bottom",
    ];
    Ok(record(
        &names,
        vec![
            Value::Num(f64::from(p.score)),
            num(p.a.0),
            num(p.a.1),
            num(p.b.0),
            num(p.b.1),
            text(&cigar_text(&p.ops)),
            Value::Num(r.same as f64 / length),
            Value::Num(r.similar as f64 / length),
            num(r.gaps),
            text(&r.top),
            text(&r.middle),
            text(&r.bottom),
        ],
    ))
}

struct Multiple {
    msa: Msa,
    protein: bool,
}

impl Multiple {
    fn letters(&self, row: &[u8]) -> String {
        let letter = |b: &u8| match *b {
            GAP => '-',
            b if self.protein => b as char,
            b => DNA_LETTERS[b as usize] as char,
        };
        row.iter().map(letter).collect()
    }
}

fn multiple(entries: &Value, protein: bool, matrix: &Matrix, gap: Gap) -> Result<Value> {
    let (mut names, mut seqs) = (Vec::new(), Vec::new());
    for e in entries.to_values()? {
        let row = Row::new(&e)?;
        names.push(row.text("name")?);
        let seq = row.get("seq")?;
        seqs.push(if protein { seq.downcast::<Protein>()?.letters().to_vec() } else { dna(&seq)?.codes() });
    }
    Ok(hold("Msa", Multiple { msa: progressive(names, &seqs, matrix, gap)?, protein }))
}

fn tree_of(a: &[Value], build: fn(&[String], &[Vec<f64>]) -> Tree) -> Result<Value> {
    let (names, distances) = (strings(&a[0])?, read_grid(&a[1])?);
    tree::check(&names, &distances)?;
    Ok(hold("Tree", build(&names, &distances)))
}

fn region_value(r: &Region) -> Value {
    record(&REGION, vec![text(&r.chrom), num(r.start), num(r.end), text(&r.name)])
}

fn regions(found: &[Region]) -> Value {
    Value::list(found.iter().map(region_value).collect())
}

fn span(a: &[Value]) -> Result<(&str, usize, usize)> {
    let (start, end) = (a[1].as_count("a start")?, a[2].as_count("an end")?);
    if end < start {
        return err(format!("the range {start} to {end} runs backwards"));
    }
    Ok((a[0].as_str()?, start, end))
}

fn limits(mapq: &Value, quality: &Value) -> Result<Limits> {
    Ok(Limits { min_mapq: small(mapq, "min_mapq")?, min_quality: small(quality, "min_quality")? })
}

fn genotypes(host: &mut dyn Host, p: &Posterior) -> Value {
    weighted(host, &["ref", "het", "alt"].map(text), &p.chances, "genotype")
}

fn prior_of(heterozygosity: &Value, ploidy: &Value) -> Result<[f64; 3]> {
    let (h, ploidy) = (heterozygosity.as_num()?, ploidy.as_count("ploidy")?);
    if !(h > 0.0 && h < 0.5) {
        return err("heterozygosity has to be above 0 and below 0.5");
    }
    if ploidy != 1 && ploidy != 2 {
        return err(format!("ploidy is {ploidy}, and the model is for 1 or 2"));
    }
    Ok(prior(h, ploidy))
}

fn base(v: &Value) -> Result<u8> {
    match v.as_str()?.to_ascii_uppercase().as_str() {
        "A" => Ok(0),
        "C" => Ok(1),
        "G" => Ok(2),
        "T" => Ok(3),
        other => err(format!("'{other}' is not one of A, C, G and T")),
    }
}

struct Caller {
    pileup: Pileup,
    genome: Genome,
    /// The contig being walked, and its bases.
    contig: Option<(usize, Nuc)>,
    prior: [f64; 3],
    min_quality: f64,
    min_count: usize,
}

impl Caller {
    fn next(&mut self, host: &mut dyn Host, shape: &std::rc::Rc<Shape>) -> Result<Option<Value>> {
        loop {
            let Some(column) = self.pileup.next()? else { return Ok(None) };
            if self.contig.as_ref().is_none_or(|c| c.0 != column.contig) {
                let name = &self.pileup.reader.header.contigs[column.contig].0;
                let length = self.genome.contig(name)?.length;
                self.contig = Some((column.contig, self.genome.fetch(name, 0, length)?));
            }
            let Some((_, bases)) = &self.contig else { return Ok(None) };
            let name = &self.pileup.reader.header.contigs[column.contig].0;
            if column.start >= bases.len() {
                return err(format!("a read covers {name}:{}, past the end of that contig in {}", column.start, self.genome.path));
            }
            // An ambiguous reference base has no alternative to speak of.
            let found = two_bit(bases.get(column.start)).and_then(|r| Some((r, alternative(&column.calls, r)?)));
            let Some((reference, alt)) = found else {
                self.pileup.recycle(column);
                continue;
            };
            let count = column.counts()[alt as usize];
            let p = genotype(&column.calls, reference, alt, self.prior);
            if count < self.min_count || p.quality < self.min_quality {
                self.pileup.recycle(column);
                continue;
            }
            let letter = |b: u8| text(&char::from(b"ACGT"[b as usize]).to_string());
            let row = vec![
                text(name),
                num(column.start),
                num(column.start + 1),
                letter(reference),
                letter(alt),
                genotypes(host, &p),
                Value::nums(p.chances.to_vec()),
                Value::Num(p.quality),
                num(column.calls.len()),
                num(count),
                num(column.calls.iter().filter(|c| c.base == alt && c.reverse).count()),
            ];
            self.pileup.recycle(column);
            return Ok(Some(Value::record(shape, row)));
        }
    }
}

fn change_value(c: &Change) -> Value {
    let names = ["kind", "residue", "before", "after", "coding", "protein"];
    let row = vec![text(c.kind), num(c.residue), text(&c.before), text(&c.after), text(&c.coding), text(&c.protein)];
    record(&names, row)
}

fn transcript_value(t: Transcript) -> Value {
    let part = |p: &(usize, usize)| record(&["start", "end"], vec![num(p.0), num(p.1)]);
    let names = ["id", "gene", "chrom", "strand", "coding", "skip"];
    let row = vec![
        text(&t.id),
        opt_text(t.gene.as_deref()),
        text(&t.chrom),
        strand(t.reverse),
        Value::list(t.coding.iter().map(part).collect()),
        num(t.skip),
    ];
    record(&names, row)
}

fn transcript_of(v: &Value) -> Result<Transcript> {
    let row = Row::new(v)?;
    let mut coding = Vec::new();
    for part in row.get("coding")?.to_values()? {
        let part = Row::new(&part)?;
        coding.push((part.count("start")?, part.count("end")?));
    }
    Ok(Transcript {
        id: row.text("id")?,
        gene: row.opt_text("gene")?,
        chrom: row.text("chrom")?,
        reverse: row.text("strand")? == "-",
        coding,
        skip: row.count("skip")?,
    })
}

fn genotype_counts(v: &Value) -> Result<Vec<usize>> {
    let out: Vec<usize> =
        v.to_values()?.iter().map(|n| n.as_count("a count of alternative alleles")).collect::<Result<_>>()?;
    if out.iter().any(|n| *n > 2) {
        return err("a genotype counts 0, 1 or 2 copies of the alternative allele");
    }
    Ok(out)
}

/// What a VCF call says about its genotype, from GP, or from GL or PL with a
/// prior.
fn stated(variant: &Row, sample: usize, prior: [f64; 3]) -> Result<Posterior> {
    let (format, calls) = (variant.strings("format")?, variant.strings("calls")?);
    if variant.strings("alts")?.len() != 1 {
        return err("a genotype of ref, het or alt wants a variant with one alternative");
    }
    let Some(call) = calls.get(sample) else {
        return err(format!("there is no sample {sample} among {}", calls.len()));
    };
    let fields: Vec<&str> = call.split(':').collect();
    let read = |key: &str| -> Option<[f64; 3]> {
        let at = format.iter().position(|f| f == key)?;
        let v: Vec<f64> = fields.get(at)?.split(',').map(str::parse).collect::<std::result::Result<_, _>>().ok()?;
        v.try_into().ok()
    };
    let ten = std::f64::consts::LN_10;
    let likely = |l: [f64; 3]| normalise(std::array::from_fn(|i| l[i] + prior[i].ln()));
    if let Some(p) = read("GP") {
        if p.iter().any(|x| !(0.0..=1.0).contains(x)) {
            return err("GP holds a number that is not a probability");
        }
        return Ok(normalise(p.map(f64::ln)));
    }
    if let Some(l) = read("GL") {
        return Ok(likely(l.map(|x| x * ten)));
    }
    if let Some(l) = read("PL") {
        return Ok(likely(l.map(|x| -x / 10.0 * ten)));
    }
    Err(Error::new("this call has no GP, GL or PL of three numbers", 0).hint("alt_copies reads the GT that the caller settled on"))
}

fn counts_value(c: Counts) -> Value {
    hold("Counts", c)
}

/// Where each named sample is among a table's columns.
fn columns(counts: &Counts, names: &Value) -> Result<Vec<usize>> {
    let find = |n: &String| {
        counts.samples.iter().position(|s| s == n).ok_or_else(|| {
            Error::new(format!("no sample is called '{n}'"), 0).hint(format!("the samples are {}", counts.samples.join(", ")))
        })
    };
    strings(names)?.iter().map(find).collect()
}

pub const NATIVES: &Natives = &[
    ("align", |_, a| {
        let matrix = Matrix::bases(a[3].as_num()? as f32, a[4].as_num()? as f32);
        let letter = |b: u8| DNA_LETTERS[b as usize] as char;
        aligned(&dna(&a[0])?.codes(), &dna(&a[1])?.codes(), &a[2], &matrix, gap(&a[5], &a[6])?, &a[7], letter)
    }),
    ("align_proteins", |_, a| {
        let (x, y) = (a[0].downcast::<Protein>()?, a[1].downcast::<Protein>()?);
        aligned(x.letters(), y.letters(), &a[2], &protein_matrix(&a[3])?, gap(&a[4], &a[5])?, &a[6], |b| b as char)
    }),
    ("msa", |_, a| {
        let matrix = Matrix::bases(a[1].as_num()? as f32, a[2].as_num()? as f32);
        multiple(&a[0], false, &matrix, gap(&a[3], &a[4])?)
    }),
    ("protein_msa", |_, a| multiple(&a[0], true, &protein_matrix(&a[1])?, gap(&a[2], &a[3])?)),
    ("rows", |_, a| {
        let m = held::<Multiple>(&a[0])?;
        let row = |(name, row): (&String, &Vec<u8>)| record(&["name", "row"], vec![text(name), text(&m.letters(row))]);
        Ok(Value::list(m.msa.names.iter().zip(&m.msa.rows).map(row).collect()))
    }),
    ("consensus", |_, a| {
        let m = held::<Multiple>(&a[0])?;
        let row: Vec<u8> = m.msa.consensus().into_iter().map(|c| c.unwrap_or(GAP)).collect();
        Ok(text(&m.letters(&row)))
    }),
    ("distances", |_, a| {
        let m = held::<Multiple>(&a[0])?;
        let model = match a[1].as_str()? {
            "raw" => Model::Raw,
            "jukes_cantor" => Model::JukesCantor,
            "kimura" => Model::Kimura,
            other => return err(format!("no distance is called '{other}'")),
        };
        Ok(grid(&m.msa.distances(model, m.protein)?))
    }),
    ("guide_tree", |_, a| {
        let m = held::<Multiple>(&a[0])?;
        Ok(Value::opt(m.msa.guide.clone().map(|t| hold("Tree", t))))
    }),
    ("msa_tree", |_, a| {
        let m = held::<Multiple>(&a[0])?;
        let model = if m.protein { Model::Kimura } else { Model::JukesCantor };
        let distances = m.msa.distances(model, m.protein)?;
        tree::check(&m.msa.names, &distances)?;
        Ok(hold("Tree", tree::neighbour_joining(&m.msa.names, &distances)))
    }),
    ("upgma", |_, a| tree_of(a, tree::upgma)),
    ("neighbour_joining", |_, a| tree_of(a, tree::neighbour_joining)),
    ("newick", |_, a| Ok(text(&held::<Tree>(&a[0])?.newick()))),
    ("leaves", |_, a| {
        let t = held::<Tree>(&a[0])?;
        Ok(Value::list(t.order().into_iter().map(|i| text(&t.names[i])).collect()))
    }),
    ("branch_distance", |_, a| held::<Tree>(&a[0])?.distance(a[1].as_str()?, a[2].as_str()?).map(Value::Num)),
    ("intervals", |_, a| {
        let mut out = Vec::new();
        for v in a[0].to_values()? {
            let row = Row::new(&v)?;
            let (start, end) = (row.count("start")?, row.count("end")?);
            if end < start {
                return err(format!("the range {start} to {end} runs backwards"));
            }
            let name = match row.opt("name") {
                Some(Value::Str(s)) => s.as_str().to_string(),
                _ => String::new(),
            };
            out.push(Region { chrom: row.text("chrom")?, start, end, name });
        }
        Ok(Value::object(Set(Intervals::new(out))))
    }),
    ("regions", |_, a| Ok(regions(&set(&a[0])?.regions))),
    ("overlaps", |_, a| {
        let (chrom, start, end) = span(&a[1..])?;
        Ok(Value::nums(set(&a[0])?.overlaps(chrom, start, end).into_iter().map(|i| i as f64).collect()))
    }),
    ("nearest", |_, a| {
        let (chrom, start, end) = span(&a[1..])?;
        let set = set(&a[0])?;
        Ok(Value::opt(set.nearest(chrom, start, end).map(|(i, far)| {
            record(&["index", "region", "distance"], vec![num(i), region_value(&set.regions[i]), num(far)])
        })))
    }),
    ("merge", |_, a| Ok(regions(&set(&a[0])?.merge(a[1].as_count("a gap")?)))),
    ("subtract", |_, a| Ok(regions(&set(&a[0])?.subtract(set(&a[1])?)))),
    ("intersect", |_, a| Ok(regions(&set(&a[0])?.intersect(set(&a[1])?)))),
    ("coverage", |_, a| {
        let mine = set(&a[0])?;
        let row = |(r, (n, bases)): (&Region, (usize, usize))| {
            let share = if r.end > r.start { bases as f64 / (r.end - r.start) as f64 } else { 0.0 };
            record(&["region", "count", "bases", "share"], vec![region_value(r), num(n), num(bases), Value::Num(share)])
        };
        Ok(Value::list(mine.regions.iter().zip(mine.coverage(set(&a[1])?)).map(row).collect()))
    }),
    ("depth", |_, a| {
        let row = |(r, n): (Region, usize)| {
            record(&["chrom", "start", "end", "depth"], vec![text(&r.chrom), num(r.start), num(r.end), num(n)])
        };
        Ok(Value::list(set(&a[0])?.depth().into_iter().map(row).collect()))
    }),
    ("covered", |_, a| Ok(num(set(&a[0])?.bases()))),
    ("_open_pileup", |_, a| Ok(hold("_Pileup", Pileup::open(a[0].as_str()?, limits(&a[1], &a[2])?)?))),
    ("_next_pileup", |_, a| {
        let mut p = held::<Pileup>(&a[0])?;
        let shape = Shape::new(&["chrom", "start", "a", "c", "g", "t", "insertions", "deletions"]);
        batch(|| {
            let Some(c) = p.next()? else { return Ok(None) };
            let mut row = vec![text(&p.reader.header.contigs[c.contig].0), num(c.start)];
            row.extend(c.counts().map(num));
            row.extend([num(c.insertions as usize), num(c.deletions as usize)]);
            p.recycle(c);
            Ok(Some(Value::record(&shape, row)))
        })
    }),
    ("_open_calls", |_, a| {
        Ok(hold(
            "_Caller",
            Caller {
                pileup: Pileup::open(a[0].as_str()?, limits(&a[2], &a[3])?)?,
                genome: Genome::open(a[1].as_str()?)?,
                contig: None,
                min_quality: a[4].as_num()?,
                min_count: a[5].as_count("min_count")?,
                prior: prior_of(&a[6], &a[7])?,
            },
        ))
    }),
    ("_next_calls", |host, a| {
        let mut caller = held::<Caller>(&a[0])?;
        let names =
            ["chrom", "start", "end", "ref", "alt", "genotype", "chances", "quality", "depth", "alt_count", "alt_reverse"];
        let shape = Shape::new(&names);
        batch(|| caller.next(host, &shape))
    }),
    ("genotype", |host, a| {
        let (r, alt) = (base(&a[2])?, base(&a[3])?);
        if r == alt {
            return err("the reference and the alternative are the same");
        }
        let scores = a[1].to_nums()?;
        let bases = dna(&a[0])?.codes();
        if scores.len() != bases.len() {
            return err(format!("{} bases do not go with {} scores", bases.len(), scores.len()));
        }
        let calls: Vec<Call> = bases
            .iter()
            .zip(&scores)
            .filter_map(|(b, q)| Some(Call::new(two_bit(*b)?, q.clamp(0.0, 255.0) as u8)))
            .collect();
        let p = genotype(&calls, r, alt, prior_of(&a[4], &a[5])?);
        Ok(genotypes(host, &p))
    }),
    ("vcf_genotype", |host, a| {
        let p = stated(&Row::new(&a[0])?, a[1].as_count("a sample")?, prior_of(&a[2], &Value::Num(2.0))?)?;
        Ok(genotypes(host, &p))
    }),
    ("alt_copies", |_, a| {
        let row = Row::new(&a[0])?;
        let at = row.strings("format")?.iter().position(|f| f == "GT");
        let Some(at) = at else { return err("this variant has no GT") };
        let copies = |call: String| {
            let found = alleles(call.split(':').nth(at).unwrap_or("."));
            let whole = found.iter().all(Option::is_some);
            Value::opt(whole.then(|| num(found.iter().filter(|x| **x != Some(0)).count())))
        };
        Ok(Value::list(row.strings("calls")?.into_iter().map(copies).collect()))
    }),
    ("coding_change", |_, a| {
        let code = genetic_code(&a[4])?;
        let at = a[1].as_count("a position")?;
        popgen::coding_change(dna(&a[0])?, at, dna(&a[2])?, dna(&a[3])?, code).map(|c| change_value(&c))
    }),
    ("transcripts", |_, a| {
        let features = a[0].to_values()?.iter().map(feature_of).collect::<Result<Vec<_>>>()?;
        Ok(Value::list(transcripts(&features)?.into_iter().map(transcript_value).collect()))
    }),
    ("coding_sequence", |_, a| {
        let mut genome = held::<Genome>(&a[1])?;
        transcript_of(&a[0])?.sequence(|chrom, x, y| genome.fetch(chrom, x, y)).map(put_dna)
    }),
    ("coding_position", |_, a| Ok(Value::opt(transcript_of(&a[0])?.position(a[1].as_count("a position")?).map(num)))),
    ("annotate", |_, a| {
        let t = transcript_of(&a[0])?;
        let (cds, start) = (dna(&a[1])?, a[2].as_count("a position")?);
        let found = t.annotate(cds, start, &seq::dna(a[3].as_str()?)?, &seq::dna(a[4].as_str()?)?, genetic_code(&a[5])?)?;
        Ok(Value::opt(found.map(|c| change_value(&c))))
    }),
    ("is_transition", |_, a| {
        let (x, y) = (base(&a[0])?, base(&a[1])?);
        Ok(Value::Bool(is_transition(BASES[x as usize], BASES[y as usize])))
    }),
    ("hardy_weinberg", |_, a| {
        let n = [a[0].as_count("a count")?, a[1].as_count("a count")?, a[2].as_count("a count")?];
        let Some(b) = popgen::hardy_weinberg(n[0], n[1], n[2]) else { return err("there are no genotypes to test") };
        let names = ["expected", "chi2", "chi2_p", "p", "inbreeding"];
        let rest = [b.chi2, b.chi2_p, b.exact_p, b.inbreeding].map(Value::Num);
        Ok(record(&names, std::iter::once(Value::nums(b.expected.to_vec())).chain(rest).collect()))
    }),
    ("linkage", |_, a| {
        let (x, y) = (genotype_counts(&a[0])?, genotype_counts(&a[1])?);
        if x.len() != y.len() || x.is_empty() {
            return err(format!("linkage wants the same people at both sites, and has {} and {}", x.len(), y.len()));
        }
        let found = popgen::linkage(popgen::haplotypes(&x, &y));
        let row = |l: popgen::Linkage| record(&["d", "d_prime", "r2"], [l.d, l.d_prime, l.r2].map(Value::Num).to_vec());
        Ok(Value::opt(found.map(row)))
    }),
    ("index_reads", |_, a| {
        let mut g = held::<Genome>(&a[0])?;
        let (k, w) = (word_size(&a[1])?, a[2].as_count("w")?);
        if w == 0 {
            return err("a window wants at least one k-mer");
        }
        let names: Vec<(String, usize)> = g.contigs.iter().map(|c| (c.name.clone(), c.length)).collect();
        let contigs = names.into_iter().map(|(n, len)| Ok((n.clone(), g.fetch(&n, 0, len)?))).collect::<Result<_>>()?;
        Ok(hold("ReadIndex", Index::build(contigs, k, w)))
    }),
    ("map_read", |_, a| {
        let index = held::<Index>(&a[0])?;
        Ok(Placer::new(&index.header).value(index.map(&read_of(&a[1])?)?))
    }),
    ("_next_mapped", |_, a| {
        let index = held::<Index>(&a[0])?;
        let mut src = held::<Source>(&a[1])?;
        let mut reads = Vec::new();
        // Large enough that handing work to the threads costs little.
        while reads.len() < 8 * BATCH {
            match fasta::next_fastq(&mut src)? {
                Some(r) => reads.push(r),
                None => break,
            }
        }
        let placer = Placer::new(&index.header);
        Ok(Value::list(index.map_all(&reads)?.into_iter().map(|r| placer.value(r)).collect()))
    }),
    ("read_counts", |_, a| Counts::read(a[0].as_str()?).map(counts_value)),
    ("counts", |_, a| Counts::new(strings(&a[0])?, strings(&a[1])?, read_grid(&a[2])?).map(counts_value)),
    ("genes", |_, a| Ok(texts(&held::<Counts>(&a[0])?.genes))),
    ("samples", |_, a| Ok(texts(&held::<Counts>(&a[0])?.samples))),
    ("values", |_, a| Ok(grid(&held::<Counts>(&a[0])?.values))),
    ("gene_lengths", |_, a| Ok(Value::opt(held::<Counts>(&a[0])?.lengths.clone().map(Value::nums)))),
    ("cpm", |_, a| Ok(counts_value(held::<Counts>(&a[0])?.cpm()))),
    ("tpm", |_, a| held::<Counts>(&a[0])?.tpm(&a[1].to_nums()?).map(counts_value)),
    ("size_factors", |_, a| held::<Counts>(&a[0])?.size_factors().map(Value::nums)),
    ("normalised", |_, a| held::<Counts>(&a[0])?.normalised().map(counts_value)),
    ("differential", |_, a| {
        let all = held::<Counts>(&a[0])?;
        let (control, treated) = (columns(&all, &a[1])?, columns(&all, &a[2])?);
        let used = [control.clone(), treated.clone()].concat();
        let values = all.values.iter().map(|r| used.iter().map(|i| r[*i]).collect()).collect();
        // A sample named in both groups is refused here as a repeated name.
        let part = Counts::new(all.genes.clone(), used.iter().map(|i| all.samples[*i].clone()).collect(), values)?;
        let group: Vec<bool> = (0..used.len()).map(|i| i >= control.len()).collect();
        let names = ["gene", "base_mean", "log2_fold", "error", "shrunk", "dispersion", "p", "adjusted"];
        let shape = Shape::new(&names);
        let row = |(gene, o): (&String, super::super::expression::Outcome)| {
            let mut row = vec![text(gene)];
            row.extend([o.base_mean, o.fold, o.error, o.shrunk, o.dispersion].map(Value::Num));
            row.extend([o.p, o.adjusted].map(|p| Value::opt(p.map(Value::Num))));
            Value::record(&shape, row)
        };
        Ok(Value::list(part.genes.iter().zip(differential(&part, &group)?).map(row).collect()))
    }),
    ("benjamini_hochberg", |_, a| {
        let p: Vec<Option<f64>> = a[0].to_nums()?.into_iter().map(Some).collect();
        if p.iter().flatten().any(|p| !(0.0..=1.0).contains(p)) {
            return err("a p-value lies between 0 and 1");
        }
        Ok(Value::nums(benjamini_hochberg(&p).into_iter().flatten().collect()))
    }),
];

/// A set of intervals never changes, so several can be read at once.
struct Set(Intervals);

impl monty_vm::value::Object for Set {
    fn type_name(&self) -> &str {
        "Intervals"
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn set(v: &Value) -> Result<&Intervals> {
    v.downcast::<Set>().map(|s| &s.0)
}
