//! A raw-mode multi-line editor, so the REPL can colour an entry while it is
//! being typed.
//!
//! Three parts. `Decoder` turns bytes into keys, `Editor` turns keys into
//! buffer state, and `Editor::render` turns that into an escape string. Only
//! `read_entry` touches a terminal.

use std::collections::VecDeque;
use std::io::{self, Write};

const INDENT: usize = 2;
/// The space an entry sits in from the left, so a result at column 0 reads
/// differently from what was typed.
const MARGIN: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Newline,
    Tab,
    Backtab,
    Backspace,
    Delete,
    Eof,
    Interrupt,
    Clear,
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    KillLine,
    KillStart,
    KillWord,
}

fn control(byte: u8) -> Option<Key> {
    Some(match byte {
        0x01 => Key::Home,
        0x02 => Key::Left,
        0x03 => Key::Interrupt,
        0x04 => Key::Eof,
        0x05 => Key::End,
        0x06 => Key::Right,
        0x08 | 0x7f => Key::Backspace,
        0x09 => Key::Tab,
        0x0a => Key::Newline,
        0x0b => Key::KillLine,
        0x0c => Key::Clear,
        0x0d => Key::Enter,
        0x0e => Key::Down,
        0x10 => Key::Up,
        0x15 => Key::KillStart,
        0x17 => Key::KillWord,
        _ => return None,
    })
}

fn escape(sequence: &[u8]) -> Option<Key> {
    Some(match sequence {
        b"[A" | b"OA" => Key::Up,
        b"[B" | b"OB" => Key::Down,
        b"[C" | b"OC" => Key::Right,
        b"[D" | b"OD" => Key::Left,
        b"[H" | b"OH" | b"[1~" | b"[7~" => Key::Home,
        b"[F" | b"OF" | b"[4~" | b"[8~" => Key::End,
        b"[3~" => Key::Delete,
        b"[Z" => Key::Backtab,
        b"[1;3D" | b"[1;5D" => Key::WordLeft,
        b"[1;3C" | b"[1;5C" => Key::WordRight,
        // Shift and ctrl with enter only reach a program under the kitty
        // keyboard protocol or xterm's modifyOtherKeys. Terminal.app sends
        // nothing for either, so alt-enter and ctrl-j mean the same.
        b"[13;2u" | b"[13;5u" | b"[27;2;13~" | b"[27;5;13~" => Key::Newline,
        _ => return None,
    })
}

/// Bytes to keys. Holds back a partial escape sequence or a split character
/// until the rest arrives, and queues whole keys, so a paste survives the
/// entry it was pasted into.
#[derive(Default)]
pub struct Decoder {
    bytes: Vec<u8>,
    keys: VecDeque<Key>,
}

impl Decoder {
    pub fn feed(&mut self, data: &[u8]) {
        self.bytes.extend_from_slice(data);
        let mut at = 0;
        while let Some((key, taken)) = decode(&self.bytes[at..]) {
            self.keys.extend(key);
            at += taken;
        }
        self.bytes.drain(..at);
    }

    pub fn next(&mut self) -> Option<Key> {
        self.keys.pop_front()
    }
}

/// The first key in `b` and the bytes it took, or None when it is not all
/// here yet. A sequence nothing is bound to is taken and gives no key.
fn decode(b: &[u8]) -> Option<(Option<Key>, usize)> {
    let first = *b.first()?;
    if first == 0x1b {
        return match *b.get(1)? {
            b'O' => Some((escape(b.get(1..3)?), 3)),
            b'[' => {
                let end = 2 + b[2..].iter().position(|c| (0x40..=0x7e).contains(c))?;
                Some((escape(&b[1..=end]), end + 1))
            }
            b'\r' | b'\n' => Some((Some(Key::Newline), 2)),
            0x7f => Some((Some(Key::KillWord), 2)),
            b'b' => Some((Some(Key::WordLeft), 2)),
            b'f' => Some((Some(Key::WordRight), 2)),
            _ => Some((None, 2)),
        };
    }
    if first < 0x20 || first == 0x7f {
        return Some((control(first), 1));
    }
    let width = match first {
        0..=0x7f => 1,
        0xf0.. => 4,
        0xe0.. => 3,
        _ => 2,
    };
    let text = std::str::from_utf8(b.get(..width)?);
    Some(match text {
        Ok(t) => (t.chars().next().map(Key::Char), width),
        Err(_) => (None, 1),
    })
}

/// A coloured run over the plain text of a line, in characters. The editor
/// needs offsets rather than painted text, because a wrap can fall inside a
/// token and escape codes would throw off the width.
pub type Span = (usize, usize, &'static str);

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Submit,
    Eof,
    Interrupt,
}

/// The words that could end the one being typed.
type Complete<'a> = Box<dyn Fn(&str, &str) -> Vec<String> + 'a>;

/// The buffer and the cursor. Nothing here reads or writes a terminal.
pub struct Editor<'a> {
    /// Whether enter submits. False means the entry is unfinished, and enter
    /// opens a line instead.
    pub accept: Box<dyn Fn(&str) -> bool + 'a>,
    /// Candidates for a word, given the line up to the cursor.
    pub complete: Complete<'a>,
    pub spans: fn(&str) -> Vec<Span>,
    pub history: Vec<String>,
    /// Candidates an ambiguous tab could not narrow, for the caller to print.
    pub listing: Option<Vec<String>>,
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    recalled: Option<usize>,
    draft: String,
}

impl Default for Editor<'_> {
    fn default() -> Self {
        Editor {
            accept: Box::new(|_| true),
            complete: Box::new(|_, _| Vec::new()),
            spans: |_| Vec::new(),
            history: Vec::new(),
            listing: None,
            lines: vec![Vec::new()],
            row: 0,
            col: 0,
            recalled: None,
            draft: String::new(),
        }
    }
}

impl Editor<'_> {
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn load(&mut self, text: &str) {
        self.lines = text.split('\n').map(|l| l.chars().collect()).collect();
        self.row = self.lines.len() - 1;
        self.col = self.lines[self.row].len();
    }

    pub fn reset(&mut self) {
        self.load("");
        self.recalled = None;
        self.draft.clear();
        self.listing = None;
    }

    fn line(&mut self) -> &mut Vec<char> {
        &mut self.lines[self.row]
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        self.listing = None;
        let (col, len) = (self.col, self.line().len());
        match key {
            Key::Char(c) => self.insert(c),
            Key::Enter if (self.accept)(&self.text()) => return Some(Action::Submit),
            Key::Enter | Key::Newline => self.newline(),
            Key::Tab => self.tab(),
            Key::Backtab => self.dedent(),
            Key::Backspace => self.backspace(),
            Key::Eof if self.lines.len() == 1 && len == 0 => return Some(Action::Eof),
            Key::Delete | Key::Eof => self.delete(),
            Key::Interrupt => return Some(Action::Interrupt),
            Key::Clear => {}
            Key::Left => match col.checked_sub(1) {
                Some(col) => self.col = col,
                None if self.row > 0 => {
                    self.row -= 1;
                    self.col = self.line().len();
                }
                None => {}
            },
            Key::Right if col < len => self.col += 1,
            Key::Right => {
                if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                }
            }
            Key::Up if self.row > 0 => self.go_to(self.row - 1),
            Key::Up => self.recall_older(),
            Key::Down if self.row + 1 < self.lines.len() => self.go_to(self.row + 1),
            Key::Down => self.recall_newer(),
            Key::WordLeft => self.col = word_start(self.line(), col),
            Key::WordRight => self.col = word_end(self.line(), col),
            Key::Home => self.col = 0,
            Key::End => self.col = len,
            Key::KillLine => self.line().truncate(col),
            Key::KillStart => {
                self.line().drain(..col);
                self.col = 0;
            }
            Key::KillWord => {
                let start = word_start(self.line(), col);
                self.line().drain(start..col);
                self.col = start;
            }
        }
        None
    }

    fn go_to(&mut self, row: usize) {
        self.row = row;
        self.col = self.col.min(self.lines[row].len());
    }

    /// Whether only whitespace sits between the margin and the cursor.
    fn in_indent(&self) -> bool {
        self.lines[self.row][..self.col].iter().all(|c| c.is_whitespace())
    }

    fn insert(&mut self, c: char) {
        if ")]}".contains(c) && self.col > 0 && self.in_indent() {
            self.dedent();
        }
        let col = self.col;
        self.line().insert(col, c);
        self.col += 1;
    }

    fn newline(&mut self) {
        let col = self.col;
        let rest = self.line().split_off(col);
        let head = &self.lines[self.row];
        let mut next: Vec<char> = head.iter().copied().take_while(|c| c.is_whitespace()).collect();
        if head.iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| "([{".contains(*c)) {
            next.extend([' '; INDENT]);
        }
        self.col = next.len();
        next.extend(rest);
        self.row += 1;
        self.lines.insert(self.row, next);
    }

    fn backspace(&mut self) {
        let col = self.col;
        if col > 0 {
            // Over indentation it removes a whole level, so a tab and a
            // backspace undo each other.
            let back = if self.in_indent() { level(col) } else { 1 };
            self.line().drain(col - back..col);
            self.col -= back;
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.line().len();
            self.line().extend(line);
        }
    }

    fn delete(&mut self) {
        let col = self.col;
        if col < self.line().len() {
            self.line().remove(col);
        } else if self.row + 1 < self.lines.len() {
            let below = self.lines.remove(self.row + 1);
            self.line().extend(below);
        }
    }

    fn dedent(&mut self) {
        let lead = self.line().iter().take_while(|c| c.is_whitespace()).count();
        if lead > 0 {
            let back = level(lead);
            self.line().drain(..back);
            self.col = self.col.saturating_sub(back);
        }
    }

    fn tab(&mut self) {
        if self.in_indent() {
            for _ in 0..INDENT - self.col % INDENT {
                let col = self.col;
                self.line().insert(col, ' ');
                self.col += 1;
            }
            return;
        }
        let col = self.col;
        let prefix: String = self.line()[..col].iter().collect();
        let word: String = {
            let tail: Vec<char> = prefix.chars().rev().take_while(|c| !DELIMITERS.contains(*c)).collect();
            tail.into_iter().rev().collect()
        };
        let candidates = (self.complete)(&word, &prefix);
        let shared: Vec<char> = shared_prefix(&candidates).chars().collect();
        let typed = word.chars().count();
        if shared.len() > typed {
            let start = col - typed;
            self.col = start + shared.len();
            self.line().splice(start..col, shared);
        } else if candidates.len() > 1 {
            self.listing = Some(candidates);
        }
    }

    fn recall_older(&mut self) {
        let index = match self.recalled {
            Some(0) => return,
            Some(i) => i - 1,
            None if self.history.is_empty() => return,
            None => {
                self.draft = self.text();
                self.history.len() - 1
            }
        };
        self.recalled = Some(index);
        let entry = self.history[index].clone();
        self.load(&entry);
    }

    fn recall_newer(&mut self) {
        let Some(index) = self.recalled.map(|i| i + 1) else { return };
        let entry = self.history.get(index).cloned();
        self.recalled = entry.is_some().then_some(index);
        let text = entry.unwrap_or_else(|| self.draft.clone());
        self.load(&text);
    }

    /// Display rows as line, start and end. The editor wraps rather than the
    /// terminal, so no row reaches the last column and the count stays exact.
    fn wrap(&self, width: usize) -> Vec<(usize, usize, usize)> {
        let inner = width.saturating_sub(MARGIN + 1).max(1);
        let mut rows = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            let mut start = 0;
            loop {
                let end = line.len().min(start + inner);
                rows.push((i, start, end));
                if end >= line.len() {
                    break;
                }
                start = end;
            }
        }
        rows
    }

    fn cursor(&self, rows: &[(usize, usize, usize)]) -> (usize, usize) {
        let at = rows.iter().rposition(|(i, start, end)| *i == self.row && (*start..=*end).contains(&self.col));
        at.map_or((rows.len() - 1, MARGIN), |n| (n, MARGIN + self.col - rows[n].1))
    }

    /// The escape string that redraws the entry, and the row the cursor ends
    /// on. `above` is how far the cursor sits below the top of the last
    /// drawing.
    pub fn render(&self, width: usize, above: usize) -> (String, usize) {
        let rows = self.wrap(width);
        let (row, col) = self.cursor(&rows);
        let mut out = up(above) + "\r\x1b[J";
        for (n, (line, start, end)) in rows.iter().enumerate() {
            if n > 0 {
                out += "\r\n";
            }
            out += &" ".repeat(MARGIN);
            out += &self.paint(&self.lines[*line], *start, *end);
        }
        out += &up(rows.len() - 1 - row);
        out += &format!("\r\x1b[{col}C");
        (out, row)
    }

    fn paint(&self, line: &[char], start: usize, end: usize) -> String {
        let text = |a: usize, b: usize| line[a..b].iter().collect::<String>();
        let (mut out, mut at) = (String::new(), start);
        for (from, to, colour) in (self.spans)(&text(0, line.len())) {
            let (from, to) = (from.max(at), to.min(end));
            if from < to {
                out += &format!("{}{colour}{}\x1b[0m", text(at, from), text(from, to));
                at = to;
            }
        }
        out + &text(at, end)
    }
}

const DELIMITERS: &str = " \t\n()[]{},:+-*/%<>=~@|&?.\"";

fn up(rows: usize) -> String {
    if rows > 0 { format!("\x1b[{rows}A") } else { String::new() }
}

/// The spaces in one step back from a column, which always lands on a
/// multiple of the indent.
fn level(col: usize) -> usize {
    match col % INDENT {
        0 => INDENT,
        odd => odd,
    }
}

fn word_start(line: &[char], col: usize) -> usize {
    let end = line[..col].iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
    line[..end].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1)
}

fn word_end(line: &[char], col: usize) -> usize {
    let start = col + line[col..].iter().take_while(|c| c.is_whitespace()).count();
    start + line[start..].iter().take_while(|c| !c.is_whitespace()).count()
}

fn shared_prefix(names: &[String]) -> &str {
    let Some(first) = names.first() else { return "" };
    let mut end = first.len();
    for name in &names[1..] {
        let same = first.char_indices().zip(name.chars()).find(|((_, a), b)| a != b).map(|((i, _), _)| i);
        end = end.min(same.unwrap_or_else(|| first.len().min(name.len())));
    }
    &first[..end]
}

fn columns(names: &[String], width: usize) -> String {
    let step = names.iter().map(|n| n.chars().count()).max().unwrap_or(0) + 2;
    let per_row = (width.saturating_sub(1) / step).max(1);
    let row = |names: &[String]| {
        let cells: String = names.iter().map(|n| format!("{n:<step$}")).collect();
        cells.trim_end().to_string() + "\n"
    };
    names.chunks(per_row).map(row).collect()
}

/// The terminal's width. `COLUMNS` wins, as it does for other programs.
pub fn width() -> usize {
    if let Some(n) = std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).filter(|n| *n > 0) {
        return n;
    }
    // Safety: the kernel fills in a struct this frame owns.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        (libc::ioctl(1, libc::TIOCGWINSZ, &mut size) == 0).then_some(size.ws_col as usize)
    };
    size.filter(|n| *n > 0).unwrap_or(80)
}

/// Raw mode for as long as it lives, so an early return or a panic still
/// gives the terminal back as it was.
struct Raw(libc::termios);

impl Raw {
    fn enter() -> io::Result<Raw> {
        // Safety: both calls only touch the struct they are given.
        unsafe {
            let mut saved: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut saved) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut raw = saved;
            libc::cfmakeraw(&mut raw);
            // Draining rather than flushing keeps what was typed while the
            // last entry ran.
            if libc::tcsetattr(0, libc::TCSADRAIN, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Raw(saved))
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // Safety: the struct came from tcgetattr on the same terminal.
        unsafe {
            libc::tcsetattr(0, libc::TCSADRAIN, &self.0);
        }
    }
}

/// Bytes from standard input, empty at its end. Unlike the standard
/// library's reader this gives an interrupted read back as an error.
pub fn read_stdin(buffer: &mut [u8]) -> io::Result<usize> {
    // Safety: the pointer and the length describe the caller's buffer.
    let n = unsafe { libc::read(0, buffer.as_mut_ptr().cast(), buffer.len()) };
    if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
}

/// Edits one entry. `header` is drawn again when the screen is cleared.
pub fn read_entry(editor: &mut Editor, decoder: &mut Decoder, header: &str) -> io::Result<Action> {
    let _raw = Raw::enter()?;
    let mut out = io::stdout().lock();
    let mut above = 0;
    let mut buffer = [0; 4096];
    let draw = |editor: &Editor, above: usize, out: &mut io::StdoutLock| -> io::Result<usize> {
        let (frame, row) = editor.render(width(), above);
        out.write_all(frame.as_bytes())?;
        out.flush()?;
        Ok(row)
    };
    above = draw(editor, above, &mut out)?;
    loop {
        let Some(key) = decoder.next() else {
            match read_stdin(&mut buffer) {
                Ok(0) => return Ok(Action::Eof),
                Ok(n) => decoder.feed(&buffer[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
            continue;
        };
        if key == Key::Clear {
            write!(out, "\x1b[2J\x1b[H{}", header.replace('\n', "\r\n"))?;
            above = 0;
        }
        if let Some(action) = editor.key(key) {
            // A paste holds the redraw back, so the last frame can still be
            // owed here.
            draw(editor, above, &mut out)?;
            park(editor, &mut out)?;
            return Ok(action);
        }
        if let Some(names) = &editor.listing {
            park(editor, &mut out)?;
            out.write_all(columns(names, width()).replace('\n', "\r\n").as_bytes())?;
            above = 0;
        }
        if decoder.keys.is_empty() {
            above = draw(editor, above, &mut out)?;
        }
    }
}

/// Moves the cursor from wherever it sits to a fresh line below the entry.
fn park(editor: &Editor, out: &mut impl Write) -> io::Result<()> {
    let rows = editor.wrap(width());
    let below = rows.len() - 1 - editor.cursor(&rows).0;
    if below > 0 {
        write!(out, "\x1b[{below}B")?;
    }
    out.write_all(b"\r\n")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Key::*;

    fn keys(chunks: &[&[u8]]) -> Vec<Key> {
        let mut d = Decoder::default();
        chunks.iter().for_each(|c| d.feed(c));
        d.keys.into()
    }

    fn editor(text: &str) -> Editor<'static> {
        let mut e = Editor::default();
        e.load(text);
        e
    }

    fn at(text: &str, row: usize, col: usize) -> Editor<'static> {
        let mut e = editor(text);
        (e.row, e.col) = (row, col);
        e
    }

    fn completing(text: &str, names: &'static [&'static str]) -> Editor<'static> {
        let mut e = editor(text);
        e.complete = Box::new(move |_, _| names.iter().map(|n| n.to_string()).collect());
        e
    }

    fn press(e: &mut Editor, keys: &[Key]) {
        keys.iter().for_each(|k| assert_eq!(e.key(*k), None));
    }

    #[test]
    fn bytes_become_keys() {
        assert_eq!(keys(&[b"ab\r\t\x7f"]), [Char('a'), Char('b'), Enter, Tab, Backspace]);
        assert_eq!(keys(&[b"\x03\x04\x0c"]), [Interrupt, Eof, Clear]);
        assert_eq!(keys(&[b"\x01\x05\x0b\x15\x17"]), [Home, End, KillLine, KillStart, KillWord]);
        assert_eq!(keys(&[b"\x1b[A\x1b[B\x1b[C\x1b[D"]), [Up, Down, Right, Left]);
        assert_eq!(keys(&[b"\x1b[3~\x1b[Z\x1b[1;3D\x1b[1;5C"]), [Delete, Backtab, WordLeft, WordRight]);
        assert_eq!(keys(&["é€𝄞".as_bytes()]), [Char('é'), Char('€'), Char('𝄞')]);
    }

    #[test]
    fn every_binding_that_opens_a_line() {
        for sequence in ["\n", "\x1b\r", "\x1b\n", "\x1b[13;2u", "\x1b[13;5u", "\x1b[27;2;13~"] {
            assert_eq!(keys(&[sequence.as_bytes()]), [Newline]);
        }
    }

    #[test]
    fn a_key_split_across_reads_waits_for_the_rest() {
        assert_eq!(keys(&[b"\x1b", b"["]), []);
        assert_eq!(keys(&[b"\x1b", b"[", b"A"]), [Up]);
        assert_eq!(keys(&[b"\x1bO", b"A"]), [Up]);
        assert_eq!(keys(&[b"\xe2\x82"]), []);
        assert_eq!(keys(&[b"\xe2\x82", b"\xac"]), [Char('€')]);
    }

    #[test]
    fn what_nothing_is_bound_to_is_dropped_whole() {
        assert_eq!(keys(&[b"\x1b[200~x"]), [Char('x')]);
        assert_eq!(keys(&[b"\x1bqx"]), [Char('x')]);
        assert_eq!(keys(&[b"\x07x"]), [Char('x')]);
        assert_eq!(keys(&[b"\xc3("]), [Char('(')]);
    }

    #[test]
    fn enter_submits_a_finished_entry_and_opens_a_line_otherwise() {
        assert_eq!(editor("let x = 1").key(Enter), Some(Action::Submit));
        let mut open = editor("type R = {");
        open.accept = Box::new(|_| false);
        press(&mut open, &[Enter]);
        assert_eq!(open.text(), "type R = {\n  ");
        let mut done = editor("let x = 1");
        press(&mut done, &[Newline]);
        assert_eq!(done.text(), "let x = 1\n");
    }

    #[test]
    fn a_new_line_copies_the_indent_and_deepens_after_an_opener() {
        let mut e = editor("  let xs = [");
        press(&mut e, &[Newline]);
        assert_eq!(e.text(), "  let xs = [\n    ");
        press(&mut e, &[Newline]);
        assert_eq!(e.text(), "  let xs = [\n    \n    ");
    }

    #[test]
    fn a_closing_bracket_dedents_only_a_blank_line() {
        let mut e = editor("type R = {\n  ");
        press(&mut e, &[Char('}')]);
        assert_eq!((e.text().as_str(), e.col), ("type R = {\n}", 1));
        let mut e = editor("  f(1");
        press(&mut e, &[Char(')')]);
        assert_eq!(e.text(), "  f(1)");
    }

    #[test]
    fn tab_and_backspace_move_by_a_level() {
        let mut e = editor("");
        press(&mut e, &[Tab, Tab]);
        assert_eq!(e.text(), "    ");
        press(&mut e, &[Backspace]);
        assert_eq!(e.text(), "  ");
        let mut e = editor(" ");
        press(&mut e, &[Tab]);
        assert_eq!(e.text(), "  ");
        let mut e = editor("    x");
        press(&mut e, &[Backtab]);
        assert_eq!((e.text().as_str(), e.col), ("  x", 3));
        let mut e = at("let x = 1", 0, 3);
        press(&mut e, &[Backtab]);
        assert_eq!((e.text().as_str(), e.col), ("let x = 1", 3));
    }

    #[test]
    fn tab_completes() {
        let mut e = completing("cro", &["crowd"]);
        press(&mut e, &[Tab]);
        assert_eq!((e.text().as_str(), e.col), ("crowd", 5));
        press(&mut e, &[Tab]);
        assert_eq!((e.text().as_str(), &e.listing), ("crowd", &None));

        let mut e = completing("st", &["stream", "strict"]);
        press(&mut e, &[Tab]);
        assert_eq!((e.text().as_str(), &e.listing), ("str", &None));
        press(&mut e, &[Tab]);
        assert_eq!(e.listing, Some(vec!["stream".to_string(), "strict".to_string()]));
        press(&mut e, &[Char('i')]);
        assert_eq!(e.listing, None);

        let mut e = completing("cro)", &["crowd"]);
        e.col = 3;
        press(&mut e, &[Tab]);
        assert_eq!(e.text(), "crowd)");

        let mut e = completing("wobble", &[]);
        press(&mut e, &[Tab]);
        assert_eq!(e.text(), "wobble");
    }

    #[test]
    fn deleting_joins_lines_at_their_ends() {
        let mut e = at("let x = 1\nlet y = 2", 1, 0);
        press(&mut e, &[Backspace]);
        assert_eq!((e.text().as_str(), e.col), ("let x = 1let y = 2", 9));
        let mut e = at("ab", 0, 0);
        press(&mut e, &[Backspace]);
        assert_eq!(e.text(), "ab");
        let mut e = at("ab\ncd", 0, 2);
        press(&mut e, &[Delete]);
        assert_eq!(e.text(), "abcd");
        e.col = 4;
        press(&mut e, &[Delete]);
        assert_eq!(e.text(), "abcd");
    }

    #[test]
    fn killing_by_line_word_and_start() {
        for (col, key, want) in [(4, KillLine, "let "), (9, KillWord, "let x = "), (4, KillStart, "x = 1")] {
            let mut e = at("let x = 1", 0, col);
            press(&mut e, &[key]);
            assert_eq!(e.text(), want);
        }
    }

    #[test]
    fn ctrl_d_leaves_an_empty_entry_and_deletes_otherwise() {
        assert_eq!(editor("").key(Eof), Some(Action::Eof));
        let mut e = at("abc", 0, 0);
        press(&mut e, &[Eof]);
        assert_eq!(e.text(), "bc");
        assert_eq!(editor("half a th").key(Interrupt), Some(Action::Interrupt));
    }

    #[test]
    fn history_is_reached_from_the_edges_of_the_entry() {
        let mut e = editor("one\ntwo");
        e.history = vec!["past".into()];
        press(&mut e, &[Up]);
        assert_eq!((e.row, e.col), (0, 3));
        press(&mut e, &[Up]);
        assert_eq!(e.text(), "past");

        let mut e = editor("draft");
        e.history = vec!["first".into(), "a {\n  b\n}".into()];
        press(&mut e, &[Up]);
        assert_eq!((e.text().as_str(), e.row, e.col), ("a {\n  b\n}", 2, 1));
        press(&mut e, &[Up, Up, Up, Up]);
        assert_eq!(e.text(), "first");
        press(&mut e, &[Down, Down]);
        assert_eq!(e.text(), "draft");
        press(&mut e, &[Down]);
        assert_eq!(e.text(), "draft");
        press(&mut e, &[Up]);
        e.reset();
        assert_eq!((e.text().as_str(), e.recalled, e.draft.as_str()), ("", None, ""));
    }

    #[test]
    fn the_cursor_moves_through_a_block_as_one_run() {
        let mut e = at("ab\ncd", 0, 2);
        press(&mut e, &[Right, Right]);
        assert_eq!((e.row, e.col), (1, 1));
        press(&mut e, &[Left, Left]);
        assert_eq!((e.row, e.col), (0, 2));
        let mut e = at("ab", 0, 0);
        press(&mut e, &[Left]);
        assert_eq!(e.col, 0);
        press(&mut e, &[End, Right]);
        assert_eq!(e.col, 2);
        let mut e = at("one\ntwolong", 1, 7);
        press(&mut e, &[Up]);
        assert_eq!((e.row, e.col), (0, 3));
        let mut e = editor("let x = 1");
        press(&mut e, &[WordLeft, WordLeft]);
        assert_eq!(e.col, 6);
        press(&mut e, &[WordRight, WordRight, Home]);
        assert_eq!(e.col, 0);
    }

    #[test]
    fn a_short_entry_draws_one_row() {
        assert_eq!(editor("let x = 1").render(40, 0), ("\r\x1b[J let x = 1\r\x1b[10C".to_string(), 0));
    }

    #[test]
    fn a_long_line_wraps_short_of_the_edge() {
        let a = |n| "a".repeat(n);
        let e = editor(&a(50));
        assert_eq!(e.wrap(20), [(0, 0, 18), (0, 18, 36), (0, 36, 50)]);
        let want = format!("\r\x1b[J {}\r\n {}\r\n {}\r\x1b[15C", a(18), a(18), a(14));
        assert_eq!(e.render(20, 0), (want, 2));
    }

    #[test]
    fn a_redraw_climbs_over_the_last_one_and_returns_to_its_row() {
        assert!(editor("x").render(40, 3).0.starts_with("\x1b[3A\r\x1b[J"));
        let (frame, row) = at("one\ntwo\nthree", 0, 1).render(40, 0);
        assert_eq!(row, 0);
        assert!(frame.ends_with("\x1b[2A\r\x1b[2C"));
    }

    #[test]
    fn colour_is_clipped_to_its_row() {
        let mut e = editor("");
        let line: Vec<char> = "abcdef".chars().collect();
        e.spans = |_| vec![(0, 6, "\x1b[35m")];
        assert_eq!(e.paint(&line, 0, 3), "\x1b[35mabc\x1b[0m");
        assert_eq!(e.paint(&line, 3, 6), "\x1b[35mdef\x1b[0m");
        e.spans = |_| vec![(0, 3, "\x1b[35m")];
        assert_eq!(e.paint(&line, 3, 6), "def");
    }

    #[test]
    fn candidates_print_in_columns() {
        assert_eq!(columns(&["ab".into(), "cd".into(), "ef".into()], 12), "ab  cd\nef\n");
    }
}
