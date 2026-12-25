//! How fast it goes on synthetic data.
//!
//!     cargo test --release -p monty-std throughput -- --ignored --nocapture

use super::align::{align, around_corners, Gap, Matrix, Mode};
use super::codes::code;
use super::expression::{differential, Counts};
use super::fasta::{next_fasta, next_fastq, write_fasta, write_fastq, Read};
use super::intervals::{Intervals, Region};
use super::io::tests::Temp;
use super::io::{Sink, Source};
use super::kmers::{self, scramble};
use super::mapper::Index;
use super::pileup::{alternative, genotype, prior, Limits, Pileup};
use super::sam::{Reader, Writer};
use super::search;
use super::seq::{Nuc, Quality, DNA_LETTERS};
use super::tables::VcfReader;
use std::fmt::Write;
use std::hint::black_box;
use std::time::Instant;

fn rate(what: &str, amount: f64, unit: &str, f: impl FnOnce()) {
    let start = Instant::now();
    f();
    let seconds = start.elapsed().as_secs_f64();
    println!("{what:<44} {:>10.1} {unit}/s  ({seconds:.2} s)", amount / seconds);
}

#[test]
#[ignore = "a measurement, only of use in release mode"]
fn throughput() {
    let mut seed = 1u64;
    let mut next = |n: usize| {
        seed = scramble(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (seed % n as u64) as usize
    };
    const GENOME: usize = 20_000_000;
    let codes: Vec<u8> = (0..GENOME).map(|_| 1 << next(4)).collect();
    let genome = Nuc::from_codes(&codes);
    let million = GENOME as f64 / 1e6;
    rate("reverse complement", million, "Mb", || drop(black_box(genome.reverse_complement())));
    rate("GC content", million, "Mb", || assert!(black_box(genome.gc()) > 0.4));
    rate("translate", million, "Mb", || drop(black_box(genome.translate(code(1).unwrap(), false))));
    rate("find a 20-mer, 2 mismatches", million, "Mb", || {
        drop(black_box(search::find(&codes, &codes[500..520], 2, search::accepts_base)));
    });
    rate("count canonical 21-mers", million, "Mb", || {
        let mut c = kmers::Counts::new(21, true);
        c.add(std::slice::from_ref(&genome));
        assert!(c.distinct() > GENOME * 9 / 10);
    });

    let fa = Temp::with("speed.fa", "");
    let mut sink = Sink::create(&fa.0).unwrap();
    write_fasta(&mut sink, "c", "", &genome.letters(DNA_LETTERS), 60).unwrap();
    sink.finish().unwrap();
    let megabytes = |t: &Temp| std::fs::metadata(&t.0).unwrap().len() as f64 / 1e6;
    rate("read FASTA", megabytes(&fa), "MB", || {
        assert_eq!(next_fasta(&mut Source::open(&fa.0).unwrap(), false).unwrap().unwrap().symbols.len(), GENOME);
    });

    const READS: usize = 400_000;
    const LENGTH: usize = 150;
    let reads: Vec<Read> = (0..READS)
        .map(|i| {
            let at = next(GENOME - LENGTH);
            let mut own = codes[at..at + LENGTH].to_vec();
            own[next(LENGTH)] = 1 << next(4);
            let quality = Quality((0..LENGTH).map(|_| 30 + next(10) as u8).collect());
            Read { name: format!("r{i}"), description: String::new(), seq: Nuc::from_codes(&own), quality }
        })
        .collect();
    let bases = (READS * LENGTH) as f64 / 1e6;
    let plain = Temp::with("speed.fastq", "");
    let packed = Temp::with("speed.fastq.gz", "");
    for (what, file) in [("write FASTQ", &plain), ("write FASTQ, bgzip", &packed)] {
        rate(what, bases, "Mb", || {
            let mut sink = Sink::create(&file.0).unwrap();
            reads.iter().for_each(|r| write_fastq(&mut sink, r).unwrap());
            sink.finish().unwrap();
        });
    }
    for (what, file) in [("read FASTQ", &plain), ("read FASTQ, bgzip", &packed)] {
        rate(what, bases, "Mb", || {
            let mut src = Source::open(&file.0).unwrap();
            let mut n = 0;
            while next_fastq(&mut src).unwrap().is_some() {
                n += 1;
            }
            assert_eq!(n, READS);
        });
    }

    let mut index = None;
    rate("index a genome", million, "Mb", || index = Some(Index::build(vec![("c".into(), genome.clone())], 15, 10)));
    let index = index.unwrap();
    let mut mapped = Vec::new();
    rate("map 150-base reads", READS as f64 / 1e3, "k reads", || mapped = index.map_all(&reads).unwrap());
    let placed = mapped.iter().filter(|m| m.contig.is_some()).count();
    assert!(placed > READS * 99 / 100, "{placed}");
    mapped.sort_by_key(|m| (m.contig.is_none(), m.start));
    let bam = Temp::with("speed.bam", "");
    rate("write BAM", READS as f64 / 1e3, "k reads", || {
        let mut out = Writer::create(&bam.0, index.header.clone()).unwrap();
        mapped.iter().for_each(|r| out.write(r).unwrap());
        out.finish().unwrap();
    });
    rate("read BAM", READS as f64 / 1e3, "k reads", || {
        let mut src = Reader::open(&bam.0).unwrap();
        while src.next().unwrap().is_some() {}
    });
    rate("pileup and genotype", bases, "Mb", || {
        let mut p = Pileup::open(&bam.0, Limits { min_mapq: 20, min_quality: 13 }).unwrap();
        let prior = prior(0.001, 2);
        while let Some(c) = p.next().unwrap() {
            let reference = codes[c.start].trailing_zeros() as u8;
            if let Some(alt) = alternative(&c.calls, reference) {
                black_box(genotype(&c.calls, reference, alt, prior));
            }
            p.recycle(c);
        }
    });

    let mut vcf = String::from("##fileformat=VCFv4.3\n#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO\tFORMAT\ta\tb\n");
    for i in 0..500_000 {
        writeln!(vcf, "1\t{}\t.\tA\tG\t50\tPASS\tDP=30;AF=0.5\tGT:DP\t0/1:12\t1/1:18", i + 1).unwrap();
    }
    let vcf = Temp::with("speed.vcf", &vcf);
    rate("read VCF, 2 samples", 500.0, "k lines", || {
        let mut src = VcfReader::open(&vcf.0).unwrap();
        while src.next().unwrap().is_some() {}
    });

    let (a, mut b) = (codes[..10_000].to_vec(), codes[..10_000].to_vec());
    (0..300).for_each(|_| b[next(10_000)] = 1 << next(4));
    b.drain(4000..4020);
    let (m, gap) = (Matrix::bases(5.0, -4.0), Gap { open: 10.0, extend: 0.5 });
    let mut full = 0.0;
    rate("align 10 kb to 10 kb, every cell", 100.0, "M cells", || full = align(&a, &b, &m, gap, Mode::Global, None).unwrap().score);
    rate("align 10 kb to 10 kb, band of 100", 100.0, "M cells", || {
        let band = around_corners(a.len(), b.len(), 100);
        assert_eq!(align(&a, &b, &m, gap, Mode::Global, band).unwrap().score, full);
    });
    rate("edit distance, 10 kb to 10 kb", 100.0, "M cells", || assert!(search::edit_distance(&a, &b) > 100));

    let ranges: Vec<Region> = (0..1_000_000)
        .map(|_| {
            let start = next(200_000_000);
            Region { chrom: "1".into(), start, end: start + 100 + next(2000), name: String::new() }
        })
        .collect();
    let mut set = None;
    rate("build an interval set", 1.0, "M ranges", || set = Some(Intervals::new(ranges)));
    let set = set.unwrap();
    let queries: Vec<usize> = (0..1_000_000).map(|_| next(200_000_000)).collect();
    rate("query a set of 1M ranges", 1.0, "M queries", || {
        assert!(queries.iter().map(|q| set.overlaps("1", *q, q + 100).len()).sum::<usize>() > 0);
    });

    let names = |c: char, n: usize| (0..n).map(|i| format!("{c}{i}")).collect::<Vec<_>>();
    let rows = (0..20_000).map(|_| {
        let mean = 10 + next(2000);
        (0..8).map(|_| (mean / 2 + next(mean)) as f64).collect()
    });
    let counts = Counts::new(names('g', 20_000), names('s', 8), rows.collect()).unwrap();
    let treated: Vec<bool> = (0..8).map(|i| i >= 4).collect();
    rate("differential expression, 4 against 4", 20.0, "k genes", || drop(black_box(differential(&counts, &treated).unwrap())));
}
