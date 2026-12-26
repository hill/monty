//! A notebook's text. Every edit here splices the smallest span that changes,
//! so what a reader did not touch keeps its bytes.

use monty_syntax::cells::{self, is_marker, CellKind};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Edits = BTreeMap<usize, String>;

pub struct Document {
    pub source: String,
    pub cells: Vec<Cell>,
}

pub struct Cell {
    pub kind: CellKind,
    pub name: Option<String>,
    /// Whether a marker line opens it. Text above the first marker has none.
    pub marked: bool,
    /// As the editor shows it: code without the blank lines after it, and
    /// prose without its comment signs.
    pub text: String,
    /// Its own text in the file, byte for byte.
    pub source: String,
    pub start_line: u32,
    start: usize,
    end: usize,
}

pub enum Change {
    Rename(usize, Option<String>),
    /// After this cell, or above them all.
    Insert(Option<usize>, CellKind),
    Delete(usize),
    Convert(usize, CellKind),
}

pub fn revision(source: &str) -> String {
    hex(&Sha256::digest(source.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether Git left a merge unfinished in the text.
pub fn conflicted(source: &str) -> bool {
    let mark = |m: &str| source.lines().any(|l| l.strip_prefix(m).is_some_and(|r| r.is_empty() || r.starts_with(' ')));
    mark("<<<<<<<") && mark(">>>>>>>")
}

pub fn word(kind: CellKind) -> &'static str {
    match kind {
        CellKind::Code => "code",
        CellKind::Markdown => "markdown",
    }
}

impl Document {
    pub fn new(source: String) -> Document {
        let cells = cells::cells(&source)
            .into_iter()
            .map(|c| {
                let own = source[c.start..c.end].to_string();
                let text = match c.kind {
                    CellKind::Code => trimmed(&own).to_string(),
                    CellKind::Markdown => prose(&own),
                };
                Cell {
                    kind: c.kind,
                    name: c.name,
                    marked: c.start > 0,
                    text,
                    source: own,
                    start_line: c.start_line,
                    start: c.start,
                    end: c.end,
                }
            })
            .collect();
        Document { source, cells }
    }

    fn newline(&self) -> &'static str {
        if self.source.contains("\r\n") { "\r\n" } else { "\n" }
    }

    /// The source with these cells' text replaced.
    pub fn edited(&self, edits: &Edits) -> Result<String, String> {
        let mut out = self.source.clone();
        for (index, text) in edits.iter().rev() {
            let cell = self.cells.get(*index).ok_or("unknown cell")?;
            if trimmed(text) == trimmed(&cell.text) {
                continue;
            }
            if cell.kind == CellKind::Code && text.lines().any(is_marker) && Document::new(text.clone()).cells.len() > 1 {
                return Err("a line that starts with # %% opens a cell, so it cannot be inside one".into());
            }
            out.replace_range(cell.start..cell.end, &self.stored(cell.kind, text, tail(&cell.source)));
        }
        Ok(out)
    }

    /// Text as the file holds it, with the blank lines that follow it.
    fn stored(&self, kind: CellKind, text: &str, tail: &str) -> String {
        let newline = self.newline();
        let lines = trimmed(text).lines().map(|line| match kind {
            CellKind::Code => line.to_string(),
            CellKind::Markdown if line.is_empty() => "#".to_string(),
            CellKind::Markdown => format!("# {line}"),
        });
        let text = lines.collect::<Vec<_>>().join(newline);
        if text.is_empty() {
            return tail.to_string();
        }
        text + if tail.is_empty() { newline } else { tail }
    }

    /// The source after a change to the cells themselves, and the cell it put
    /// there.
    pub fn changed(&self, change: Change) -> Result<(String, Option<usize>), String> {
        let newline = self.newline();
        let mut parts: Vec<(CellKind, Option<String>, String, bool)> =
            self.cells.iter().map(|c| (c.kind, c.name.clone(), c.source.clone(), c.marked)).collect();
        let known = |i: usize| if i < self.cells.len() { Ok(i) } else { Err("unknown cell".to_string()) };
        let mut inserted = None;
        match change {
            Change::Rename(i, name) => {
                if !parts[known(i)?].3 {
                    return Err("the text before the first cell marker has no name to change".into());
                }
                if name.as_ref().is_some_and(|n| !is_marker(&format!("# %% {n}")) || n.contains(char::is_whitespace)) {
                    return Err("a cell name is letters, digits, dots, dashes and underscores".into());
                }
                parts[i].1 = name;
            }
            Change::Insert(after, kind) => {
                match after {
                    None if parts.first().is_some_and(|p| !p.3) => {
                        return Err("a cell cannot go above the text before the first marker".into());
                    }
                    None => {}
                    Some(i) => {
                        let above = &mut parts[known(i)?].2;
                        if !above.is_empty() && !above.ends_with('\n') {
                            above.push_str(newline);
                        }
                        // Cells stand a blank line apart, as the formatter has them.
                        if above.lines().last().is_some_and(|l| !l.trim().is_empty()) {
                            above.push_str(newline);
                        }
                    }
                }
                let at = after.map_or(0, |i| i + 1);
                parts.insert(at, (kind, None, newline.to_string(), true));
                inserted = Some(at);
            }
            Change::Delete(i) => {
                parts.remove(known(i)?);
            }
            Change::Convert(i, kind) => {
                let cell = &self.cells[known(i)?];
                if !cell.marked {
                    return Err("the text before the first cell marker keeps its kind".into());
                }
                if kind != cell.kind {
                    parts[i].0 = kind;
                    parts[i].2 = self.stored(kind, &cell.text, tail(&cell.source));
                }
            }
        }
        let mut out = String::new();
        for (kind, name, source, marked) in parts {
            if marked {
                out += "# %%";
                out += if kind == CellKind::Markdown { " [markdown]" } else { "" };
                if let Some(name) = name {
                    out += &format!(" {name}");
                }
                out += newline;
            }
            out += &source;
        }
        Ok((out, inserted))
    }
}

fn trimmed(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

/// The line ending of a cell's last line and the blank lines after it.
fn tail(source: &str) -> &str {
    &source[trimmed(source).len()..]
}

fn prose(source: &str) -> String {
    let line = |l: &str| l.strip_prefix("# ").or(l.strip_prefix('#')).unwrap_or(l).to_string();
    trimmed(&source.lines().map(line).collect::<Vec<_>>().join("\n")).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# %% [markdown] intro\n# # Title\n#\n# Words.\n\n# %% a\nlet x = 1\n\n\n# %%\nx + 1\n";

    fn edit(source: &str, index: usize, text: &str) -> String {
        Document::new(source.into()).edited(&Edits::from([(index, text.to_string())])).unwrap()
    }

    #[test]
    fn an_edit_leaves_every_other_byte() {
        assert_eq!(edit(FILE, 1, "let x = 2"), FILE.replace("x = 1", "x = 2"));
        assert_eq!(edit(FILE, 0, "# Title\n\nWord."), FILE.replace("Words.", "Word."));
        let windows = FILE.replace('\n', "\r\n");
        assert_eq!(edit(&windows, 1, "let x = 2\nlet y = 3"), windows.replace("x = 1", "x = 2\r\nlet y = 3"));
        assert_eq!(edit(FILE, 1, "let x = 1\n"), FILE);
    }

    #[test]
    fn a_marker_cannot_be_typed_into_a_cell() {
        let document = Document::new(FILE.into());
        assert!(document.edited(&Edits::from([(1, "let x = 1\n# %% b\nlet y = 2".into())])).is_err());
        assert!(document.edited(&Edits::from([(9, "1".into())])).is_err());
    }

    #[test]
    fn cells_come_and_go() {
        let document = Document::new(FILE.into());
        let to = |c| document.changed(c).unwrap().0;
        assert_eq!(to(Change::Rename(2, Some("b".into()))), FILE.replace("# %%\nx", "# %% b\nx"));
        assert_eq!(to(Change::Rename(1, None)), FILE.replace("%% a", "%%"));
        assert_eq!(to(Change::Delete(1)), FILE.replace("# %% a\nlet x = 1\n\n\n", ""));
        assert_eq!(to(Change::Insert(Some(2), CellKind::Code)), format!("{FILE}\n# %%\n\n"));
        assert_eq!(to(Change::Insert(Some(1), CellKind::Code)), FILE.replace("\n\n\n# %%\nx", "\n\n\n# %%\n\n# %%\nx"));
        assert!(document.changed(Change::Rename(1, Some("a b".into()))).is_err());
        assert!(document.changed(Change::Delete(3)).is_err());
        let plain = Document::new("let x = 1\n# %%\nx\n".into());
        assert!(plain.changed(Change::Insert(None, CellKind::Code)).is_err());
        assert!(plain.changed(Change::Rename(0, None)).is_err());
    }

    #[test]
    fn a_cell_that_changes_kind_and_back_is_as_it_was() {
        let prose = Document::new(FILE.into()).changed(Change::Convert(1, CellKind::Markdown)).unwrap().0;
        assert_eq!(prose, FILE.replace("# %% a\nlet", "# %% [markdown] a\n# let"));
        assert_eq!(Document::new(prose).changed(Change::Convert(1, CellKind::Code)).unwrap().0, FILE);
    }

    #[test]
    fn a_merge_left_half_done_is_noticed() {
        assert!(conflicted("a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> other\n"));
        assert!(!conflicted("# Title\n# =======\n=======\n"));
    }
}
