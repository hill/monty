//! The tab separated formats: VCF, BED, GFF3 and GTF. Ranges are counted from
//! 0 and leave their end out, whatever the file does.

use super::io::{parse_count, parse_num, utf8, Sink, Source};
use monty_vm::{Error, Result};
use std::fmt::Write;

fn split(line: &[u8]) -> Vec<&[u8]> {
    line.split(|b| *b == b'\t').collect()
}

fn dot(bytes: &[u8]) -> Option<String> {
    (bytes != b".").then(|| utf8(bytes).into_owned())
}

/// The next line that is not blank and not a comment.
fn data_line(src: &mut Source) -> Result<bool> {
    loop {
        match src.next()? {
            None => return Ok(false),
            Some(line) if line.is_empty() || line[0] == b'#' => {}
            Some(_) => return Ok(true),
        }
    }
}

fn count(src: &Source, bytes: &[u8], what: &str) -> Result<usize> {
    parse_count(bytes).ok_or_else(|| src.fail(format!("'{}' is not a {what}", utf8(bytes))))
}

fn score(src: &Source, bytes: &[u8]) -> Result<Option<f64>> {
    if bytes == b"." {
        return Ok(None);
    }
    parse_num(bytes)
        .map(Some)
        .ok_or_else(|| src.fail(format!("'{}' is not a score", utf8(bytes))))
}

/// A number as these files write one, with no exponent and no spare zeros.
fn number(n: Option<f64>) -> String {
    n.map_or(".".to_string(), |n| n.to_string())
}

pub struct Variant {
    pub chrom: String,
    pub start: usize,
    pub end: usize,
    pub id: Option<String>,
    pub reference: String,
    pub alts: Vec<String>,
    pub quality: Option<f64>,
    /// Empty when the file says nothing, `PASS` when it passed.
    pub filters: Vec<String>,
    pub info: Vec<(String, String)>,
    pub format: Vec<String>,
    /// One column per sample, as the file has it.
    pub calls: Vec<String>,
}

pub struct VcfReader {
    src: Source,
    pub text: String,
    pub samples: Vec<String>,
}

impl VcfReader {
    pub fn open(path: &str) -> Result<VcfReader> {
        let mut src = Source::open(path)?;
        if src.peek()?.starts_with(b"BCF") {
            return Err(Error::new(format!("{path} is BCF, and bio reads VCF"), 0)
                .hint(format!("bcftools view -O z -o calls.vcf.gz {path}")));
        }
        let (mut text, mut samples) = (String::new(), None);
        while let Some(line) = src.next()? {
            if line.first() != Some(&b'#') {
                src.put_back();
                break;
            }
            let line = utf8(line).into_owned();
            text.push_str(&line);
            text.push('\n');
            if line.starts_with("#CHROM") {
                samples = Some(line.split('\t').skip(9).map(str::to_string).collect());
                break;
            }
        }
        let Some(samples) = samples else {
            return Err(src.fail("a VCF wants a #CHROM line before its first variant"));
        };
        Ok(VcfReader { src, text, samples })
    }

    pub fn next(&mut self) -> Result<Option<Variant>> {
        if !data_line(&mut self.src)? {
            return Ok(None);
        }
        let src = &self.src;
        let f = split(src.current());
        if f.len() < 8 {
            return Err(src.fail(format!("a variant has 8 columns or more, and this has {}", f.len())));
        }
        let position = count(src, f[1], "position")?;
        let list = |bytes: &[u8], by: char| -> Vec<String> {
            if bytes == b"." { Vec::new() } else { utf8(bytes).split(by).map(str::to_string).collect() }
        };
        let reference = utf8(f[3]).into_owned();
        if reference.is_empty() || !reference.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(src.fail(format!("'{reference}' is not a reference allele")));
        }
        let info: Vec<(String, String)> = list(f[7], ';')
            .into_iter()
            .filter(|p| !p.is_empty())
            .map(|p| match p.split_once('=') {
                Some((k, v)) => (k.to_string(), v.to_string()),
                None => (p, String::new()),
            })
            .collect();
        let start = position.saturating_sub(1);
        let stated = info.iter().find(|(k, _)| k == "END").and_then(|(_, v)| v.parse::<usize>().ok());
        let calls: Vec<String> = f.iter().skip(9).map(|c| utf8(c).into_owned()).collect();
        if calls.len() != self.samples.len() {
            return Err(src.fail(format!(
                "the header names {} samples and this line has {}",
                self.samples.len(),
                calls.len()
            )));
        }
        Ok(Some(Variant {
            chrom: utf8(f[0]).into_owned(),
            start,
            end: stated.filter(|e| *e > start).unwrap_or(start + reference.len()),
            id: dot(f[2]),
            reference,
            alts: list(f[4], ','),
            quality: score(src, f[5])?,
            filters: list(f[6], ';'),
            info,
            format: f.get(8).map(|b| list(b, ':')).unwrap_or_default(),
            calls,
        }))
    }
}

pub fn vcf_header(text: &str, samples: &[String]) -> String {
    let mut out: String = text.lines().filter(|l| l.starts_with("##")).fold(String::new(), |mut out, l| {
        let _ = writeln!(out, "{l}");
        out
    });
    if !out.starts_with("##fileformat") {
        out.insert_str(0, "##fileformat=VCFv4.3\n");
    }
    out.push_str("#CHROM\tPOS\tID\tREF\tALT\tQUAL\tFILTER\tINFO");
    if !samples.is_empty() {
        let _ = write!(out, "\tFORMAT\t{}", samples.join("\t"));
    }
    out.push('\n');
    out
}

pub fn write_variant(sink: &mut Sink, v: &Variant) -> Result<()> {
    let or_dot = |s: String| if s.is_empty() { ".".to_string() } else { s };
    let info: Vec<String> =
        v.info.iter().map(|(k, x)| if x.is_empty() { k.clone() } else { format!("{k}={x}") }).collect();
    let mut line = format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        v.chrom,
        v.start + 1,
        v.id.as_deref().unwrap_or("."),
        v.reference,
        or_dot(v.alts.join(",")),
        number(v.quality),
        or_dot(v.filters.join(";")),
        or_dot(info.join(";")),
    );
    if !v.calls.is_empty() {
        let _ = write!(line, "\t{}\t{}", or_dot(v.format.join(":")), v.calls.join("\t"));
    }
    line.push('\n');
    sink.write(line.as_bytes())
}

/// The alleles of a GT field, None for one that was not called.
pub fn alleles(gt: &str) -> Vec<Option<usize>> {
    gt.split(['/', '|']).map(|a| a.parse().ok()).collect()
}

pub struct Bed {
    pub chrom: String,
    pub start: usize,
    pub end: usize,
    pub name: Option<String>,
    pub score: Option<f64>,
    pub strand: Option<String>,
    /// The columns past the sixth.
    pub rest: Vec<String>,
}

pub fn next_bed(src: &mut Source) -> Result<Option<Bed>> {
    loop {
        if !data_line(src)? {
            return Ok(None);
        }
        let line = src.current();
        if !line.starts_with(b"track") && !line.starts_with(b"browser") {
            break;
        }
    }
    let line = src.current();
    // The format allows any white space between columns, and tabs when a name
    // holds a space.
    let f: Vec<&[u8]> = if line.contains(&b'\t') {
        split(line)
    } else {
        line.split(u8::is_ascii_whitespace).filter(|f| !f.is_empty()).collect()
    };
    if f.len() < 3 {
        return Err(src.fail("a BED line wants a chromosome, a start and an end"));
    }
    let (start, end) = (count(src, f[1], "position")?, count(src, f[2], "position")?);
    if end < start {
        return Err(src.fail(format!("the range {start} to {end} runs backwards")));
    }
    Ok(Some(Bed {
        chrom: utf8(f[0]).into_owned(),
        start,
        end,
        name: f.get(3).and_then(|b| dot(b)),
        score: f.get(4).map_or(Ok(None), |b| score(src, b))?,
        strand: f.get(5).and_then(|b| dot(b)),
        rest: f.iter().skip(6).map(|b| utf8(b).into_owned()).collect(),
    }))
}

pub fn write_bed(sink: &mut Sink, b: &Bed) -> Result<()> {
    let mut columns = vec![b.chrom.clone(), b.start.to_string(), b.end.to_string()];
    let last = if !b.rest.is_empty() || b.strand.is_some() {
        3
    } else if b.score.is_some() {
        2
    } else {
        usize::from(b.name.is_some())
    };
    let more = [
        b.name.clone().unwrap_or(".".into()),
        number(b.score),
        b.strand.clone().unwrap_or(".".into()),
    ];
    columns.extend(more.into_iter().take(last));
    columns.extend(b.rest.iter().cloned());
    sink.write((columns.join("\t") + "\n").as_bytes())
}

pub struct Feature {
    pub chrom: String,
    pub source: Option<String>,
    pub kind: String,
    pub start: usize,
    pub end: usize,
    pub score: Option<f64>,
    pub strand: Option<String>,
    pub phase: Option<usize>,
    pub attributes: Vec<(String, String)>,
}

/// Decodes the %09 escapes GFF3 uses for its own separators.
fn unescape(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
        if let (b'%', Some(a), Some(b)) = (bytes[i], hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
            out.push((a * 16 + b) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    utf8(&out).into_owned()
}

fn escape(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if matches!(c, '%' | ';' | '=' | '&') || c.is_ascii_control() {
            let _ = write!(out, "%{:02X}", c as u32);
        } else {
            out.push(c);
        }
        out
    })
}

/// GTF writes `gene_id "x"; tag "y"; tag "z";`. A key given twice keeps every
/// value, with commas between, as GFF3 writes a list.
fn gtf_attributes(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut rest = text.trim_start();
    while let Some((key, after)) = rest.split_once(|c: char| c.is_whitespace()) {
        let after = after.trim_start();
        let (value, tail) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => after.split_once(';').map_or((after, ""), |(v, _)| (v, &after[v.len()..])),
        };
        match out.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => {
                v.push(',');
                v.push_str(value.trim());
            }
            None => out.push((key.to_string(), value.trim().to_string())),
        }
        rest = tail.trim_start_matches(|c: char| c == ';' || c.is_whitespace());
    }
    out
}

fn gff_attributes(text: &str) -> Vec<(String, String)> {
    text.split(';')
        .filter_map(|p| p.trim().split_once('='))
        .map(|(k, v)| (unescape(k), unescape(v)))
        .collect()
}

/// Reads GFF3 or GTF, telling them apart by how a line writes its attributes.
pub fn next_feature(src: &mut Source) -> Result<Option<Feature>> {
    // A `##FASTA` line ends the features and starts the genome itself.
    loop {
        match src.next()? {
            None => return Ok(None),
            Some(line) if line.starts_with(b"##FASTA") || line.starts_with(b">") => {
                while src.next()?.is_some() {}
                return Ok(None);
            }
            Some(line) if line.is_empty() || line[0] == b'#' => {}
            Some(_) => break,
        }
    }
    let f = split(src.current());
    if f.len() != 9 {
        return Err(src.fail(format!("a feature has 9 columns, and this has {}", f.len())));
    }
    let (first, end) = (count(src, f[3], "position")?, count(src, f[4], "position")?);
    if first == 0 || end + 1 < first {
        return Err(src.fail(format!("{first} to {end} is not a range counted from 1")));
    }
    let phase = match f[7] {
        b"." => None,
        [p @ b'0'..=b'2'] => Some(usize::from(p - b'0')),
        other => return Err(src.fail(format!("'{}' is not a phase", utf8(other)))),
    };
    let text = utf8(f[8]);
    let head = text.split(';').next().unwrap_or_default().trim();
    let gff = match (head.find('='), head.find(char::is_whitespace)) {
        (Some(equals), Some(space)) => equals < space,
        (equals, _) => equals.is_some(),
    };
    Ok(Some(Feature {
        chrom: unescape(&utf8(f[0])),
        source: dot(f[1]),
        kind: utf8(f[2]).into_owned(),
        start: first - 1,
        end,
        score: score(src, f[5])?,
        strand: dot(f[6]),
        phase,
        attributes: if gff { gff_attributes(&text) } else { gtf_attributes(&text) },
    }))
}

pub fn write_feature(sink: &mut Sink, f: &Feature, gtf: bool) -> Result<()> {
    let attributes: Vec<String> = f
        .attributes
        .iter()
        .map(|(k, v)| if gtf { format!("{k} \"{v}\";") } else { format!("{}={}", escape(k), escape(v)) })
        .collect();
    let attributes = attributes.join(if gtf { " " } else { ";" });
    let line = format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        f.chrom,
        f.source.as_deref().unwrap_or("."),
        f.kind,
        f.start + 1,
        f.end,
        number(f.score),
        f.strand.as_deref().unwrap_or("."),
        f.phase.map_or(".".to_string(), |p| p.to_string()),
        if attributes.is_empty() { "." } else { &attributes }
    );
    sink.write(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::super::io::tests::Temp;
    use super::*;

    // The example of section 1.1 of the VCF 4.3 specification.
    const VCF: &str = include_str!("testdata/spec.vcf");

    #[test]
    fn the_specification_example_round_trips() {
        let t = Temp::with("spec.vcf", VCF);
        let mut r = VcfReader::open(&t.0).unwrap();
        assert_eq!(r.samples, ["NA00001", "NA00002", "NA00003"]);
        let out = Temp::new("again.vcf");
        let mut sink = Sink::create(&out.0).unwrap();
        sink.write(vcf_header(&r.text, &r.samples).as_bytes()).unwrap();
        let mut seen = Vec::new();
        while let Some(v) = r.next().unwrap() {
            write_variant(&mut sink, &v).unwrap();
            seen.push(v);
        }
        sink.finish().unwrap();
        assert_eq!(std::fs::read_to_string(&out.0).unwrap(), VCF);
        assert_eq!((seen[0].start, seen[0].end, seen[0].quality), (14369, 14370, Some(29.0)));
        assert_eq!(seen[2].alts, ["G", "T"]);
        assert_eq!(seen[3].alts.len(), 0);
        assert_eq!((seen[4].start, seen[4].end), (1234566, 1234569));
        assert_eq!(alleles("1|2"), [Some(1), Some(2)]);
        assert_eq!(alleles("./."), [None, None]);
    }

    #[test]
    fn bed_keeps_its_columns() {
        let text = "chr1\t0\t10\nchr1\t5\t20\tgeneA\nchr2\t1\t9\t.\t3.5\t-\t1\t9\n";
        let t = Temp::with("a.bed", format!("track name=x\n#c\n{text}"));
        let mut src = Source::open(&t.0).unwrap();
        let out = Temp::new("b.bed");
        let mut sink = Sink::create(&out.0).unwrap();
        while let Some(b) = next_bed(&mut src).unwrap() {
            write_bed(&mut sink, &b).unwrap();
        }
        sink.finish().unwrap();
        assert_eq!(std::fs::read_to_string(&out.0).unwrap(), text);
    }

    // Lines from the canonical gene of the GFF3 specification, and the CDS
    // example of the GTF 2.2 page.
    #[test]
    fn gff_and_gtf_give_the_same_record() {
        let t = Temp::with(
            "a.gff3",
            "##gff-version 3\nctg123\t.\tmRNA\t1050\t9000\t.\t+\t.\tID=mRNA00001;Parent=gene00001;Note=a%3Bb\n\
             381\tTwinscan\tCDS\t380\t401\t.\t+\t0\tgene_id \"001\"; transcript_id \"001.1\"; tag \"a\"; tag \"b\";\n\
             ##FASTA\n>ctg123\nACGT\n",
        );
        let mut src = Source::open(&t.0).unwrap();
        let a = next_feature(&mut src).unwrap().unwrap();
        assert_eq!((a.start, a.end, a.kind.as_str()), (1049, 9000, "mRNA"));
        assert_eq!(a.attributes[2], ("Note".to_string(), "a;b".to_string()));
        let b = next_feature(&mut src).unwrap().unwrap();
        assert_eq!((b.start, b.end, b.phase), (379, 401, Some(0)));
        assert_eq!(b.attributes[0], ("gene_id".to_string(), "001".to_string()));
        assert_eq!(b.attributes[2], ("tag".to_string(), "a,b".to_string()));
        assert!(next_feature(&mut src).unwrap().is_none());
        let out = Temp::new("b.gff3");
        let mut sink = Sink::create(&out.0).unwrap();
        write_feature(&mut sink, &a, false).unwrap();
        write_feature(&mut sink, &b, true).unwrap();
        sink.finish().unwrap();
        let text = std::fs::read_to_string(&out.0).unwrap();
        assert!(text.starts_with("ctg123\t.\tmRNA\t1050\t9000\t.\t+\t.\tID=mRNA00001;Parent=gene00001;Note=a%3Bb\n"));
        assert!(text.contains("gene_id \"001\"; transcript_id \"001.1\";"));
    }

    #[test]
    fn malformed_lines_are_named() {
        let e = |name: &str, text: &str| -> String {
            let t = Temp::with(name, text);
            let mut src = Source::open(&t.0).unwrap();
            let failed = if name.ends_with("bed") {
                next_bed(&mut src).err()
            } else if name.ends_with("vcf") {
                match VcfReader::open(&t.0) {
                    Ok(mut r) => r.next().err(),
                    Err(e) => Some(e),
                }
            } else {
                next_feature(&mut src).err()
            };
            failed.unwrap().message
        };
        assert!(e("x.bed", "chr1\t9\t3\n").contains("line 1: the range 9 to 3 runs backwards"));
        assert!(e("y.bed", "chr1\tx\t3\n").contains("'x' is not a position"));
        assert!(e("x.vcf", "chr1\t1\n").contains("#CHROM"));
        assert!(e("y.vcf", "#CHROM\tPOS\n1\t2\n").contains("line 2: a variant has 8 columns"));
        assert!(e("x.gff", "a\tb\tc\n").contains("9 columns, and this has 3"));
    }
}
