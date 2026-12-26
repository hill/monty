//! Files. A reader gives lines or bytes whatever the compression, and a
//! mistake in a file names the file and the line it is on.

use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};
use monty_vm::disk::File;
use monty_vm::{Error, Result};
use rayon::prelude::*;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};

pub fn cannot(verb: &str, path: &str, e: &io::Error) -> Error {
    let why = match e.kind() {
        io::ErrorKind::NotFound => "no such file".to_string(),
        io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => e.to_string(),
    };
    Error::new(format!("cannot {verb} {path}: {why}"), 0)
}

/// Compressed bytes of BGZF, which is gzip cut into blocks of at most 64 KB
/// that inflate on their own.
struct Block {
    data: Vec<u8>,
    crc: u32,
    size: usize,
}

const HEADER: usize = 18;

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The whole length of the block whose first bytes these are, or None for
/// something that is not BGZF.
fn block_length(head: &[u8]) -> Option<usize> {
    let ok = head.len() >= HEADER
        && head[..4] == [0x1f, 0x8b, 8, 4]
        && head[12..16] == [b'B', b'C', 2, 0]
        && head[10..12] == [6, 0];
    ok.then(|| usize::from(u16::from_le_bytes([head[16], head[17]])) + 1)
}

fn read_block(src: &mut impl Read) -> io::Result<Option<Block>> {
    let mut head = [0u8; HEADER];
    let mut got = 0;
    while got < HEADER {
        match src.read(&mut head[got..])? {
            0 if got == 0 => return Ok(None),
            0 => return Err(bad("the file ends inside a compressed block")),
            n => got += n,
        }
    }
    let length = block_length(&head).ok_or_else(|| bad("a compressed block has a damaged header"))?;
    if length < HEADER + 8 {
        return Err(bad("a compressed block has a damaged header"));
    }
    let mut data = vec![0; length - HEADER];
    src.read_exact(&mut data).map_err(|_| bad("the file ends inside a compressed block"))?;
    let tail = data.split_off(data.len() - 8);
    let word = |i: usize| u32::from_le_bytes([tail[i], tail[i + 1], tail[i + 2], tail[i + 3]]);
    if word(4) > 1 << 16 {
        return Err(bad("a compressed block has a damaged header"));
    }
    Ok(Some(Block { data, crc: word(0), size: word(4) as usize }))
}

fn inflate(block: &Block) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(block.size);
    let status = Decompress::new(false)
        .decompress_vec(&block.data, &mut out, FlushDecompress::Finish)
        .map_err(|_| bad("a compressed block is damaged"))?;
    let mut crc = Crc::new();
    crc.update(&out);
    if (status != Status::StreamEnd && block.size > 0) || out.len() != block.size || crc.sum() != block.crc {
        return Err(bad("a compressed block is damaged"));
    }
    Ok(out)
}

/// Inflates blocks a batch at a time, one thread to a block.
struct Bgzf<R> {
    src: R,
    ready: Vec<Vec<u8>>,
    at: usize,
    pos: usize,
    /// Met after blocks that were whole, so it waits until they are read.
    failure: Option<io::Error>,
}

const BATCH: usize = 256;

impl<R: Read> Bgzf<R> {
    fn new(src: R) -> Self {
        Bgzf { src, ready: Vec::new(), at: 0, pos: 0, failure: None }
    }

    fn refill(&mut self) -> io::Result<bool> {
        if let Some(e) = self.failure.take() {
            return Err(e);
        }
        let mut blocks = Vec::with_capacity(BATCH);
        while blocks.len() < BATCH {
            match read_block(&mut self.src) {
                Ok(Some(b)) => blocks.push(b),
                Ok(None) => break,
                Err(e) if blocks.is_empty() => return Err(e),
                Err(e) => {
                    self.failure = Some(e);
                    break;
                }
            }
        }
        self.ready = blocks.par_iter().map(inflate).collect::<io::Result<_>>()?;
        (self.at, self.pos) = (0, 0);
        Ok(!self.ready.is_empty())
    }
}

impl<R: Read> BufRead for Bgzf<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        loop {
            while self.at < self.ready.len() && self.pos == self.ready[self.at].len() {
                self.at += 1;
                self.pos = 0;
            }
            if self.at < self.ready.len() {
                break;
            }
            if !self.refill()? {
                return Ok(&[]);
            }
        }
        Ok(&self.ready[self.at][self.pos..])
    }

    fn consume(&mut self, n: usize) {
        self.pos += n;
    }
}

impl<R: Read> Read for Bgzf<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let have = self.fill_buf()?;
        let n = have.len().min(out.len());
        out[..n].copy_from_slice(&have[..n]);
        self.consume(n);
        Ok(n)
    }
}

pub struct Source {
    pub path: String,
    src: Box<dyn BufRead>,
    /// The line last read, counted from 1.
    pub line: usize,
    buf: Vec<u8>,
    /// Set when the caller has seen a line and wants it again.
    again: bool,
}

impl Source {
    pub fn open(path: &str) -> Result<Source> {
        let fail = |e: io::Error| cannot("read", path, &e);
        let file = File::open(path).map_err(fail)?;
        if file.metadata().map_err(fail)?.is_dir() {
            return Err(Error::new(format!("cannot read {path}: it is a directory"), 0));
        }
        let mut file = BufReader::with_capacity(1 << 18, file);
        let head = file.fill_buf().map_err(fail)?;
        let src: Box<dyn BufRead> = if block_length(head).is_some() {
            Box::new(Bgzf::new(file))
        } else if head.starts_with(&[0x1f, 0x8b]) {
            Box::new(BufReader::with_capacity(1 << 18, flate2::bufread::MultiGzDecoder::new(file)))
        } else {
            Box::new(file)
        };
        Ok(Source { path: path.to_string(), src, line: 0, buf: Vec::new(), again: false })
    }

    /// The first bytes of the content, after decompression.
    pub fn peek(&mut self) -> Result<&[u8]> {
        self.src.fill_buf().map_err(|e| cannot("read", &self.path, &e))
    }

    /// The next line without its ending, or None at the end of the file.
    pub fn next(&mut self) -> Result<Option<&[u8]>> {
        if self.again {
            self.again = false;
            return Ok(Some(&self.buf));
        }
        self.buf.clear();
        let n = self.src.read_until(b'\n', &mut self.buf).map_err(|e| cannot("read", &self.path, &e))?;
        if n == 0 {
            return Ok(None);
        }
        self.line += 1;
        while matches!(self.buf.last(), Some(b'\n' | b'\r')) {
            self.buf.pop();
        }
        Ok(Some(&self.buf))
    }

    /// Appends the next line as the file has it, ending included.
    pub fn raw_line(&mut self, out: &mut Vec<u8>) -> Result<usize> {
        self.src.read_until(b'\n', out).map_err(|e| cannot("read", &self.path, &e))
    }

    /// Makes `next` give the same line once more.
    pub fn put_back(&mut self) {
        self.again = true;
    }

    /// The line last read.
    pub fn current(&self) -> &[u8] {
        &self.buf
    }

    pub fn fail(&self, message: impl std::fmt::Display) -> Error {
        fault(&self.path, self.line, message)
    }

    /// Fills `out`, or gives false when the file had already ended.
    pub fn exact(&mut self, out: &mut [u8]) -> Result<bool> {
        let mut got = 0;
        while got < out.len() {
            match self.src.read(&mut out[got..]) {
                Ok(0) if got == 0 => return Ok(false),
                Ok(0) => return Err(Error::new(format!("{}: the file ends inside a record", self.path), 0)),
                Ok(n) => got += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(cannot("read", &self.path, &e)),
            }
        }
        Ok(true)
    }
}

pub fn fault(path: &str, line: usize, message: impl std::fmt::Display) -> Error {
    Error::new(format!("{path}, line {line}: {message}"), 0)
}

const PAYLOAD: usize = 0xff00;
/// The empty block that says a BGZF file was not cut short.
const EOF: [u8; 28] = [
    0x1f, 0x8b, 8, 4, 0, 0, 0, 0, 0, 0xff, 6, 0, 0x42, 0x43, 2, 0, 0x1b, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

fn deflate(data: &[u8]) -> Vec<u8> {
    let raw = |level| {
        let mut out = Vec::with_capacity(data.len() + 1024);
        let done = Compress::new(level, false).compress_vec(data, &mut out, FlushCompress::Finish);
        matches!(done, Ok(Status::StreamEnd)).then_some(out)
    };
    // Stored data always fits, since the payload leaves room for its headers.
    let body = raw(Compression::new(6)).filter(|b| b.len() + HEADER + 8 <= 1 << 16).unwrap_or_else(|| {
        let n = data.len() as u16;
        let mut out = vec![1];
        out.extend(n.to_le_bytes());
        out.extend((!n).to_le_bytes());
        out.extend(data);
        out
    });
    let mut out = Vec::with_capacity(body.len() + HEADER + 8);
    out.extend(&EOF[..16]);
    out.extend(((body.len() + HEADER + 8 - 1) as u16).to_le_bytes());
    out.extend(&body);
    let mut crc = Crc::new();
    crc.update(data);
    out.extend(crc.sum().to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

/// A file being written. A name ending in .gz, .bgz or .bam is compressed as
/// BGZF, which any gzip reader also opens.
pub struct Sink {
    pub path: String,
    out: BufWriter<File>,
    bgzf: bool,
    pending: Vec<u8>,
}

impl Sink {
    pub fn create(path: &str) -> Result<Sink> {
        let file = File::create(path).map_err(|e| cannot("write", path, &e))?;
        let bgzf = [".gz", ".bgz", ".bam"].iter().any(|end| path.ends_with(end));
        Ok(Sink { path: path.to_string(), out: BufWriter::with_capacity(1 << 18, file), bgzf, pending: Vec::new() })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if !self.bgzf {
            return self.out.write_all(bytes).map_err(|e| cannot("write", &self.path, &e));
        }
        self.pending.extend_from_slice(bytes);
        if self.pending.len() >= PAYLOAD * 64 {
            let whole = self.pending.len() / PAYLOAD * PAYLOAD;
            self.flush_blocks(whole)?;
        }
        Ok(())
    }

    fn flush_blocks(&mut self, upto: usize) -> Result<()> {
        let blocks: Vec<Vec<u8>> = self.pending[..upto].par_chunks(PAYLOAD).map(deflate).collect();
        for b in blocks {
            self.out.write_all(&b).map_err(|e| cannot("write", &self.path, &e))?;
        }
        self.pending.drain(..upto);
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        if self.bgzf {
            self.flush_blocks(self.pending.len())?;
            self.out.write_all(&EOF).map_err(|e| cannot("write", &self.path, &e))?;
        }
        self.out.flush().map_err(|e| cannot("write", &self.path, &e))
    }
}

/// Reads ranges of the content of a plain or BGZF file.
pub struct Random {
    path: String,
    file: File,
    /// For BGZF, where each block starts in the file and in the content.
    blocks: Option<Vec<(u64, u64)>>,
    /// The block inflated last, since neighbouring reads share one.
    recent: Option<(usize, Vec<u8>)>,
}

impl Random {
    pub fn open(path: &str) -> Result<Random> {
        let fail = |e: io::Error| cannot("read", path, &e);
        let file = File::open(path).map_err(fail)?;
        let length = file.metadata().map_err(fail)?.len();
        let mut head = [0; HEADER];
        let got = read_at(&file, &mut head, 0).map_err(fail)?;
        let mut blocks = None;
        if block_length(&head[..got]).is_some() {
            // Every block states its own length and the length of its
            // content, so the index comes from hopping along the headers.
            let (mut at, mut content, mut list) = (0u64, 0u64, Vec::new());
            while at < length {
                let got = read_at(&file, &mut head, at).map_err(fail)?;
                let size = block_length(&head[..got])
                    .ok_or_else(|| Error::new(format!("{path}: a compressed block has a damaged header"), 0))?;
                let mut tail = [0; 4];
                if read_at(&file, &mut tail, at + size as u64 - 4).map_err(fail)? < 4 {
                    return Err(Error::new(format!("{path}: the file ends inside a compressed block"), 0));
                }
                list.push((at, content));
                at += size as u64;
                content += u64::from(u32::from_le_bytes(tail));
            }
            list.push((at, content));
            blocks = Some(list);
        } else if head.starts_with(&[0x1f, 0x8b]) {
            return Err(Error::new(format!("{path} is gzipped in one piece, so it has no random access"), 0)
                .hint("bio.write_fasta to a name ending in .gz writes blocks that do"));
        }
        Ok(Random { path: path.to_string(), file, blocks, recent: None })
    }

    /// The content from `at`, as many of `len` bytes as there are.
    pub fn read(&mut self, at: u64, len: usize) -> Result<Vec<u8>> {
        let fail = |e: io::Error| cannot("read", &self.path, &e);
        let Some(blocks) = &self.blocks else {
            // `len` can come from a damaged index, so the file limits it.
            let left = self.file.metadata().map_err(fail)?.len().saturating_sub(at);
            let len = len.min(left as usize);
            let mut out = vec![0; len];
            let got = read_at(&self.file, &mut out, at).map_err(fail)?;
            out.truncate(got);
            return Ok(out);
        };
        let mut out = Vec::new();
        let mut k = blocks.partition_point(|b| b.1 <= at).saturating_sub(1);
        while out.len() < len && k + 1 < blocks.len() {
            if self.recent.as_ref().is_none_or(|r| r.0 != k) {
                let mut raw = vec![0; (blocks[k + 1].0 - blocks[k].0) as usize];
                read_at(&self.file, &mut raw, blocks[k].0).map_err(fail)?;
                let block = read_block(&mut raw.as_slice()).map_err(fail)?;
                let data = block.map(|b| inflate(&b)).transpose().map_err(fail)?.unwrap_or_default();
                self.recent = Some((k, data));
            }
            if let Some((_, data)) = &self.recent {
                let skip = (at + out.len() as u64 - blocks[k].1) as usize;
                let rest = data.get(skip..).unwrap_or_default();
                out.extend_from_slice(&rest[..rest.len().min(len - out.len())]);
            }
            k += 1;
        }
        Ok(out)
    }
}

/// Reads at an offset, as many bytes as the file has.
fn read_at(mut file: &File, out: &mut [u8], at: u64) -> io::Result<usize> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(at))?;
    let mut got = 0;
    while got < out.len() {
        match file.read(&mut out[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

/// Text of a field, which every format here keeps to UTF-8.
pub fn utf8(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

pub fn parse_num(bytes: &[u8]) -> Option<f64> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

pub fn parse_count(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() || bytes.len() > 15 {
        return None;
    }
    bytes.iter().try_fold(0, |n, b| b.is_ascii_digit().then(|| n * 10 + usize::from(b - b'0')))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A path no other test uses, removed when it goes out of scope.
    pub struct Temp(pub String);

    impl Temp {
        pub fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("monty-bio-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir.join(name).to_string_lossy().into_owned())
        }

        pub fn with(name: &str, content: impl AsRef<[u8]>) -> Temp {
            let t = Temp::new(name);
            std::fs::write(&t.0, content).unwrap();
            t
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn bgzf_round_trips_and_is_ordinary_gzip() {
        let t = Temp::new("round.txt.gz");
        let text: Vec<u8> = (0..400_000).flat_map(|i| format!("line {i}\n").into_bytes()).collect();
        let mut sink = Sink::create(&t.0).unwrap();
        text.chunks(100_003).for_each(|c| sink.write(c).unwrap());
        sink.finish().unwrap();
        let mut src = Source::open(&t.0).unwrap();
        let mut n = 0;
        while let Some(line) = src.next().unwrap() {
            assert_eq!(line, format!("line {n}").as_bytes());
            n += 1;
        }
        assert_eq!(n, 400_000);
        let mut plain = Vec::new();
        let raw = std::fs::read(&t.0).unwrap();
        flate2::read::MultiGzDecoder::new(raw.as_slice()).read_to_end(&mut plain).unwrap();
        assert!(plain == text);
        let mut random = Random::open(&t.0).unwrap();
        for at in [0, 65_279, 65_280, 1_000_000, text.len() - 10] {
            let want = &text[at..(at + 70_000).min(text.len())];
            assert!(random.read(at as u64, 70_000).unwrap() == want, "at {at}");
        }
    }

    #[test]
    fn noise_that_does_not_compress_still_fits_its_blocks() {
        let t = Temp::new("noise.gz");
        let mut x = 1u64;
        let noise: Vec<u8> = (0..300_000)
            .map(|_| {
                x = super::super::kmers::scramble(x);
                x as u8
            })
            .collect();
        let mut sink = Sink::create(&t.0).unwrap();
        sink.write(&noise).unwrap();
        sink.finish().unwrap();
        let mut back = vec![0; noise.len()];
        assert!(Source::open(&t.0).unwrap().exact(&mut back).unwrap());
        assert!(back == noise);
    }

    #[test]
    fn a_damaged_or_missing_file_is_an_error() {
        assert!(Source::open("/no/such/file").err().unwrap().message.contains("no such file"));
        let t = Temp::new("cut.gz");
        let mut sink = Sink::create(&t.0).unwrap();
        sink.write(b"hello\nworld\n").unwrap();
        sink.finish().unwrap();
        let mut raw = std::fs::read(&t.0).unwrap();
        raw[20] ^= 0xff;
        std::fs::write(&t.0, &raw).unwrap();
        assert!(Source::open(&t.0).unwrap().next().is_err());
        std::fs::write(&t.0, &raw[..15]).unwrap();
        let mut src = Source::open(&t.0).unwrap();
        assert!(src.next().is_err());
    }
}
