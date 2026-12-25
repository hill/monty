//! The functions called as the machine calls them, on the synthetic files in
//! `examples/data/bio`, whose generator is the reference.

use super::super::io::tests::Temp;
use super::super::kmers::scramble;
use super::NATIVES;
use monty_vm::native::Host;
use monty_vm::value::DistSamples;
use monty_vm::{Error, Result, Value};
use std::path::PathBuf;

struct Machine(u64);

impl Host for Machine {
    fn call(&mut self, _: &Value, _: &[Value]) -> Result<Value> {
        Err(Error::new("nothing here calls back", 0))
    }
    fn random(&mut self) -> f64 {
        self.0 = scramble(self.0.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn samples(&self) -> usize {
        2000
    }
    fn print(&mut self, _: &str) {}
}

fn attempt(name: &str, args: &[Value]) -> Result<Value> {
    let f = NATIVES.iter().find(|n| n.0 == name).unwrap_or_else(|| panic!("no {name}")).1;
    f(&mut Machine(7), args)
}

fn run(name: &str, args: &[Value]) -> Value {
    attempt(name, args).unwrap_or_else(|e| panic!("{name}: {}", e.message))
}

fn n(x: f64) -> Value {
    Value::Num(x)
}

fn s(x: &str) -> Value {
    Value::str(x)
}

fn get(v: &Value, name: &str) -> Value {
    let Value::Record(r) = v else { panic!("not a record") };
    r.get(name).unwrap_or_else(|| panic!("no field {name}"))
}

fn word(v: &Value) -> String {
    v.as_str().unwrap().to_string()
}

fn sample(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/data/bio").join(name);
    s(path.to_str().unwrap())
}

fn drain(next: &str, args: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    loop {
        let batch = run(next, args).to_values().unwrap();
        if batch.is_empty() {
            return out;
        }
        out.extend(batch);
    }
}

fn share(d: &Value, want: &str) -> f64 {
    let Value::Dist(d) = d else { panic!("not a distribution") };
    let DistSamples::Any(v) = &d.samples else { panic!("not text") };
    v.iter().filter(|x| x.as_str().unwrap() == want).count() as f64 / v.len() as f64
}

fn called(bam: &Value) -> Vec<Value> {
    let caller = run("_open_calls", &[bam.clone(), sample("genome.fa"), n(20.), n(13.), n(20.), n(2.), n(0.001), n(2.)]);
    drain("_next_calls", &[caller])
}

fn truth() -> Vec<Value> {
    drain("_next_vcf", &[run("_open_vcf", &[sample("truth.vcf")])])
}

fn check_calls(calls: &[Value]) {
    let site = |v: &Value| (word(&get(v, "chrom")), get(v, "start").as_num().unwrap());
    let truth = truth();
    assert_eq!(calls.iter().map(site).collect::<Vec<_>>(), truth.iter().map(site).collect::<Vec<_>>());
    for (c, t) in calls.iter().zip(&truth) {
        assert_eq!(word(&get(c, "alt")), word(&get(t, "alts").to_values().unwrap()[0]));
        let copies = run("alt_copies", std::slice::from_ref(t)).to_nums().unwrap()[0];
        let want = if copies == 2.0 { "alt" } else { "het" };
        assert!(share(&get(c, "genotype"), want) > 0.95, "{:?}", site(c));
    }
}

#[test]
fn the_caller_finds_every_invented_variant_and_no_other() {
    check_calls(&called(&sample("aligned.sam")));
}

#[test]
fn reads_map_sort_and_call() {
    let genome = run("genome", &[sample("genome.fa")]);
    let index = run("index_reads", &[genome.clone(), n(15.), n(10.)]);
    let mut reads = drain("_next_mapped", &[index, run("_open", &[sample("reads.fastq.gz")])]);
    assert_eq!(reads.len(), 2700);
    let place = |v: &Value| {
        let p = get(v, "place");
        (word(&get(&p, "chrom")), get(&p, "start").as_num().unwrap() as usize)
    };
    reads.sort_by_key(place);
    let out = Temp::with("mapped.bam", "");
    let header = run("sam_header", &[genome]);
    assert_eq!(run("_put_bam", &[Value::list(reads), s(&out.0), header]).as_num().unwrap(), 2700.);
    check_calls(&called(&s(&out.0)));
}

#[test]
fn genes_translate_and_their_changes_are_named() {
    let genome = run("genome", &[sample("genome.fa")]);
    let features = drain("_next_gff", &[run("_open", &[sample("genes.gff3")])]);
    let genes = run("transcripts", &[Value::list(features)]).to_values().unwrap();
    assert_eq!(genes.iter().map(|g| word(&get(g, "gene"))).collect::<Vec<_>>(), ["synA", "synB", "synC"]);
    let mut found = Vec::new();
    for g in &genes {
        let cds = run("coding_sequence", &[g.clone(), genome.clone()]);
        let protein = word(&run("protein_text", &[run("translate", &[cds.clone(), n(1.), Value::Bool(false)])]));
        // The generator starts each gene with ATG and puts one stop, at the end.
        assert!(protein.starts_with('M') && protein.find('*') == Some(protein.len() - 1), "{protein}");
        for v in truth().iter().filter(|v| word(&get(v, "chrom")) == word(&get(g, "chrom"))) {
            let alt = get(v, "alts").to_values().unwrap()[0].clone();
            let change = run("annotate", &[g.clone(), cds.clone(), get(v, "start"), get(v, "ref"), alt, n(1.)]);
            if !matches!(change, Value::Missing) {
                found.push(get(v, "start").as_num().unwrap());
            }
        }
    }
    assert_eq!(found, [610., 950., 3100., 3555., 700., 1005.]);
}

#[test]
fn files_come_back_as_they_were_written() {
    let round = |open: &str, next: &str, put: &str, from: &str, to: &str, more: &[Value]| {
        let first = drain(next, &[run(open, &[sample(from)])]);
        let out = Temp::with(to, "");
        run(put, &[&[Value::list(first.clone()), s(&out.0)], more].concat());
        let second = drain(next, &[run(open, &[s(&out.0)])]);
        let again = Temp::with(&format!("again-{to}"), "");
        run(put, &[&[Value::list(second.clone()), s(&again.0)], more].concat());
        assert_eq!(first.len(), second.len());
        assert!(std::fs::read(&out.0).unwrap() == std::fs::read(&again.0).unwrap(), "{to}");
        std::fs::read_to_string(&out.0).unwrap_or_default()
    };
    let source = |name: &str| std::fs::read_to_string(sample(name).as_str().unwrap()).unwrap();
    assert_eq!(round("_open", "_next_fasta", "_put_fasta", "genome.fa", "g.fa", &[n(60.)]), source("genome.fa"));
    let header = run("bam_header", &[sample("aligned.sam")]);
    let sam = round("_open_bam", "_next_bam", "_put_bam", "aligned.sam", "a.sam", std::slice::from_ref(&header));
    assert_eq!(sam, source("aligned.sam"));
    round("_open_bam", "_next_bam", "_put_bam", "aligned.sam", "a.bam", &[header]);
    let samples = run("vcf_samples", &[sample("truth.vcf")]);
    let header = run("vcf_header", &[sample("truth.vcf")]);
    let vcf = round("_open_vcf", "_next_vcf", "_put_vcf", "truth.vcf", "t.vcf", &[samples, header]);
    assert_eq!(vcf, source("truth.vcf"));
    let bed = round("_open", "_next_bed", "_put_bed", "targets.bed", "t.bed", &[]);
    assert_eq!(bed, source("targets.bed").split_once('\n').unwrap().1);
    round("_open", "_next_gff", "_put_gff", "genes.gff3", "g.gff3", &[]);
    round("_open", "_next_gff", "_put_gff", "genes.gff3", "g.gtf", &[]);
    round("_open", "_next_fastq", "_put_fastq", "reads.fastq.gz", "r.fastq.gz", &[]);
}

#[test]
fn expression_ranks_the_genes_that_changed() {
    let counts = run("read_counts", &[sample("counts.tsv")]);
    let group = |g: &str| Value::list((1..5).map(|i| s(&format!("{g}{i}"))).collect());
    let rows = run("differential", &[counts, group("control"), group("treated")]).to_values().unwrap();
    for (i, r) in rows.iter().take(8).enumerate() {
        let fold = get(r, "shrunk").as_num().unwrap();
        assert!(get(r, "adjusted").as_num().unwrap() < 0.01);
        assert!((fold - if i % 2 == 1 { 2. } else { -2. }).abs() < 0.7, "{fold}");
    }
    let false_hits = rows.iter().skip(8).filter(|r| get(r, "adjusted").as_num().unwrap() < 0.05).count();
    assert!(false_hits <= 1, "{false_hits}");
}

#[test]
fn a_distribution_keeps_the_exact_chances_and_no_order() {
    let bases = run("dna", &[s("AAG")]);
    let d = run("genotype", &[bases, Value::nums(vec![20.; 3]), s("A"), s("G"), n(0.001), n(2.)]);
    // By hand with e = 0.01: ref 0.9985 * 0.99^2 * e/3, het 0.001 * 0.49667^3,
    // alt 0.0005 * (e/3)^2 * 0.99.
    let (r, h, a): (f64, f64, f64) =
        (0.9985 * 0.9801 * 0.01 / 3., 0.001 * (0.99f64 / 2. + 0.01 / 6.).powi(3), 0.0005 * (0.01f64 / 3.).powi(2) * 0.99);
    assert!((share(&d, "het") - h / (r + h + a)).abs() <= 1. / 2000. + 1e-12);
    let Value::Dist(d) = d else { panic!() };
    let DistSamples::Any(v) = &d.samples else { panic!() };
    let early = v[..1000].iter().filter(|x| x.as_str().unwrap() == "het").count();
    assert!(early > 5 && early < 60, "{early}");
}

#[test]
fn wrong_arguments_are_errors() {
    let seq = run("dna", &[s("ACGT")]);
    let fails = |name: &str, args: &[Value], want: &str| {
        let e = attempt(name, args).err().unwrap_or_else(|| panic!("{name} passed"));
        assert!(e.message.contains(want), "{}", e.message);
    };
    fails("slice", &[seq.clone(), n(2.), n(9.)], "2 to 9 is not inside a sequence of 4");
    fails("translate", &[seq.clone(), n(7.), Value::Bool(false)], "no genetic code 7");
    fails("kmers", &[seq.clone(), n(33.)], "from 1 to 32");
    fails("rna_text", std::slice::from_ref(&seq), "a Dna does not fit here");
    fails("dna", &[s("ACGU")], "'U' at position 3 is not a DNA base");
    fails("intervals", &[Value::list(vec![n(1.)])], "expected a record");
    fails("_open", &[s("/nowhere.fa")], "/nowhere.fa");
    let align = |open: f64| [seq.clone(), seq.clone(), s("global"), n(5.), n(-4.), n(open), n(0.5), n(0.)];
    fails("align", &align(0.1), "opening has to cost at least as much");
    let far = run("intervals", &[Value::list(vec![])]);
    assert!(matches!(run("nearest", &[far, s("1"), n(0.), n(1.)]), Value::Missing));
}

/// Reads a file to its end or its first error.
fn swallow(open: &str, next: &str, path: &Value) -> Result<()> {
    let file = attempt(open, std::slice::from_ref(path))?;
    while !attempt(next, std::slice::from_ref(&file))?.to_values()?.is_empty() {}
    Ok(())
}

// Any panic here fails the test, and an error has to say which file it is in.
#[test]
fn a_damaged_file_is_an_error_and_never_a_panic() {
    let packed: &[u8] = include_bytes!("../testdata/reads.bam");
    let mut bam = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::MultiGzDecoder::new(packed), &mut bam).unwrap();
    let whole = |name: &str| std::fs::read(sample(name).as_str().unwrap()).unwrap();
    let files: [(&str, &str, &str, Vec<u8>); 9] = [
        ("_open", "_next_fasta", "d.fa", whole("genome.fa")),
        ("_open", "_next_protein_fasta", "d.faa", whole("genome.fa")),
        ("_open", "_next_fastq", "d.fq", b"@a\nACGT\n+\nIIII\n@b\nAC\n+\nII\n".repeat(8)),
        ("_open", "_next_bed", "d.bed", whole("targets.bed")),
        ("_open", "_next_gff", "d.gff", whole("genes.gff3")),
        ("_open_vcf", "_next_vcf", "d.vcf", include_bytes!("../testdata/spec.vcf").to_vec()),
        ("_open_bam", "_next_bam", "d.sam", include_bytes!("../testdata/spec.sam").to_vec()),
        ("_open_bam", "_next_bam", "raw.bam", bam),
        ("_open_bam", "_next_bam", "d.bam", packed.to_vec()),
    ];
    let mut seed = 11u64;
    let mut next = |n: usize| {
        seed = scramble(seed.wrapping_add(1));
        (seed % n.max(1) as u64) as usize
    };
    for (open, step, name, good) in &files {
        let mut refused = 0;
        for _ in 0..400 {
            let mut bytes = good[..good.len().min(6000)].to_vec();
            for _ in 0..=next(3) {
                let at = next(bytes.len());
                match next(4) {
                    0 => bytes.truncate(at),
                    1 => drop(bytes.splice(at..at, *b"\t\n")),
                    2 if at < bytes.len() => bytes[at] = [0, 0xff, b'-', b'9', b'\t'][next(5)],
                    _ if at < bytes.len() => bytes[at] = next(256) as u8,
                    _ => {}
                }
            }
            let t = Temp::with(name, "");
            std::fs::write(&t.0, &bytes).unwrap();
            if let Err(e) = swallow(open, step, &s(&t.0)) {
                assert!(e.message.contains(name), "{name}: {}", e.message);
                refused += 1;
            }
        }
        assert!(refused > 0, "{name} was never refused");
    }
}
