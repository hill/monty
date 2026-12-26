//! Source as an editor sees it. A program is one document, or the code cells
//! of a notebook joined together, and every position in it can be said three
//! ways: an offset in characters, the checker's line and column from 1, and
//! an editor's line and UTF-16 column from 0.

use serde_json::{json, Value};
use monty_syntax::lexer::{opens_raw, raw_end};
use std::collections::HashMap;
use std::path::PathBuf;

pub struct Span {
    pub uri: String,
    /// The first line, counting from 0, and how many follow.
    pub start: usize,
    pub lines: usize,
}

pub struct Program {
    /// The document or notebook this came from.
    pub uri: String,
    pub path: Option<PathBuf>,
    pub source: String,
    pub chars: Vec<char>,
    /// Where each line starts.
    lines: Vec<usize>,
    pub spans: Vec<Span>,
}

impl Program {
    pub fn new(uri: &str, path: Option<PathBuf>, source: String, spans: Vec<Span>) -> Self {
        let chars: Vec<char> = source.chars().collect();
        let mut lines = vec![0];
        lines.extend(chars.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i + 1));
        Program { uri: uri.to_string(), path, source, chars, lines, spans }
    }

    pub fn document(uri: &str, path: Option<PathBuf>, source: String) -> Self {
        let lines = source.split('\n').count();
        Self::new(uri, path, source, vec![Span { uri: uri.to_string(), start: 0, lines }])
    }

    pub fn notebook(uri: &str, path: Option<PathBuf>, cells: &[(String, String)]) -> Self {
        let (mut source, mut spans, mut line) = (String::new(), Vec::new(), 0);
        for (cell, text) in cells {
            source += text;
            source.push('\n');
            let lines = text.matches('\n').count() + 1;
            spans.push(Span { uri: cell.clone(), start: line, lines });
            line += lines;
        }
        Self::new(uri, path, source, spans)
    }

    /// The same document with other text, for asking what a repair of it means.
    pub fn with(&self, source: String) -> Self {
        Self::document(&self.uri, self.path.clone(), source)
    }

    fn line_end(&self, line: usize) -> usize {
        self.lines.get(line + 1).map_or(self.chars.len(), |next| next - 1)
    }

    /// The offset of an editor's position. One past the end of a line means
    /// its end, as the protocol asks.
    pub fn offset(&self, uri: &str, position: &Value) -> Option<usize> {
        let line = position["line"].as_u64()? as usize;
        let wanted = position["character"].as_u64()? as usize;
        let span = self.spans.iter().find(|s| s.uri == uri)?;
        if line >= span.lines {
            return Some(self.line_end(span.start + span.lines.saturating_sub(1)));
        }
        let line = span.start + line;
        let (mut at, mut units) = (*self.lines.get(line)?, 0);
        while at < self.line_end(line) && units < wanted {
            units += self.chars[at].len_utf16();
            at += 1;
        }
        Some(at)
    }

    /// The offset of the checker's line and column.
    pub fn at(&self, line: u32, col: u32) -> usize {
        let line = (line.max(1) as usize - 1).min(self.lines.len() - 1);
        (self.lines[line] + col.max(1) as usize - 1).min(self.line_end(line))
    }

    /// The checker's line and column of an offset.
    pub fn place(&self, offset: usize) -> (u32, u32) {
        let line = self.lines.partition_point(|start| *start <= offset) - 1;
        (line as u32 + 1, (offset - self.lines[line]) as u32 + 1)
    }

    /// The document an offset falls in, and the editor's position there.
    pub fn locate(&self, offset: usize) -> (&str, Value) {
        let offset = offset.min(self.chars.len());
        let line = self.lines.partition_point(|start| *start <= offset) - 1;
        let character: usize = self.chars[self.lines[line]..offset].iter().map(|c| c.len_utf16()).sum();
        let span = self.spans.iter().rev().find(|s| s.start <= line);
        let (uri, start) = span.map_or((self.uri.as_str(), 0), |s| (s.uri.as_str(), s.start));
        (uri, json!({"line": line - start, "character": character}))
    }

    pub fn range(&self, start: usize, end: usize) -> (&str, Value) {
        let (uri, from) = self.locate(start);
        (uri, json!({"start": from, "end": self.locate(end.max(start)).1}))
    }

    /// The line a mistake with no column is on. One at the end of the file is
    /// shown on the last line that has anything in it.
    pub fn line_of_mistake(&self, line: u32) -> (usize, usize) {
        let lines = (1..=line).rev().map(|l| self.whole_line(l));
        lines.into_iter().find(|(start, end)| start < end).unwrap_or((0, 0))
    }

    /// The whole of the line the checker means, without its indent.
    pub fn whole_line(&self, line: u32) -> (usize, usize) {
        let start = self.at(line, 1);
        let end = self.line_end(self.place(start).0 as usize - 1);
        let indent = self.chars[start..end].iter().take_while(|c| c.is_whitespace()).count();
        (start + indent, end)
    }

    pub fn text(&self, start: usize, end: usize) -> String {
        self.chars[start.min(end)..end].iter().collect()
    }

    /// The word an offset touches, with its bounds.
    pub fn word(&self, offset: usize) -> Option<(usize, usize, String)> {
        let start = word_start(&self.chars, offset);
        let end = offset + self.chars[offset..].iter().take_while(|c| is_word(**c)).count();
        let text = self.text(start, end);
        text.starts_with(|c: char| !c.is_ascii_digit()).then_some((start, end, text))
    }

    /// Whether the word at `start` follows a dot, and where that dot is. For a
    /// `?.` that is the question mark.
    pub fn dot_before(&self, start: usize) -> Option<usize> {
        let at = self.chars[..start].iter().rposition(|c| !c.is_whitespace())?;
        let range = at > 0 && self.chars[at - 1] == '.';
        let maybe = at > 0 && self.chars[at - 1] == '?';
        (self.chars[at] == '.' && !range).then_some(if maybe { at - 1 } else { at })
    }

    /// The first character after `end` that is not a space.
    pub fn next(&self, end: usize) -> Option<char> {
        self.chars[end..].iter().copied().find(|c| *c != ' ')
    }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn word_start(chars: &[char], offset: usize) -> usize {
    offset - chars[..offset].iter().rev().take_while(|c| is_word(**c)).count()
}

/// How an unfinished program stands at an offset: what is open there, and
/// which bracket each closed one belongs to. The lexer will not do, since it
/// refuses a string that has not ended.
#[derive(Default)]
pub struct Reading {
    /// Each open bracket, quote and `${`, outermost first. `RAW` stands for
    /// the three quotes of a raw string.
    pub open: Vec<(char, usize)>,
    pub pairs: HashMap<usize, usize>,
    pub in_comment: bool,
}

pub const RAW: char = 'r';

pub fn read(chars: &[char]) -> Reading {
    let mut r = Reading::default();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if r.open.last().is_some_and(|(open, _)| *open == '"') {
            match c {
                '\\' => i += 1,
                '$' if chars.get(i + 1) == Some(&'{') => {
                    r.open.push(('$', i));
                    i += 1;
                }
                '"' => close(&mut r, i),
                _ => {}
            }
            i += 1;
            continue;
        }
        if opens_raw(chars, i) {
            r.open.push((RAW, i));
            let Some(end) = raw_end(chars, i) else { return r };
            i = end;
            close(&mut r, end - 1);
            continue;
        }
        match c {
            '"' | '(' | '[' | '{' => r.open.push((c, i)),
            ')' | ']' | '}' => close(&mut r, i),
            '#' => {
                let rest = chars[i..].iter().position(|c| *c == '\n');
                r.in_comment = rest.is_none();
                i += rest.unwrap_or(chars.len() - i);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    r
}

fn close(r: &mut Reading, at: usize) {
    if let Some((_, open)) = r.open.pop() {
        r.pairs.insert(at, open);
    }
}

impl Reading {
    pub fn in_string(&self) -> bool {
        self.open.last().is_some_and(|(c, _)| matches!(*c, '"' | RAW))
    }

    /// Closes the innermost `count` of what is open.
    pub fn closers(&self, count: usize) -> String {
        let closer = |c: char| match c {
            '(' => ")",
            '[' => "]",
            '"' => "\"",
            RAW => "\"\"\"",
            _ => "}",
        };
        self.open.iter().rev().take(count).map(|(c, _)| closer(*c)).collect()
    }

    /// Where the expression that ends at `end` starts. It reads names, dots,
    /// calls, subscripts and literals, which is what can stand before a dot
    /// without brackets of its own. A pipe can too, and `pipes` says whether
    /// to read on past one.
    pub fn expression(&self, chars: &[char], end: usize, pipes: bool) -> Option<usize> {
        let back = |at: usize| chars[..at].iter().rposition(|c| !c.is_whitespace()).map(|i| i + 1);
        let mut at = back(end)?;
        loop {
            let last = chars[at - 1];
            if is_word(last) {
                at = word_start(chars, at);
            } else if matches!(last, ')' | ']' | '}' | '"') {
                at = *self.pairs.get(&(at - 1))?;
                // Brackets right after something are a call or a subscript.
                let joined = at > 0 && (is_word(chars[at - 1]) || matches!(chars[at - 1], ')' | ']'));
                if matches!(last, ')' | ']') && joined && !after_keyword(chars, at) {
                    continue;
                }
            } else {
                return None;
            }
            let Some(before) = back(at) else { return Some(at) };
            if chars[before - 1] == '.' && before > 1 && chars[before - 2] != '.' {
                let maybe = chars[before - 2] == '?';
                at = back(if maybe { before - 2 } else { before - 1 })?;
            } else if pipes && chars[..before].ends_with(&['|', '>']) {
                at = back(before - 2)?;
            } else {
                return Some(at);
            }
        }
    }
}

/// Whether a bracket at `at` follows a word such as `in` or `return`, which
/// it then has nothing to do with.
fn after_keyword(chars: &[char], at: usize) -> bool {
    let word: String = chars[word_start(chars, at)..at].iter().collect();
    monty_syntax::lexer::KEYWORDS.contains(&word.as_str())
}

#[test]
fn a_raw_string_is_one_thing_to_an_unfinished_program() {
    let reading = |src: &str| read(&src.chars().collect::<Vec<_>>());
    let open = reading("f(\"\"\"{\"a\": \"");
    assert!(open.in_string());
    assert_eq!(open.closers(2), "\"\"\")");
    let src: Vec<char> = "g(\"\"\"a (\"b\" # \"\"\"".chars().collect();
    let closed = read(&src);
    assert!(!closed.in_string() && !closed.in_comment);
    assert_eq!(closed.expression(&src, src.len(), false), Some(2));
}
