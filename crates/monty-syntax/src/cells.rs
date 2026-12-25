//! Notebook cells, which are marker comments in an ordinary source file.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Code,
    Markdown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub kind: CellKind,
    pub name: Option<String>,
    /// The line its text starts on, counted from 1.
    pub start_line: u32,
    /// Byte offsets of its text, without the marker line.
    pub start: usize,
    pub end: usize,
}

/// `# %%`, then an optional `[markdown]`, then an optional name.
fn marker(line: &str) -> Option<(CellKind, Option<String>)> {
    let mut rest = line.strip_prefix('#')?.trim_start().strip_prefix("%%")?;
    let mut kind = CellKind::Code;
    if let Some(after) = spaced(rest).and_then(|r| r.strip_prefix("[markdown]")) {
        kind = CellKind::Markdown;
        rest = after;
    }
    if rest.trim().is_empty() {
        return Some((kind, None));
    }
    let name = spaced(rest)?.trim_end();
    let word = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
    (name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(word))
        .then(|| (kind, Some(name.to_string())))
}

/// Whether a line reads as the start of a cell.
pub fn is_marker(line: &str) -> bool {
    marker(line).is_some()
}

/// What follows at least one space, or None.
fn spaced(text: &str) -> Option<&str> {
    let rest = text.trim_start();
    (rest.len() < text.len()).then_some(rest)
}

/// Splits a file into cells. A file with no marker is one code cell. A
/// marker inside a string that spans lines is text, so strings are tracked.
pub fn cells(src: &str) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::new();
    let (mut in_string, mut offset) = (false, 0);
    for (index, line) in src.split_inclusive('\n').enumerate() {
        let next = offset + line.len();
        let found = if in_string { None } else { marker(line.trim_end_matches(['\r', '\n'])) };
        if let Some((kind, name)) = found {
            match out.last_mut() {
                Some(last) => last.end = offset,
                None if !src[..offset].trim().is_empty() => {
                    out.push(Cell { kind: CellKind::Code, name: None, start_line: 1, start: 0, end: offset })
                }
                None => {}
            }
            out.push(Cell { kind, name, start_line: index as u32 + 2, start: next, end: src.len() });
        }
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if in_string => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                '#' if !in_string => break,
                _ => {}
            }
        }
        offset = next;
    }
    if out.is_empty() {
        out.push(Cell { kind: CellKind::Code, name: None, start_line: 1, start: 0, end: src.len() });
    }
    out
}
