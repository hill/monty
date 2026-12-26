//! Delimited text by the rules of RFC 4180, one row at a time.

use crate::sys::{make_parent, path_of};
use crate::wire::{brief, entries, fail, json, to_json, Base, Kind};
use monty_vm::disk::File;
use monty_vm::native::{Host, Package};
use monty_vm::value::{Json, Object};
use monty_vm::{Error, Result, Value};
use std::any::Any;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

pub static PACKAGE: Package = Package {
    name: "csv",
    source: include_str!("../packages/csv.mt"),
    through: &["_open", "_all", "write", "writer", "finish"],
    natives: &[
        ("_open", open),
        ("_next", next),
        ("_all", all),
        ("parse", parse),
        ("format", format_rows),
        ("write", write),
        ("writer", writer),
        ("add", add),
        ("finish", finish),
    ],
};

/// One value, and whether quotes held it. Quotes are the only difference
/// between text that is empty and text that is not there.
#[derive(Debug, Clone, PartialEq)]
struct Cell {
    text: String,
    quoted: bool,
}

struct Scanner<R> {
    from: R,
    sep: u8,
    line: usize,
}

impl<R: BufRead> Scanner<R> {
    /// The next row, however many lines its quotes span. Blank lines are not
    /// rows.
    fn row(&mut self) -> Result<Option<Vec<Cell>>> {
        loop {
            let mut raw = Vec::new();
            if !self.pull(&mut raw)? {
                return Ok(None);
            }
            if self.line == 1 && raw.starts_with(b"\xef\xbb\xbf") {
                raw.drain(..3);
            }
            if !raw.iter().all(|b| matches!(b, b'\r' | b'\n')) {
                return self.cells(raw).map(Some);
            }
        }
    }

    fn pull(&mut self, raw: &mut Vec<u8>) -> Result<bool> {
        let got = self.from.read_until(b'\n', raw).map_err(|e| Error::new(format!("cannot read on: {e}"), 0))?;
        self.line += usize::from(got > 0);
        Ok(got > 0)
    }

    fn cells(&mut self, mut raw: Vec<u8>) -> Result<Vec<Cell>> {
        let opened = self.line;
        let mut out = Vec::new();
        let mut i = 0;
        loop {
            let mut text = Vec::new();
            let quoted = raw.get(i) == Some(&b'"');
            if quoted {
                i += 1;
                loop {
                    match raw.get(i).copied() {
                        Some(b'"') if raw.get(i + 1) == Some(&b'"') => {
                            text.push(b'"');
                            i += 2;
                        }
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(b) => {
                            text.push(b);
                            i += 1;
                        }
                        None if self.pull(&mut raw)? => {}
                        None => return fail(format!("line {opened} opens a quote that never closes")),
                    }
                }
            } else {
                while let Some(b) = raw.get(i).filter(|b| **b != self.sep && **b != b'\n') {
                    text.push(*b);
                    i += 1;
                }
                if raw.get(i).is_none_or(|b| *b == b'\n') && text.last() == Some(&b'\r') {
                    text.pop();
                }
            }
            let text = String::from_utf8(text).map_err(|_| Error::new(format!("line {opened} is not UTF-8 text"), 0))?;
            out.push(Cell { text, quoted });
            match &raw[i..] {
                [b, ..] if *b == self.sep => i += 1,
                [] | [b'\n'] | [b'\r', b'\n'] | [b'\r'] => return Ok(out),
                _ => return fail(format!("line {} has text after a closing quote", self.line)),
            }
        }
    }
}

struct Reader<R> {
    rows: Scanner<R>,
    /// Column names and how each reads, or None when the file has no header.
    columns: Option<Vec<(String, Kind)>>,
}

impl<R: BufRead> Reader<R> {
    fn new(from: R, sep: u8, header: bool, kinds: &[(String, Kind)]) -> Result<Self> {
        if let Some((name, _)) = kinds.iter().find(|(_, k)| k.base == Base::Body || k.many) {
            return fail(format!("{name} cannot be read out of one cell").as_str())
                .map_err(|e: Error| e.hint("a list travels in a cell as json"));
        }
        let mut rows = Scanner { from, sep, line: 0 };
        if !header {
            return Ok(Reader { rows, columns: None });
        }
        let mut columns: Vec<(String, Kind)> = Vec::new();
        for (i, cell) in rows.row()?.unwrap_or_default().into_iter().enumerate() {
            let name = if cell.text.is_empty() { format!("column{}", i + 1) } else { cell.text };
            if columns.iter().any(|(n, _)| *n == name) {
                return fail(format!("the header names '{}' twice", brief(&name)));
            }
            let kind = kinds.iter().find(|(n, _)| *n == name).map_or(Kind::TEXT, |(_, k)| *k);
            columns.push((name, kind));
        }
        Ok(Reader { rows, columns: Some(columns) })
    }

    fn next(&mut self) -> Result<Option<Json>> {
        let Some(cells) = self.rows.row()? else { return Ok(None) };
        let Some(columns) = &self.columns else {
            return Ok(Some(Json::Array(cells.into_iter().map(|c| Json::String(c.text)).collect())));
        };
        if cells.len() != columns.len() {
            return fail(format!(
                "line {} has {} values and the header names {}",
                self.rows.line,
                cells.len(),
                columns.len()
            ));
        }
        let named = columns.iter().zip(cells).map(|((name, kind), cell)| {
            let empty_text = cell.quoted && cell.text.is_empty() && kind.base == Base::Str;
            (name.clone(), if empty_text { Json::String(String::new()) } else { kind.read(&cell.text) })
        });
        Ok(Some(Json::Object(named.collect())))
    }

    fn all(mut self) -> Result<Value> {
        let mut out = Vec::new();
        while let Some(row) = self.next()? {
            out.push(row);
        }
        Ok(json(Json::Array(out)))
    }
}

/// An empty separator means the one the file's name implies.
fn separator(given: &str, path: &Path) -> Result<u8> {
    match given.as_bytes() {
        [] => {
            let tabs = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv") || e.eq_ignore_ascii_case("tab"));
            Ok(if tabs { b'\t' } else { b',' })
        }
        [b] if b.is_ascii() && !matches!(b, b'"' | b'\r' | b'\n') => Ok(*b),
        _ => fail("a separator is one plain character, such as \",\" or \"\\t\""),
    }
}

struct FileReader {
    path: String,
    inner: RefCell<Reader<Box<dyn BufRead>>>,
}

impl Object for FileReader {
    fn type_name(&self) -> &str {
        "_Reader"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Names the file a problem is in, which the scanner does not know.
fn within<T>(path: &str, result: Result<T>) -> Result<T> {
    result.map_err(|e| Error { message: format!("{path}: {}", e.message), ..e })
}

/// The bytes of a file through `Fs`. `Fs.read` rewrites line endings, and one
/// inside quotes is data.
fn bytes_of(host: &mut dyn Host, path: &Value) -> Result<Vec<u8>> {
    let held = host.op("Fs", "read_bytes", std::slice::from_ref(path))?;
    Ok(held.to_nums()?.into_iter().map(|b| b as u8).collect())
}

fn open(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = args[0].as_str()?;
    let sep = separator(args[2].as_str()?, Path::new(path))?;
    let kinds = Kind::table(&args[1])?;
    // No operation of `Fs` reads a piece of a file, so only the real disk is
    // read as it is needed.
    let from: Box<dyn BufRead> = if host.provided("Fs") {
        Box::new(std::io::Cursor::new(bytes_of(host, &args[0])?))
    } else {
        let file = File::open(path_of(path)).map_err(|e| Error::new(format!("cannot read {path}: {e}"), 0))?;
        Box::new(BufReader::with_capacity(1 << 16, file))
    };
    let inner = RefCell::new(within(path, Reader::new(from, sep, args[3].as_bool()?, &kinds))?);
    Ok(Value::object(FileReader { path: path.to_string(), inner }))
}

fn next(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let reader: &FileReader = args[0].downcast()?;
    let row = within(&reader.path, reader.inner.borrow_mut().next())?;
    Ok(Value::opt(row.map(json)))
}

fn all(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = args[0].as_str()?;
    let sep = separator(args[2].as_str()?, Path::new(path))?;
    let kinds = Kind::table(&args[1])?;
    let bytes = bytes_of(host, &args[0])?;
    within(path, Reader::new(&bytes[..], sep, args[3].as_bool()?, &kinds).and_then(Reader::all))
}

fn parse(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let sep = separator(args[1].as_str()?, Path::new(""))?;
    Reader::new(args[0].as_str()?.as_bytes(), sep, args[2].as_bool()?, &[])?.all()
}

struct Rows<W> {
    to: W,
    sep: u8,
    names: Vec<String>,
    written: usize,
}

impl<W: Write> Rows<W> {
    fn new(to: W, sep: u8) -> Self {
        Rows { to, sep, names: vec![], written: 0 }
    }

    /// The first row names the columns, and the rest have to agree with it.
    fn add(&mut self, row: &Value) -> Result<()> {
        let parts = entries(row)?;
        if self.written == 0 {
            self.names = parts.iter().map(|(n, _)| n.clone()).collect();
            if self.names.is_empty() {
                return fail("a row needs at least one field");
            }
            let header: Vec<_> = self.names.iter().map(|n| Json::String(n.clone())).collect();
            self.line(&header)?;
        }
        if let Some((extra, _)) = parts.iter().find(|(n, _)| !self.names.contains(n)) {
            return fail(format!("the header has no column {extra}"));
        }
        let cells: Vec<Json> = self
            .names
            .iter()
            .map(|n| parts.iter().find(|(p, _)| p == n).map_or(Ok(Json::Null), |(_, v)| to_json(v)))
            .collect::<Result<_>>()?;
        self.line(&cells)?;
        self.written += 1;
        Ok(())
    }

    fn line(&mut self, cells: &[Json]) -> Result<()> {
        let mut out = Vec::new();
        for (i, cell) in cells.iter().enumerate() {
            if i > 0 {
                out.push(self.sep);
            }
            let text = match cell {
                Json::Null => String::new(),
                Json::String(s) => s.clone(),
                other => other.to_string(),
            };
            let awkward = text.bytes().any(|b| b == self.sep || matches!(b, b'"' | b'\r' | b'\n'));
            // A bare empty line would read back as no row at all.
            let vanishes = text.is_empty() && (cell.is_string() || cells.len() == 1);
            if awkward || vanishes {
                out.extend(format!("\"{}\"", text.replace('"', "\"\"")).bytes());
            } else {
                out.extend(text.bytes());
            }
        }
        out.extend(b"\r\n");
        self.to.write_all(&out).map_err(|e| Error::new(format!("cannot write: {e}"), 0))
    }
}

/// Where rows go. `Fs` writes a whole file at once, so under a provider they
/// wait in memory until the file is finished.
enum Sink {
    Disk(BufWriter<File>),
    Held(Vec<u8>),
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Sink::Disk(file) => file.write(bytes),
            Sink::Held(out) => out.write(bytes),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Sink::Disk(file) => file.flush(),
            Sink::Held(_) => Ok(()),
        }
    }
}

struct FileWriter {
    path: String,
    /// None once the file is finished.
    inner: RefCell<Option<Rows<Sink>>>,
}

impl Object for FileWriter {
    fn type_name(&self) -> &str {
        "Writer"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn create(path: &str) -> Result<Sink> {
    let at = path_of(path);
    make_parent(&at)?;
    let file = File::create(&at).map_err(|e| Error::new(format!("cannot write {path}: {e}"), 0))?;
    Ok(Sink::Disk(BufWriter::with_capacity(1 << 16, file)))
}

/// The text of some records, and how many there were.
fn text_of(rows: &Value, sep: u8) -> Result<(Value, usize)> {
    let mut out = Rows::new(Vec::new(), sep);
    rows.to_values()?.iter().try_for_each(|r| out.add(r))?;
    Ok((as_text(out.to)?, out.written))
}

fn as_text(bytes: Vec<u8>) -> Result<Value> {
    String::from_utf8(bytes).map(Value::str).map_err(|_| Error::new("the rows are not UTF-8 text", 0))
}

fn format_rows(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    text_of(&args[0], separator(args[1].as_str()?, Path::new(""))?).map(|(text, _)| text)
}

fn write(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = args[0].as_str()?;
    let sep = separator(args[2].as_str()?, Path::new(path))?;
    let (text, written) = within(path, text_of(&args[1], sep))?;
    host.op("Fs", "write", &[args[0].clone(), text])?;
    Ok(Value::Num(written as f64))
}

fn writer(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = args[0].as_str()?;
    let sep = separator(args[1].as_str()?, Path::new(path))?;
    let to = if host.provided("Fs") { Sink::Held(Vec::new()) } else { create(path)? };
    let inner = RefCell::new(Some(Rows::new(to, sep)));
    Ok(Value::object(FileWriter { path: path.to_string(), inner }))
}

fn add(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let writer: &FileWriter = args[0].downcast()?;
    match &mut *writer.inner.borrow_mut() {
        Some(rows) => within(&writer.path, rows.add(&args[1])).map(|()| Value::Nil),
        None => fail(format!("{} is already finished", writer.path)),
    }
}

fn finish(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let writer: &FileWriter = args[0].downcast()?;
    let Some(mut rows) = writer.inner.borrow_mut().take() else {
        return fail(format!("{} is already finished", writer.path));
    };
    let written = Value::Num(rows.written as f64);
    match rows.to {
        Sink::Disk(ref mut file) => {
            file.flush().map_err(|e| Error::new(format!("{}: cannot write: {e}", writer.path), 0))?;
        }
        // The layer it was opened under is what keeps it off the disk.
        Sink::Held(_) if !host.provided("Fs") => {
            return fail(format!("{} was opened under a layer for Fs, so finish it there too", writer.path));
        }
        Sink::Held(out) => {
            host.op("Fs", "write", &[Value::str(writer.path.as_str()), as_text(out)?])?;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::record;
    use crate::wire::tests::{as_json, TestHost};
    use serde_json::json;

    fn read(text: &str) -> Result<Json> {
        parse(&mut TestHost::new(), &[Value::str(text), Value::str(","), Value::Bool(true)]).map(|v| as_json(&v))
    }

    fn typed(text: &str, kinds: &[(&str, &str)]) -> Json {
        let kinds: Vec<_> = kinds.iter().map(|(n, k)| (n.to_string(), Kind::parse(k).unwrap())).collect();
        as_json(&Reader::new(text.as_bytes(), b',', true, &kinds).unwrap().all().unwrap())
    }

    #[test]
    fn the_rules_of_rfc_4180_section_2() {
        // Rules 1 to 7 of the section, with its own examples.
        assert_eq!(read("a,b\r\naaa,bbb\r\nzzz,yyy\r\n").unwrap(), json!([{"a": "aaa", "b": "bbb"}, {"a": "zzz", "b": "yyy"}]));
        assert_eq!(read("a,b\naaa,bbb").unwrap(), json!([{"a": "aaa", "b": "bbb"}]));
        assert_eq!(read("a,b,c\r\n\"aaa\",\"b\r\nbb\",\"ccc\"\r\n").unwrap()[0]["b"], "b\r\nbb");
        assert_eq!(read("a,b\r\n\"b\"\"bb\",\"x,y\"").unwrap(), json!([{"a": "b\"bb", "b": "x,y"}]));
        assert_eq!(read("a, b\r\n x ,y").unwrap(), json!([{"a": " x ", " b": "y"}]));
    }

    #[test]
    fn a_broken_file_names_its_line() {
        let why = |text: &str| read(text).unwrap_err().message;
        assert_eq!(why("a,b\n1,2\n3\n"), "line 3 has 1 values and the header names 2");
        assert_eq!(why("a\n\"x\ny"), "line 2 opens a quote that never closes");
        assert_eq!(why("a\n\"x\"y"), "line 2 has text after a closing quote");
        assert_eq!(why("a,a\n"), "the header names 'a' twice");
        let bad = Reader::new(&b"a\n\xff\n"[..], b',', true, &[]).unwrap().all();
        assert_eq!(bad.err().unwrap().message, "line 2 is not UTF-8 text");
    }

    #[test]
    fn a_header_may_open_with_a_byte_order_mark_and_blank_lines_are_not_rows() {
        assert_eq!(read("\u{feff}a\n\n1\n\n").unwrap(), json!([{"a": "1"}]));
        assert_eq!(read("").unwrap(), json!([]));
        assert_eq!(read(",b\n1,2").unwrap(), json!([{"column1": "1", "b": "2"}]));
    }

    #[test]
    fn columns_read_by_kind() {
        let kinds = [("n", "num"), ("ok", "bool"), ("note", "str?"), ("extra", "json?")];
        let rows = typed("n,ok,note,extra\n1.5,true,,\nx,FALSE,\"\",\"[1]\"\n", &kinds);
        assert_eq!(rows, json!([
            {"n": 1.5, "ok": true, "note": null, "extra": null},
            {"n": "x", "ok": false, "note": "", "extra": [1]},
        ]));
    }

    #[test]
    fn what_is_written_reads_back() {
        let row = |name: &str, note: Value, n: f64| record([("name", Value::str(name)), ("note", note), ("n", Value::Num(n))]);
        let rows = Value::list(vec![
            row("plain", Value::Missing, 1.0),
            row("a,\"b\"\nc", Value::str(""), 0.1),
            row(" é ", Value::nums(vec![1.0, 2.0]), -3.0),
        ]);
        let text = format_rows(&mut TestHost::new(), &[rows.clone(), Value::str(",")]).unwrap();
        let text = text.as_str().unwrap();
        assert!(text.starts_with("name,note,n\r\nplain,,1\r\n"), "{text}");
        let mut want = as_json(&rows);
        assert_eq!(typed(text, &[("n", "num"), ("note", "json?")])[2], want[2]);
        let back = typed(text, &[("n", "num"), ("note", "str?")]);
        want[2]["note"] = json!("[1,2]");
        assert_eq!(back, want);
    }

    #[test]
    fn a_file_streams_and_a_tsv_is_known_by_its_name() {
        let path = std::env::temp_dir().join(format!("monty-csv-{}.tsv", std::process::id()));
        let at = Value::str(path.to_string_lossy().into_owned());
        let host = &mut TestHost::new();
        let to = writer(host, &[at.clone(), Value::str("")]).unwrap();
        for n in 0..3 {
            add(host, &[to.clone(), record([("n", Value::Num(n.into())), ("t", Value::str("a\tb"))])]).unwrap();
        }
        assert!(add(host, &[to.clone(), record([("other", Value::Num(1.0))])]).is_err());
        assert_eq!(finish(host, &[to.clone()]).unwrap().as_num().unwrap(), 3.0);
        assert!(finish(host, &[to]).is_err());
        let kinds = record([("n", Value::str("num"))]);
        let from = open(host, &[at, kinds, Value::str(""), Value::Bool(true)]).unwrap();
        assert_eq!(as_json(&next(host, &[from.clone()]).unwrap()), json!({"n": 0, "t": "a\tb"}));
        next(host, &[from.clone()]).unwrap();
        next(host, &[from.clone()]).unwrap();
        assert!(matches!(next(host, &[from]).unwrap(), Value::Missing));
        std::fs::remove_file(path).unwrap();
    }
}
