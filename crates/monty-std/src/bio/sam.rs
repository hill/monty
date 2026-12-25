//! Alignments, as SAM text or BAM. Positions are counted from 0 here and
//! turned to SAM's count from 1 only in SAM text.

use super::io::{parse_num, utf8, Sink, Source};
use super::seq::{Nuc, Quality, DNA_CODE, DNA_LETTERS, N};
use monty_vm::{Error, Result};
use std::collections::HashMap;
use std::fmt::Write;

pub const REVERSE: u16 = 16;
pub const UNMAPPED: u16 = 4;
/// Unmapped, secondary, failed or duplicate, which samtools leaves out of a
/// pileup.
pub const SKIPPED: u16 = 0x704;

const OPS: &[u8; 9] = b"MIDNSHP=X";

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Header {
    pub text: String,
    pub contigs: Vec<(String, usize)>,
}

impl Header {
    pub fn index(&self) -> HashMap<&str, usize> {
        self.contigs.iter().enumerate().map(|(i, c)| (c.0.as_str(), i)).collect()
    }

    /// The text, with an @SQ line for each contig that has none.
    pub fn full_text(&self) -> String {
        let mut out = self.text.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !self.text.lines().any(|l| l.starts_with("@SQ")) {
            for (name, length) in &self.contigs {
                let _ = writeln!(out, "@SQ\tSN:{name}\tLN:{length}");
            }
        }
        out
    }
}

#[derive(Clone)]
pub struct Aligned {
    pub name: String,
    pub flag: u16,
    /// Index into the header's contigs.
    pub contig: Option<usize>,
    pub start: usize,
    pub mapq: u8,
    pub cigar: Vec<(u8, u32)>,
    pub mate_contig: Option<usize>,
    pub mate_start: usize,
    pub insert: i64,
    pub seq: Nuc,
    /// Empty when the file has none.
    pub quality: Quality,
    /// Optional fields as SAM writes them, tabs between.
    pub tags: String,
}

fn consumes_reference(op: u8) -> bool {
    matches!(op, b'M' | b'D' | b'N' | b'=' | b'X')
}

pub fn consumes_read(op: u8) -> bool {
    matches!(op, b'M' | b'I' | b'S' | b'=' | b'X')
}

pub fn reference_span(cigar: &[(u8, u32)]) -> usize {
    cigar.iter().filter(|c| consumes_reference(c.0)).map(|c| c.1 as usize).sum()
}

fn read_span(cigar: &[(u8, u32)]) -> usize {
    cigar.iter().filter(|c| consumes_read(c.0)).map(|c| c.1 as usize).sum()
}

pub fn cigar_text(cigar: &[(u8, u32)]) -> String {
    if cigar.is_empty() {
        return "*".to_string();
    }
    cigar.iter().fold(String::new(), |mut out, (op, n)| {
        let _ = write!(out, "{n}{}", *op as char);
        out
    })
}

pub fn parse_cigar(text: &[u8]) -> Option<Vec<(u8, u32)>> {
    if text == b"*" {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut n: Option<u32> = None;
    for b in text {
        if b.is_ascii_digit() {
            n = Some(n.unwrap_or(0).checked_mul(10)?.checked_add(u32::from(b - b'0'))?);
        } else {
            if !OPS.contains(b) {
                return None;
            }
            out.push((*b, n.take()?));
        }
    }
    (n.is_none() && !out.is_empty()).then_some(out)
}

impl Aligned {
    pub fn end(&self) -> usize {
        self.start + reference_span(&self.cigar)
    }

    fn check(&self) -> std::result::Result<(), String> {
        if !self.quality.0.is_empty() && self.quality.0.len() != self.seq.len() {
            return Err(format!(
                "the read '{}' has {} bases and {} scores",
                self.name,
                self.seq.len(),
                self.quality.0.len()
            ));
        }
        if !self.cigar.is_empty() && !self.seq.is_empty() && read_span(&self.cigar) != self.seq.len() {
            return Err(format!("the CIGAR of '{}' does not fit its {} bases", self.name, self.seq.len()));
        }
        Ok(())
    }
}

pub struct Reader {
    src: Source,
    pub header: Header,
    names: HashMap<String, usize>,
    bam: bool,
    count: usize,
    raw: Vec<u8>,
}

impl Reader {
    pub fn open(path: &str) -> Result<Reader> {
        let mut src = Source::open(path)?;
        let bam = src.peek()?.starts_with(b"BAM\x01");
        if src.peek()?.starts_with(b"CRAM") {
            return Err(Error::new(format!("{path} is CRAM, and bio reads SAM and BAM"), 0)
                .hint(format!("samtools view -b -o reads.bam {path}")));
        }
        let header = if bam { bam_header(&mut src)? } else { sam_header(&mut src)? };
        let names = header.contigs.iter().enumerate().map(|(i, c)| (c.0.clone(), i)).collect();
        Ok(Reader { src, header, names, bam, count: 0, raw: Vec::new() })
    }

    pub fn next(&mut self) -> Result<Option<Aligned>> {
        self.count += 1;
        if self.bam {
            return self.next_bam();
        }
        loop {
            match self.src.next()? {
                None => return Ok(None),
                Some(b"") => {}
                Some(_) => break,
            }
        }
        let parsed = parse_sam(self.src.current(), &self.names).and_then(|a| a.check().map(|()| a));
        parsed.map(Some).map_err(|m| self.src.fail(m))
    }

    fn next_bam(&mut self) -> Result<Option<Aligned>> {
        let mut size = [0; 4];
        if !self.src.exact(&mut size)? {
            return Ok(None);
        }
        let size = u32::from_le_bytes(size) as usize;
        let fail = |m: String| Error::new(format!("{}, record {}: {m}", self.src.path, self.count), 0);
        if !(32..1 << 29).contains(&size) {
            return Err(fail("the record has an impossible length".into()));
        }
        self.raw.resize(size, 0);
        if !self.src.exact(&mut self.raw)? {
            return Err(Error::new(format!("{}: the file ends inside a record", self.src.path), 0));
        }
        let contigs = self.header.contigs.len();
        let fail = |m: String| Error::new(format!("{}, record {}: {m}", self.src.path, self.count), 0);
        let read = parse_bam(&self.raw, contigs).ok_or_else(|| fail("the record is damaged".into()))?;
        read.check().map_err(fail)?;
        Ok(Some(read))
    }
}

fn sam_header(src: &mut Source) -> Result<Header> {
    let mut header = Header::default();
    while let Some(line) = src.next()? {
        if line.first() != Some(&b'@') {
            src.put_back();
            break;
        }
        let line = utf8(line).into_owned();
        if line.starts_with("@SQ") {
            let field = |tag: &str| line.split('\t').find_map(|f| f.strip_prefix(tag));
            let name = field("SN:").map(str::to_string);
            let (Some(name), Some(length)) = (name, field("LN:").and_then(|l| l.parse().ok())) else {
                return Err(src.fail("an @SQ line wants SN and LN"));
            };
            header.contigs.push((name, length));
        }
        header.text.push_str(&line);
        header.text.push('\n');
    }
    Ok(header)
}

fn bam_header(src: &mut Source) -> Result<Header> {
    let short = |src: &Source| Error::new(format!("{}: the BAM header is cut short", src.path), 0);
    let number = |src: &mut Source| -> Result<usize> {
        let mut b = [0; 4];
        if !src.exact(&mut b)? {
            return Err(short(src));
        }
        Ok(u32::from_le_bytes(b) as usize)
    };
    let bytes = |src: &mut Source, n: usize| -> Result<Vec<u8>> {
        if n > 1 << 30 {
            return Err(Error::new(format!("{}: the BAM header is damaged", src.path), 0));
        }
        let mut out = vec![0; n];
        if n > 0 && !src.exact(&mut out)? {
            return Err(short(src));
        }
        Ok(out)
    };
    bytes(src, 4)?;
    let n = number(src)?;
    let text = bytes(src, n)?;
    let mut header = Header { text: utf8(&text).trim_end_matches('\0').to_string(), contigs: Vec::new() };
    for _ in 0..number(src)? {
        let n = number(src)?;
        let name = bytes(src, n)?;
        let length = number(src)?;
        header.contigs.push((utf8(name.strip_suffix(b"\0").unwrap_or(&name)).into_owned(), length));
    }
    Ok(header)
}

fn parse_sam(line: &[u8], names: &HashMap<String, usize>) -> std::result::Result<Aligned, String> {
    let mut f = line.splitn(12, |b| *b == b'\t');
    let mut field = |what: &str| f.next().ok_or_else(|| format!("the line has no {what}"));
    let name = utf8(field("name")?).into_owned();
    let flag = field("flag")?;
    let contig = field("reference name")?;
    let start = field("position")?;
    let mapq = field("mapping quality")?;
    let cigar = field("CIGAR")?;
    let mate = field("mate reference")?;
    let mate_start = field("mate position")?;
    let insert = field("template length")?;
    let seq = field("sequence")?;
    let quality = field("quality")?;
    let tags = f.next().map(|t| utf8(t).into_owned()).unwrap_or_default();

    let whole = |bytes: &[u8], what: &str, most: f64| {
        parse_num(bytes)
            .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= most)
            .ok_or_else(|| format!("'{}' is not a {what}", utf8(bytes)))
    };
    let find = |bytes: &[u8]| match names.get(&*utf8(bytes)) {
        _ if bytes == b"*" => Ok(None),
        Some(i) => Ok(Some(*i)),
        None => Err(format!("the header has no sequence '{}'", utf8(bytes))),
    };
    let contig = find(contig)?;
    let start = whole(start, "position", 4294967295.0)? as usize;
    let mate_start = whole(mate_start, "position", 4294967295.0)? as usize;
    let mut codes = Vec::new();
    if seq != b"*" {
        for b in seq {
            // `=` says the base matches a reference this record does not hold.
            let code = if matches!(b, b'=' | b'.') { N } else { DNA_CODE[*b as usize] };
            if code == 0xff {
                return Err(format!("'{}' is not a DNA base", utf8(&[*b])));
            }
            codes.push(code);
        }
    }
    let quality = if quality == b"*" { Quality([].into()) } else { Quality::parse(quality, 33)? };
    Ok(Aligned {
        name,
        flag: whole(flag, "flag", 65535.0)? as u16,
        // A position of 0 means there is none.
        contig: contig.filter(|_| start > 0),
        start: start.saturating_sub(1),
        mapq: whole(mapq, "mapping quality", 255.0)? as u8,
        cigar: parse_cigar(cigar).ok_or_else(|| format!("'{}' is not a CIGAR", utf8(cigar)))?,
        mate_contig: if mate == b"=" { contig } else { find(mate)? }.filter(|_| mate_start > 0),
        mate_start: mate_start.saturating_sub(1),
        insert: parse_num(insert).ok_or_else(|| format!("'{}' is not a template length", utf8(insert)))? as i64,
        seq: Nuc::from_codes(&codes),
        quality,
        tags,
    })
}

/// Reads little-endian values off the front of a slice.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn array<const K: usize>(&mut self) -> Option<[u8; K]> {
        self.take(K)?.try_into().ok()
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let n = self.0.iter().position(|b| *b == 0)?;
        let out = self.take(n)?;
        self.take(1)?;
        Some(out)
    }
}

fn parse_bam(raw: &[u8], contigs: usize) -> Option<Aligned> {
    let mut c = Cursor(raw);
    let index = |i: i32| if i < 0 { Some(None) } else { ((i as usize) < contigs).then_some(Some(i as usize)) };
    let contig = index(c.i32()?)?;
    let start = c.i32()?;
    let [name_len, mapq] = c.array()?;
    c.u16()?;
    let ops = c.u16()?;
    let flag = c.u16()?;
    let bases = c.u32()? as usize;
    let mate_contig = index(c.i32()?)?;
    let mate_start = c.i32()?;
    let insert = c.i32()?;
    let name = c.take(usize::from(name_len))?;
    let cigar_word = |w: u32| Some((*OPS.get((w & 15) as usize)?, w >> 4));
    let mut cigar = (0..ops).map(|_| cigar_word(c.u32()?)).collect::<Option<Vec<_>>>()?;
    let packed = c.take(bases.div_ceil(2))?;
    let seq = if packed.iter().any(|b| b >> 4 == 0 || (b & 15 == 0)) {
        let mut codes = Nuc::from_packed(packed, bases).codes();
        codes.iter_mut().filter(|c| **c == 0).for_each(|c| *c = N);
        Nuc::from_codes(&codes)
    } else {
        Nuc::from_packed(packed, bases)
    };
    let scores = c.take(bases)?;
    // 255 throughout says there are no scores.
    let quality = Quality(if scores.first() == Some(&0xff) { [].into() } else { scores.into() });
    let mut tags = String::new();
    while !c.0.is_empty() {
        let tag: [u8; 2] = c.array()?;
        let [kind] = c.array()?;
        // A CIGAR of more than 65535 parts does not fit its field. The spec
        // puts it in this tag and leaves a stand-in behind.
        if tag == *b"CG" && kind == b'B' && cigar.first().is_some_and(|o| *o == (b'S', bases as u32)) {
            if c.array()? != [b'I'] {
                return None;
            }
            let n = c.u32()?;
            cigar = (0..n).map(|_| cigar_word(c.u32()?)).collect::<Option<Vec<_>>>()?;
            continue;
        }
        if !tags.is_empty() {
            tags.push('\t');
        }
        let _ = write!(tags, "{}{}", tag[0] as char, tag[1] as char);
        read_tag(&mut c, kind, &mut tags)?;
    }
    Some(Aligned {
        name: utf8(name.strip_suffix(b"\0")?).into_owned(),
        flag,
        contig: contig.filter(|_| start >= 0),
        start: start.max(0) as usize,
        mapq,
        cigar,
        mate_contig: mate_contig.filter(|_| mate_start >= 0),
        mate_start: mate_start.max(0) as usize,
        insert: i64::from(insert),
        seq,
        quality,
        tags,
    })
}

fn read_number(c: &mut Cursor, kind: u8, out: &mut String) -> Option<()> {
    let _ = match kind {
        b'c' => write!(out, "{}", c.array::<1>()?[0] as i8),
        b'C' => write!(out, "{}", c.array::<1>()?[0]),
        b's' => write!(out, "{}", c.u16()? as i16),
        b'S' => write!(out, "{}", c.u16()?),
        b'i' => write!(out, "{}", c.i32()?),
        b'I' => write!(out, "{}", c.u32()?),
        b'f' => write!(out, "{}", f32::from_le_bytes(c.array()?)),
        _ => return None,
    };
    Some(())
}

fn read_tag(c: &mut Cursor, kind: u8, out: &mut String) -> Option<()> {
    match kind {
        b'A' => {
            let _ = write!(out, ":A:{}", c.array::<1>()?[0] as char);
        }
        b'Z' | b'H' => {
            let _ = write!(out, ":{}:{}", kind as char, utf8(c.text()?));
        }
        b'B' => {
            let [of] = c.array()?;
            let _ = write!(out, ":B:{}", of as char);
            for _ in 0..c.u32()? {
                out.push(',');
                read_number(c, of, out)?;
            }
        }
        _ => {
            out.push_str(if kind == b'f' { ":f:" } else { ":i:" });
            read_number(c, kind, out)?;
        }
    }
    Some(())
}

pub struct Writer {
    sink: Sink,
    header: Header,
    bam: bool,
}

impl Writer {
    pub fn create(path: &str, header: Header) -> Result<Writer> {
        let mut sink = Sink::create(path)?;
        let bam = path.ends_with(".bam");
        let text = header.full_text();
        if bam {
            let mut out = b"BAM\x01".to_vec();
            out.extend((text.len() as u32).to_le_bytes());
            out.extend(text.as_bytes());
            out.extend((header.contigs.len() as u32).to_le_bytes());
            for (name, length) in &header.contigs {
                out.extend((name.len() as u32 + 1).to_le_bytes());
                out.extend(name.as_bytes());
                out.push(0);
                out.extend((*length as u32).to_le_bytes());
            }
            sink.write(&out)?;
        } else {
            sink.write(text.as_bytes())?;
        }
        Ok(Writer { sink, header, bam })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn write(&mut self, read: &Aligned) -> Result<()> {
        read.check().map_err(|m| Error::new(format!("{}: {m}", self.sink.path), 0))?;
        if self.bam {
            let raw = to_bam(read).map_err(|m| Error::new(format!("{}: {m}", self.sink.path), 0))?;
            self.sink.write(&raw)
        } else {
            self.sink.write(to_sam(read, &self.header).as_bytes())
        }
    }

    pub fn finish(&mut self) -> Result<()> {
        self.sink.finish()
    }
}

pub fn to_sam(r: &Aligned, header: &Header) -> String {
    let name = |i: Option<usize>| i.map_or("*", |i| header.contigs[i].0.as_str());
    let at = |i: Option<usize>, start: usize| if i.is_some() { start + 1 } else { 0 };
    let or_star = |s: String| if s.is_empty() { "*".to_string() } else { s };
    let mate = if r.mate_contig.is_some() && r.mate_contig == r.contig { "=" } else { name(r.mate_contig) };
    let gap = if r.tags.is_empty() { "" } else { "\t" };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{mate}\t{}\t{}\t{}\t{}{gap}{}\n",
        r.name,
        r.flag,
        name(r.contig),
        at(r.contig, r.start),
        r.mapq,
        cigar_text(&r.cigar),
        at(r.mate_contig, r.mate_start),
        r.insert,
        or_star(r.seq.letters(DNA_LETTERS)),
        or_star(r.quality.text()),
        r.tags
    )
}

/// The smallest bin of the UCSC scheme that holds a range, as section 5.3 of
/// the SAM specification computes it.
fn bin(start: usize, end: usize) -> u16 {
    let end = end - 1;
    for (shift, offset) in [(14, 4681), (17, 585), (20, 73), (23, 9), (26, 1)] {
        if start >> shift == end >> shift {
            return (offset + (start >> shift)) as u16;
        }
    }
    0
}

fn to_bam(r: &Aligned) -> std::result::Result<Vec<u8>, String> {
    let mut out = vec![0; 4];
    let index = |i: Option<usize>| i.map_or(-1, |i| i as i32);
    let at = |i: Option<usize>, start: usize| if i.is_some() { start as i32 } else { -1 };
    if r.name.len() > 254 {
        return Err(format!("the name '{}' is longer than BAM's 254 bytes", r.name));
    }
    let start = at(r.contig, r.start);
    let words = |cigar: &[(u8, u32)]| -> Vec<u32> {
        cigar.iter().map(|(op, n)| n << 4 | OPS.iter().position(|o| o == op).unwrap_or(0) as u32).collect()
    };
    let long = r.cigar.len() > 65535;
    let span = reference_span(&r.cigar);
    let cigar = if long {
        words(&[(b'S', r.seq.len() as u32), (b'N', span as u32)])
    } else {
        words(&r.cigar)
    };
    out.extend(index(r.contig).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.push(r.name.len() as u8 + 1);
    out.push(r.mapq);
    // A read with no position belongs in the bin the spec gives for -1 to 0.
    let bin = if start < 0 { 4680 } else { bin(r.start, r.start + span.max(1)) };
    out.extend(bin.to_le_bytes());
    out.extend((cigar.len() as u16).to_le_bytes());
    out.extend(r.flag.to_le_bytes());
    out.extend((r.seq.len() as u32).to_le_bytes());
    out.extend(index(r.mate_contig).to_le_bytes());
    out.extend(at(r.mate_contig, r.mate_start).to_le_bytes());
    out.extend((r.insert as i32).to_le_bytes());
    out.extend(r.name.as_bytes());
    out.push(0);
    cigar.iter().for_each(|w| out.extend(w.to_le_bytes()));
    out.extend_from_slice(&r.seq.packed());
    if r.quality.0.is_empty() {
        out.resize(out.len() + r.seq.len(), 0xff);
    } else {
        out.extend_from_slice(&r.quality.0);
    }
    for tag in r.tags.split('\t').filter(|t| !t.is_empty()) {
        write_tag(tag, &mut out).ok_or_else(|| format!("'{tag}' is not an optional field"))?;
    }
    if long {
        out.extend(b"CGBI");
        out.extend((r.cigar.len() as u32).to_le_bytes());
        words(&r.cigar).iter().for_each(|w| out.extend(w.to_le_bytes()));
    }
    let size = (out.len() - 4) as u32;
    out[..4].copy_from_slice(&size.to_le_bytes());
    Ok(out)
}

/// The smallest integer type that holds a value, as samtools chooses.
fn integer_kind(n: i64) -> Option<u8> {
    Some(match n {
        0..=0xff => b'C',
        0x100..=0xffff => b'S',
        0x1_0000..=0xffff_ffff => b'I',
        -0x80..=-1 => b'c',
        -0x8000..=-0x81 => b's',
        -0x8000_0000..=-0x8001 => b'i',
        _ => return None,
    })
}

fn write_number(text: &str, kind: u8, out: &mut Vec<u8>) -> Option<()> {
    if kind == b'f' {
        out.extend(text.parse::<f32>().ok()?.to_le_bytes());
        return Some(());
    }
    let n: i64 = text.parse().ok()?;
    match kind {
        b'c' => out.extend(i8::try_from(n).ok()?.to_le_bytes()),
        b'C' => out.extend(u8::try_from(n).ok()?.to_le_bytes()),
        b's' => out.extend(i16::try_from(n).ok()?.to_le_bytes()),
        b'S' => out.extend(u16::try_from(n).ok()?.to_le_bytes()),
        b'i' => out.extend(i32::try_from(n).ok()?.to_le_bytes()),
        b'I' => out.extend(u32::try_from(n).ok()?.to_le_bytes()),
        _ => return None,
    }
    Some(())
}

fn write_tag(tag: &str, out: &mut Vec<u8>) -> Option<()> {
    let bytes = tag.as_bytes();
    if bytes.len() < 5 || bytes[2] != b':' || bytes[4] != b':' || !tag.is_char_boundary(5) {
        return None;
    }
    let value = &tag[5..];
    out.extend(&bytes[..2]);
    match bytes[3] {
        b'A' => {
            let [one] = value.as_bytes() else { return None };
            out.extend([b'A', *one]);
        }
        b'i' => {
            let kind = integer_kind(value.parse().ok()?)?;
            out.push(kind);
            write_number(value, kind, out)?;
        }
        b'f' => {
            out.push(b'f');
            write_number(value, b'f', out)?;
        }
        kind @ (b'Z' | b'H') => {
            out.push(kind);
            out.extend(value.as_bytes());
            out.push(0);
        }
        b'B' => {
            let mut parts = value.split(',');
            let [of] = parts.next()?.as_bytes() else { return None };
            out.extend([b'B', *of]);
            let items: Vec<&str> = parts.collect();
            out.extend((items.len() as u32).to_le_bytes());
            items.iter().try_for_each(|x| write_number(x, *of, out))?;
        }
        _ => return None,
    }
    Some(())
}

/// The value of an optional field, without its type.
pub fn tag<'a>(tags: &'a str, name: &str) -> Option<&'a str> {
    tags.split('\t').find_map(|t| t.strip_prefix(name)?.strip_prefix(':')?.split_once(':').map(|v| v.1))
}

#[cfg(test)]
mod tests {
    use super::super::io::tests::Temp;
    use super::*;

    const SAM: &str = include_str!("testdata/spec.sam");

    fn read_all(path: &str) -> (Header, Vec<String>) {
        let mut r = Reader::open(path).unwrap();
        let mut out = Vec::new();
        while let Some(a) = r.next().unwrap() {
            out.push(to_sam(&a, &r.header));
        }
        (r.header, out)
    }

    // The example of section 1.1 of the SAM specification, with fields of
    // every type added.
    #[test]
    fn sam_text_round_trips_through_sam_and_bam() {
        let t = Temp::with("spec.sam", SAM);
        let (header, lines) = read_all(&t.0);
        assert_eq!(header.contigs, [("ref".to_string(), 45)]);
        assert_eq!(header.text.clone() + &lines.concat(), SAM);
        for name in ["again.sam", "again.bam", "again.sam.gz"] {
            let out = Temp::new(name);
            let mut w = Writer::create(&out.0, header.clone()).unwrap();
            let mut r = Reader::open(&t.0).unwrap();
            while let Some(a) = r.next().unwrap() {
                w.write(&a).unwrap();
            }
            w.finish().unwrap();
            assert_eq!(read_all(&out.0), (header.clone(), lines.clone()), "{name}");
        }
    }

    // testdata/spec.bam was written from spec.sam by samtools 1.24.
    #[test]
    fn a_bam_from_samtools_reads_as_its_sam() {
        let t = Temp::with("spec.bam", include_bytes!("testdata/spec.bam"));
        let (_, lines) = read_all(&t.0);
        let want: Vec<&str> = SAM.lines().filter(|l| !l.starts_with('@')).collect();
        assert_eq!(lines.iter().map(|l| l.trim_end()).collect::<Vec<_>>(), want);
    }

    #[test]
    fn malformed_alignments_name_their_place() {
        let head = "@SQ\tSN:ref\tLN:45\n";
        let bad = |name: &str, line: &str| {
            let t = Temp::with(name, format!("{head}{line}\n"));
            Reader::open(&t.0).unwrap().next().err().unwrap().message
        };
        assert!(bad("m1.sam", "r\t0\tref\t1").contains("line 2: the line has no mapping quality"));
        assert!(bad("m2.sam", "r\t0\tchr9\t1\t0\t1M\t*\t0\t0\tA\tI").contains("no sequence 'chr9'"));
        assert!(bad("m3.sam", "r\t0\tref\t1\t0\t2M\t*\t0\t0\tA\tI").contains("does not fit its 1 bases"));
        assert!(bad("m4.sam", "r\t0\tref\t1\t0\t1Q\t*\t0\t0\tA\tI").contains("'1Q' is not a CIGAR"));
        let mut raw = include_bytes!("testdata/spec.bam").to_vec();
        raw.truncate(raw.len() - 60);
        let t = Temp::with("m5.bam", raw);
        let mut r = Reader::open(&t.0);
        let failed = loop {
            match r.as_mut().map(|r| r.next()) {
                Ok(Ok(Some(_))) => {}
                Ok(Ok(None)) => break false,
                Ok(Err(_)) | Err(_) => break true,
            }
        };
        assert!(failed);
    }

    #[test]
    fn tags_are_read_by_name() {
        assert_eq!(tag("NM:i:1\tMD:Z:3:A2", "MD"), Some("3:A2"));
        assert_eq!(tag("NM:i:1", "AS"), None);
    }
}
