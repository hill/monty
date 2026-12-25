//! FASTA, FASTQ and random access through a .fai index.

use super::io::{cannot, fault, parse_count, utf8, Random, Sink, Source};
use super::seq::{Nuc, Quality, DNA_CODE, DNA_LETTERS};
use monty_vm::{Error, Result};
use std::collections::{HashMap, HashSet};

const BAD: u8 = 0xff;

const fn amino_table() -> [u8; 256] {
    let mut out = [BAD; 256];
    let mut i = b'A';
    while i <= b'Z' {
        out[i as usize] = i;
        out[i.to_ascii_lowercase() as usize] = i;
        i += 1;
    }
    out[b'*' as usize] = b'*';
    out
}

static AMINO: [u8; 256] = amino_table();

pub struct Entry {
    pub name: String,
    pub description: String,
    /// Base sets or amino acid letters, by the table that read them.
    pub symbols: Vec<u8>,
}

/// The name up to the first space, and what follows it.
fn title(line: &[u8]) -> (String, String) {
    let text = utf8(line);
    let text = text.trim_end();
    match text.split_once([' ', '\t']) {
        Some((name, rest)) => (name.to_string(), rest.trim_start().to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// Appends a line through a table, naming the first letter it has no entry for.
fn translate(line: &[u8], table: &[u8; 256], kind: &str, out: &mut Vec<u8>) -> std::result::Result<(), String> {
    let from = out.len();
    out.extend(line.iter().map(|b| table[*b as usize]));
    if let Some(at) = out[from..].iter().position(|c| *c == BAD) {
        return Err(format!("'{}' in column {} is not {kind}", utf8(&line[at..=at]), at + 1));
    }
    Ok(())
}

pub fn next_fasta(src: &mut Source, protein: bool) -> Result<Option<Entry>> {
    let (table, kind) = if protein { (&AMINO, "an amino acid") } else { (&DNA_CODE, "a DNA base") };
    let (name, description) = loop {
        match src.next()? {
            None => return Ok(None),
            Some(b"") => {}
            Some([b'>', rest @ ..]) => break title(rest),
            Some(_) => return Err(src.fail("expected a header line starting with '>'")),
        }
    };
    let mut symbols = Vec::new();
    loop {
        let Some(line) = src.next()? else { break };
        if line.first() == Some(&b'>') {
            src.put_back();
            break;
        }
        let line = line.trim_ascii();
        if let Err(message) = translate(line, table, kind, &mut symbols) {
            return Err(src.fail(message));
        }
    }
    Ok(Some(Entry { name, description, symbols }))
}

pub fn write_fasta(sink: &mut Sink, name: &str, description: &str, letters: &str, width: usize) -> Result<()> {
    let gap = if description.is_empty() { "" } else { " " };
    let mut out = format!(">{name}{gap}{description}\n").into_bytes();
    if letters.is_empty() {
        out.push(b'\n');
    }
    for row in letters.as_bytes().chunks(width.max(1)) {
        out.extend_from_slice(row);
        out.push(b'\n');
    }
    sink.write(&out)
}

pub struct Read {
    pub name: String,
    pub description: String,
    pub seq: Nuc,
    pub quality: Quality,
}

/// Reads a record whose sequence and scores may each run over several lines.
/// The scores end when there is one for every base, since `@` is a score too.
pub fn next_fastq(src: &mut Source) -> Result<Option<Read>> {
    let (name, description) = loop {
        match src.next()? {
            None => return Ok(None),
            Some(b"") => {}
            Some([b'@', rest @ ..]) => break title(rest),
            Some(_) => return Err(src.fail("expected a read starting with '@'")),
        }
    };
    let mut codes = Vec::new();
    loop {
        let Some(line) = src.next()? else {
            return Err(src.fail(format!("the read '{name}' ends before its scores")));
        };
        if line.first() == Some(&b'+') {
            break;
        }
        if let Err(message) = translate(line, &DNA_CODE, "a DNA base", &mut codes) {
            return Err(src.fail(message));
        }
    }
    let mut scores: Vec<u8> = Vec::with_capacity(codes.len());
    let mut first = true;
    while first || scores.len() < codes.len() {
        first = false;
        let Some(line) = src.next()? else { break };
        if let Some(b) = line.iter().find(|b| !(b'!'..=b'~').contains(b)) {
            let message = format!("{:?} is not a quality score", *b as char);
            return Err(src.fail(message));
        }
        scores.extend(line.iter().map(|b| b - b'!'));
    }
    if scores.len() != codes.len() {
        let message = format!("the read '{name}' has {} bases and {} scores", codes.len(), scores.len());
        return Err(src.fail(message));
    }
    Ok(Some(Read { name, description, seq: Nuc::from_codes(&codes), quality: Quality(scores.into()) }))
}

pub fn write_fastq(sink: &mut Sink, read: &Read) -> Result<()> {
    let gap = if read.description.is_empty() { "" } else { " " };
    let text = format!(
        "@{}{gap}{}\n{}\n+\n{}\n",
        read.name,
        read.description,
        read.seq.letters(DNA_LETTERS),
        read.quality.text()
    );
    sink.write(text.as_bytes())
}

/// One line of a .fai file. The layout is samtools', so either program can
/// use the other's index.
#[derive(Debug, Clone, PartialEq)]
pub struct Contig {
    pub name: String,
    pub length: usize,
    offset: usize,
    bases: usize,
    width: usize,
}

pub struct Genome {
    pub path: String,
    pub contigs: Vec<Contig>,
    by_name: HashMap<String, usize>,
    file: Random,
}

impl Genome {
    pub fn open(path: &str) -> Result<Genome> {
        let file = Random::open(path)?;
        let index = format!("{path}.fai");
        let changed = |p: &str| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        // An index older than its genome describes some other genome.
        let fresh = matches!((changed(&index), changed(path)), (Some(i), Some(g)) if i >= g);
        let contigs = if fresh { read_index(&index)? } else { build_index(path)? };
        let by_name = contigs.iter().enumerate().map(|(i, c)| (c.name.clone(), i)).collect();
        Ok(Genome { path: path.to_string(), contigs, by_name, file })
    }

    pub fn contig(&self, name: &str) -> Result<&Contig> {
        self.by_name.get(name).map(|i| &self.contigs[*i]).ok_or_else(|| {
            let names: Vec<&str> = self.contigs.iter().take(4).map(|c| c.name.as_str()).collect();
            let more = if self.contigs.len() > 4 { ", ..." } else { "" };
            Error::new(format!("{} has no sequence '{name}'", self.path), 0)
                .hint(format!("it has {}{more}", names.join(", ")))
        })
    }

    /// The bases from `start` up to `end`.
    pub fn fetch(&mut self, name: &str, start: usize, end: usize) -> Result<Nuc> {
        let c = self.contig(name)?.clone();
        if start > end || end > c.length {
            return Err(Error::new(
                format!("{name} is {} bases long, so {start} to {end} is outside it", c.length),
                0,
            ));
        }
        if start == end {
            return Ok(Nuc::from_codes(&[]));
        }
        let at = |i: usize| c.offset + i / c.bases * c.width + i % c.bases;
        let raw = self.file.read(at(start) as u64, at(end - 1) + 1 - at(start))?;
        let mut codes = Vec::with_capacity(end - start);
        for b in raw.iter().filter(|b| !b.is_ascii_whitespace()) {
            let code = DNA_CODE[*b as usize];
            if code == BAD {
                return Err(Error::new(
                    format!("{}: '{}' in {name} is not a DNA base", self.path, utf8(&[*b])),
                    0,
                ));
            }
            codes.push(code);
        }
        if codes.len() != end - start {
            return Err(Error::new(format!("{} does not match its index", self.path), 0)
                .hint(format!("delete {}.fai and it is worked out again", self.path)));
        }
        Ok(Nuc::from_codes(&codes))
    }

    pub fn write_index(&self) -> Result<String> {
        let path = format!("{}.fai", self.path);
        let text: String = self
            .contigs
            .iter()
            .map(|c| format!("{}\t{}\t{}\t{}\t{}\n", c.name, c.length, c.offset, c.bases, c.width))
            .collect();
        std::fs::write(&path, text).map_err(|e| cannot("write", &path, &e))?;
        Ok(path)
    }
}

fn read_index(path: &str) -> Result<Vec<Contig>> {
    let mut src = Source::open(path)?;
    let mut out = Vec::new();
    while let Some(line) = src.next()? {
        let f: Vec<&[u8]> = line.split(|b| *b == b'\t').collect();
        let numbers: Option<Vec<usize>> = f.iter().skip(1).map(|x| parse_count(x)).collect();
        match numbers.as_deref() {
            Some([length, offset, bases, width]) if *bases > 0 || *length == 0 => out.push(Contig {
                name: utf8(f[0]).into_owned(),
                length: *length,
                offset: *offset,
                bases: (*bases).max(1),
                width: *width,
            }),
            _ => return Err(src.fail("expected a name and four whole numbers")),
        }
    }
    Ok(out)
}

fn build_index(path: &str) -> Result<Vec<Contig>> {
    let mut src = Source::open(path)?;
    let mut out: Vec<Contig> = Vec::new();
    let (mut offset, mut line_no, mut ended) = (0usize, 0usize, false);
    let mut raw = Vec::new();
    let mut names = HashSet::new();
    loop {
        raw.clear();
        if src.raw_line(&mut raw)? == 0 {
            // samtools leaves a sequence with no bases out of an index.
            out.retain(|c| c.length > 0);
            return Ok(out);
        }
        line_no += 1;
        offset += raw.len();
        if raw[0] == b'>' {
            let (name, _) = title(raw[1..].trim_ascii_end());
            if !names.insert(name.clone()) {
                return Err(fault(path, line_no, format!("the sequence '{name}' appears twice")));
            }
            out.push(Contig { name, length: 0, offset, bases: 0, width: 0 });
            ended = false;
            continue;
        }
        let bases = raw.trim_ascii_end().len();
        let Some(c) = out.last_mut() else {
            return Err(fault(path, line_no, "expected a header line starting with '>'"));
        };
        if bases > 0 && ended {
            return Err(fault(path, line_no, format!("the lines of '{}' differ in length", c.name))
                .hint("random access wants every line but the last to be the same length"));
        }
        if c.length == 0 {
            (c.bases, c.width) = (bases, raw.len());
        }
        if bases > c.bases {
            return Err(fault(path, line_no, format!("the lines of '{}' differ in length", c.name))
                .hint("random access wants every line but the last to be the same length"));
        }
        ended = bases < c.bases || raw.len() != c.width;
        c.length += bases;
    }
}

#[cfg(test)]
mod tests {
    use super::super::io::tests::Temp;
    use super::*;

    #[test]
    fn fasta_joins_lines_and_splits_the_header() {
        let t = Temp::with("a.fa", ">one first record\nACGT\nNNRY\r\n\n>two\n>three x\nac\n");
        let mut src = Source::open(&t.0).unwrap();
        let mut seen = Vec::new();
        while let Some(e) = next_fasta(&mut src, false).unwrap() {
            seen.push((e.name, e.description, Nuc::from_codes(&e.symbols).letters(DNA_LETTERS)));
        }
        let want = [("one", "first record", "ACGTNNRY"), ("two", "", ""), ("three", "x", "AC")];
        assert_eq!(seen, want.map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())));
    }

    #[test]
    fn a_malformed_file_names_its_line() {
        let read = |name: &str, text: &str| {
            let t = Temp::with(name, text);
            let mut src = Source::open(&t.0).unwrap();
            if text.starts_with('@') {
                while next_fastq(&mut src)?.is_some() {}
            } else {
                while next_fasta(&mut src, false)?.is_some() {}
            }
            Ok::<(), Error>(())
        };
        let message = |r: Result<()>| r.unwrap_err().message;
        assert!(message(read("b1.fa", ">x\nACGT\nAC!T\n")).ends_with("line 3: '!' in column 3 is not a DNA base"));
        assert!(message(read("b2.fa", "ACGT\n")).contains("line 1: expected a header"));
        assert!(message(read("b3.fq", "@r\nACGT\n+\nIII\n")).contains("4 bases and 3 scores"));
        assert!(message(read("b4.fq", "@r\nACGT\n")).contains("ends before its scores"));
        assert!(message(read("b5.fq", "@r\nAC\n+\nII\nxx\n")).contains("line 5: expected a read"));
    }

    // Cock et al. 2010, NAR 38, 1767: a score line may start with '@', and a
    // record may wrap.
    #[test]
    fn fastq_reads_wrapped_records_and_scores_that_start_with_at() {
        let t = Temp::with("c.fq", "@r1 d\nACGT\nAC\n+r1\n@@II\nII\n@r2\n\n+\n\n");
        let mut src = Source::open(&t.0).unwrap();
        let r = next_fastq(&mut src).unwrap().unwrap();
        assert_eq!((r.name.as_str(), r.description.as_str(), r.seq.len()), ("r1", "d", 6));
        assert_eq!(&r.quality.0[..3], [31, 31, 40]);
        assert_eq!(next_fastq(&mut src).unwrap().unwrap().seq.len(), 0);
        assert!(next_fastq(&mut src).unwrap().is_none());
    }

    // The index lines are what samtools 1.24 `faidx` writes for this file.
    #[test]
    fn the_index_is_the_one_samtools_writes() {
        let text = ">chr1 test\nACGTACGTAC\nGTACGTACGT\nACG\n>chr2\nTTTT\n>empty\n>chr3\nGGGGCCCCAA\nAA\n";
        let t = Temp::with("g.fa", text);
        let mut g = Genome::open(&t.0).unwrap();
        let index = g.write_index().unwrap();
        let written = std::fs::read_to_string(&index).unwrap();
        assert_eq!(written, include_str!("testdata/g.fa.fai"));
        assert_eq!(Genome::open(&t.0).unwrap().contigs, g.contigs);
        assert_eq!(g.fetch("chr1", 8, 22).unwrap().letters(DNA_LETTERS), "ACGTACGTACGTAC");
        assert_eq!(g.fetch("chr3", 9, 12).unwrap().letters(DNA_LETTERS), "AAA");
        assert!(g.fetch("chr2", 0, 5).err().unwrap().message.contains("4 bases long"));
        assert!(g.fetch("chrX", 0, 5).err().unwrap().hint.unwrap().contains("chr1"));
        std::fs::remove_file(index).unwrap();
    }

    #[test]
    fn a_blocked_genome_has_the_same_random_access() {
        let line = "ACGTTGCAAC".repeat(6);
        let body: String = (0..5000).map(|_| format!("{line}\n")).collect();
        let t = Temp::new("g.fa.gz");
        let mut sink = Sink::create(&t.0).unwrap();
        sink.write(format!(">a\n{body}>b\n{body}").as_bytes()).unwrap();
        sink.finish().unwrap();
        let mut g = Genome::open(&t.0).unwrap();
        assert_eq!(g.contigs[1].length, 300_000);
        let whole = line.repeat(5000);
        assert_eq!(g.fetch("b", 131_071, 262_145).unwrap().letters(DNA_LETTERS), whole[131_071..262_145]);
    }
}
