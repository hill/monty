//! The interactive interpreter.

use crate::engine::{Engine, Stop};
use crate::interrupt;
use crate::lineedit::{read_entry, read_stdin, width, Action, Decoder, Editor, Span};
use crate::out::{print, say};
use monty_syntax::lexer::{opens_raw, raw_end, KEYWORDS};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{ErrorKind, IsTerminal};
use std::path::PathBuf;

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";

const STRING: &str = "\x1b[32m";
const COMMENT: &str = DIM;
const NUMBER: &str = "\x1b[36m";
const KEYWORD: &str = "\x1b[35m";
const INTERPOLATION: &str = "\x1b[33m";

/// A normal curve, drawn dim at the tails and bright at the mean.
const CURVE: &str = "▁▂▃▅▇█▇▅▃▂▁";
const RAMP: [u8; 11] = [238, 241, 244, 247, 250, 253, 250, 247, 244, 241, 238];

/// Words that open or extend a declaration, and are names anywhere else.
pub const SOFT_KEYWORDS: &[&str] = &["service", "layer", "provide", "needs"];

const HISTORY_LIMIT: usize = 1000;

pub fn run() -> i32 {
    interrupt::keep_running();
    let terminal = std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::env::var_os("TERM").is_none_or(|t| t != "dumb");
    let colour = terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    say!("{}", banner(colour));
    let engine = RefCell::new(Engine::entry());
    if terminal {
        live(&engine, colour);
    } else {
        plain(&engine);
    }
    0
}

fn banner(colour: bool) -> String {
    let version = env!("CARGO_PKG_VERSION");
    if !colour {
        return format!("{CURVE}  monty {version}");
    }
    let bars: String = CURVE.chars().zip(RAMP).map(|(bar, shade)| format!("\x1b[38;5;{shade}m{bar}")).collect();
    format!("{bars}{RESET}{DIM}  monty {version}{RESET}")
}

/// The line that opens an entry.
fn rule(colour: bool) -> String {
    let line = format!("monty {}", "─".repeat(width().saturating_sub(7).max(1)));
    if colour { format!("{DIM}{line}{RESET}") } else { line }
}

fn live(engine: &RefCell<Engine>, colour: bool) {
    let mut editor = Editor::default();
    editor.accept = Box::new(|text| !unclosed(text));
    editor.complete = Box::new(|word, prefix| candidates(word, prefix, &engine.borrow()));
    editor.history = load_history();
    if colour {
        editor.spans = spans;
    }
    let mut decoder = Decoder::default();
    let mut armed = false;
    loop {
        let header = format!("\n{}\n", rule(colour));
        print(&header);
        editor.reset();
        match read_entry(&mut editor, &mut decoder, &header) {
            Ok(Action::Submit) => {}
            Ok(Action::Interrupt) if !editor.text().trim().is_empty() => {
                armed = false;
                continue;
            }
            Ok(Action::Interrupt) if !armed => {
                armed = true;
                let hint = "ctrl-c again to leave";
                if colour { say!("{DIM}{hint}{RESET}") } else { say!("{hint}") }
                continue;
            }
            Ok(Action::Interrupt | Action::Eof) | Err(_) => break,
        }
        armed = false;
        let entry = editor.text();
        if entry.trim().is_empty() {
            continue;
        }
        if editor.history.last() != Some(&entry) {
            editor.history.push(entry.clone());
        }
        evaluate(&mut engine.borrow_mut(), &entry, colour);
    }
    save_history(&editor.history);
}

/// A pipe or a dumb terminal. No colour, and an unfinished entry falls back
/// to a continuation prompt.
fn plain(engine: &RefCell<Engine>) {
    let mut lines = Lines::default();
    let (mut entry, mut armed) = (String::new(), false);
    loop {
        print(if entry.is_empty() { "monty> " } else { "  ... " });
        match lines.next() {
            Line::Text(line) => {
                armed = false;
                if !entry.is_empty() {
                    entry.push('\n');
                }
                entry += &line;
            }
            Line::End => {
                say!("");
                return;
            }
            Line::Interrupted => {
                say!("");
                if !entry.is_empty() {
                    entry.clear();
                    armed = false;
                } else if armed {
                    return;
                } else {
                    armed = true;
                    say!("(press ctrl-c again, or ctrl-d, to leave)");
                }
                continue;
            }
        }
        if unclosed(&entry) {
            continue;
        }
        let entry = std::mem::take(&mut entry);
        if !entry.trim().is_empty() {
            evaluate(&mut engine.borrow_mut(), &entry, false);
        }
    }
}

enum Line {
    Text(String),
    End,
    Interrupted,
}

/// Lines of standard input. The standard library's reader carries on through
/// an interrupt, which is the one thing a prompt has to notice.
#[derive(Default)]
struct Lines {
    bytes: Vec<u8>,
    ended: bool,
}

impl Lines {
    fn next(&mut self) -> Line {
        let mut buffer = [0; 4096];
        loop {
            if let Some(at) = self.bytes.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.bytes.drain(..=at).collect();
                return Line::Text(String::from_utf8_lossy(&line[..at]).trim_end_matches('\r').to_string());
            }
            if self.ended {
                if self.bytes.is_empty() {
                    return Line::End;
                }
                return Line::Text(String::from_utf8_lossy(&std::mem::take(&mut self.bytes)).into_owned());
            }
            match read_stdin(&mut buffer) {
                Ok(0) => self.ended = true,
                Ok(n) => self.bytes.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {
                    if interrupt::take() {
                        self.bytes.clear();
                        return Line::Interrupted;
                    }
                }
                Err(_) => self.ended = true,
            }
        }
    }
}

fn evaluate(engine: &mut Engine, entry: &str, colour: bool) {
    interrupt::take();
    let result = engine.enter(entry);
    interrupt::take();
    match result {
        Ok(Some(value)) => say!("{value}"),
        Ok(None) => {}
        Err(Stop::Interrupted) => say!("interrupted"),
        Err(Stop::Error(message)) if colour => {
            let painted: Vec<String> = message
                .lines()
                .map(|line| match line.strip_prefix("error") {
                    Some(rest) => format!("{RED}error{RESET}{rest}"),
                    None if line.starts_with("  try:") => format!("{DIM}{line}{RESET}"),
                    None => line.to_string(),
                })
                .collect();
            say!("{}", painted.join("\n"));
        }
        Err(Stop::Error(message)) => say!("{message}"),
    }
}

/// Whether an entry has a bracket or a string still open.
fn unclosed(src: &str) -> bool {
    let (mut depth, mut in_string) = (0i64, false);
    let src: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < src.len() {
        if !in_string && opens_raw(&src, i) {
            let Some(end) = raw_end(&src, i) else { return true };
            i = end;
            continue;
        }
        match src[i] {
            '\\' if in_string => i += 1,
            '"' => in_string = !in_string,
            _ if in_string => {}
            '#' => i += src[i..].iter().take_while(|c| **c != '\n').count(),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth > 0 || in_string
}

/// The coloured runs in one line. It reads a line at a time, so it does not
/// share the lexer, which would refuse an entry that is half typed.
fn spans(line: &str) -> Vec<Span> {
    let text: Vec<char> = line.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let start = i;
        match text[i] {
            '"' if opens_raw(&text, i) => {
                i = raw_end(&text, i).unwrap_or(text.len());
                found.push((start, i, STRING));
            }
            '"' => {
                i = string_end(&text, i);
                string_spans(&text, start, i, &mut found);
            }
            '#' => {
                found.push((start, text.len(), COMMENT));
                break;
            }
            c if c.is_ascii_digit() || (c == '.' && text.get(i + 1).is_some_and(char::is_ascii_digit)) => {
                while i < text.len() && number_goes_on(&text, i) {
                    i += 1;
                }
                found.push((start, i, NUMBER));
            }
            c if word(c) => {
                while i < text.len() && word(text[i]) {
                    i += 1;
                }
                let name: String = text[start..i].iter().collect();
                if KEYWORDS.contains(&name.as_str()) || (SOFT_KEYWORDS.contains(&name.as_str()) && opens(&text[i..])) {
                    found.push((start, i, KEYWORD));
                }
            }
            _ => i += 1,
        }
    }
    found
}

/// Whether what follows a soft keyword is something it could introduce.
fn opens(rest: &[char]) -> bool {
    let after: Vec<char> = rest.iter().copied().skip_while(|c| *c == ' ').take(1).collect();
    rest.first() == Some(&' ') && after.first().is_some_and(|c| c.is_alphabetic() || *c == '{')
}

fn number_goes_on(text: &[char], i: usize) -> bool {
    match text[i] {
        // A dot belongs to the number only before a digit, so 3.twice() and
        // a slice's 1s:2s stop where they should.
        '.' => text.get(i + 1).is_some_and(char::is_ascii_digit),
        '+' | '-' => {
            i > 0 && matches!(text[i - 1], 'e' | 'E') && text.get(i + 1).is_some_and(char::is_ascii_digit)
        }
        c => c.is_ascii_alphanumeric() || c == '_',
    }
}

fn string_end(text: &[char], start: usize) -> usize {
    let mut i = start + 1;
    while i < text.len() {
        match text[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    text.len()
}

/// A string, with each `${...}` in its own colour. One brace deep is enough
/// for a highlighter.
fn string_spans(text: &[char], start: usize, end: usize, found: &mut Vec<Span>) {
    let (mut from, mut i) = (start, start + 1);
    while i < end {
        if text[i] == '\\' {
            i += 2;
        } else if text[i] == '$' && i + 1 < end && text[i + 1] == '{' {
            let close = text[i..end].iter().position(|c| *c == '}').map_or(end, |n| i + n + 1);
            found.push((from, i, STRING));
            found.push((i, close, INTERPOLATION));
            (from, i) = (close, close);
        } else {
            i += 1;
        }
    }
    if from < end {
        found.push((from, end, STRING));
    }
}

/// Names that could complete `word` at the end of `prefix`.
pub fn candidates(word: &str, prefix: &str, engine: &Engine) -> Vec<String> {
    let head = prefix.strip_suffix(word).unwrap_or(prefix);
    let names: BTreeSet<String> = match head.strip_suffix('.') {
        Some(owner) => {
            let start = owner.rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |i| {
                i + owner[i..].chars().next().map_or(0, char::len_utf8)
            });
            engine.members(&owner[start..]).into_iter().collect()
        }
        None => {
            let words = KEYWORDS.iter().chain(SOFT_KEYWORDS).map(|k| k.to_string());
            words.chain(engine.names()).filter(|n| !n.starts_with('_')).collect()
        }
    };
    names.into_iter().filter(|n| n.starts_with(word)).collect()
}

fn history_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".monty").join("history"))
}

fn load_history() -> Vec<String> {
    let text = history_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    // An older editor opened the file with a header of its own.
    text.lines().filter(|l| !l.is_empty() && !l.starts_with("_HiStOrY_")).map(unescape).collect()
}

/// Losing the history is not worth a message on the way out.
fn save_history(entries: &[String]) {
    let Some(path) = history_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let recent = &entries[entries.len().saturating_sub(HISTORY_LIMIT)..];
    let _ = std::fs::write(path, recent.iter().map(|e| escape(e) + "\n").collect::<String>());
}

/// One entry on one line, so a block comes back as one entry.
fn escape(entry: &str) -> String {
    entry.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(c) => out.push(c),
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(line: &str) -> Vec<(String, &'static str)> {
        let chars: Vec<char> = line.chars().collect();
        spans(line).into_iter().map(|(a, b, c)| (chars[a..b].iter().collect(), c)).collect()
    }

    #[test]
    fn keywords_literals_and_comments_are_marked() {
        let marked = painted("let d = gauss(10, 2)  # note \"quoted\"");
        let want = [("let", KEYWORD), ("10", NUMBER), ("2", NUMBER), ("# note \"quoted\"", COMMENT)];
        assert_eq!(marked, want.map(|(t, c)| (t.to_string(), c)));
        assert!(painted("plain + words").is_empty());
        assert_eq!(painted("let s = \"has # inside\"")[1], ("\"has # inside\"".to_string(), STRING));
        assert_eq!(painted("x[1s:2.5s] + 1e-6 + 3.go"), [
            ("1s".to_string(), NUMBER),
            ("2.5s".to_string(), NUMBER),
            ("1e-6".to_string(), NUMBER),
            ("3".to_string(), NUMBER),
        ]);
    }

    #[test]
    fn a_soft_keyword_is_marked_where_it_is_one() {
        assert_eq!(painted("provide Fixed(\"a\") {")[0], ("provide".to_string(), KEYWORD));
        assert_eq!(painted("fn f() needs { Fs } {")[1], ("needs".to_string(), KEYWORD));
        assert!(painted("service + layer.needs").is_empty());
    }

    #[test]
    fn an_interpolation_has_its_own_colour() {
        assert_eq!(spans("\"hi ${name} and $5\""), [(0, 4, STRING), (4, 11, INTERPOLATION), (11, 19, STRING)]);
        assert_eq!(spans(r#""say \${quiet}""#), [(0, 15, STRING)]);
        assert_eq!(spans(r#""open \"#), [(0, 7, STRING)]);
    }

    #[test]
    fn an_entry_is_unfinished_while_something_is_open() {
        assert!(unclosed("type R = {"));
        assert!(unclosed("let s = \"half"));
        assert!(!unclosed("let s = \"{\"  # ("));
        assert!(!unclosed("f(1)"));
        assert!(unclosed("let s = \"\"\"\n{\"a\""));
        assert!(!unclosed("let s = \"\"\"\n{\"a\" #\n\"\"\""));
    }

    #[test]
    fn history_round_trips_a_block_and_a_backslash() {
        for entry in ["let x = 1", "type R = {\n  a: num\n}", "print(\"a\\nb\")"] {
            assert_eq!(unescape(&escape(entry)), entry);
        }
    }

    #[test]
    fn the_banner_draws_a_curve() {
        assert!(banner(false).starts_with("▁▂▃▅▇█▇▅▃▂▁  monty "));
        assert!(banner(true).contains("\x1b[38;5;238m▁"));
        assert!(rule(true).starts_with("\x1b[2mmonty ─"));
    }
}
