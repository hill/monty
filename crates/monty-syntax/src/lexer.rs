use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Num(f64),
    Dur(f64),
    Str(String),
    FStr(Vec<FPiece>),
    Name(String),
    Kw(&'static str),
    Op(&'static str),
    Doc(String),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FPiece {
    Text(String),
    /// Source, and the position of its first character.
    Expr(String, u32, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    pub col: u32,
    /// The line it ends on, which only a string can move past `line`.
    pub end: u32,
}

/// A remark, which only the formatter reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    pub line: u32,
    pub text: String,
}

/// Words with one meaning everywhere. `to`, `near`, `within`, `where`,
/// `service`, `layer`, `provide` and `needs` are absent on purpose. Each is
/// recognised by its position, so all of them stay usable as names.
pub const KEYWORDS: &[&str] = &[
    "let", "fn", "if", "else", "for", "while", "in", "return", "break", "continue", "true",
    "false", "missing", "and", "or", "not", "type", "as", "yield", "test", "assert", "use",
    "native", "foreign", "match",
];

const OPERATORS: &[&str] = &[
    "...", "**", "?.", "==", "!=", "<=", ">=", "->", "??", "=>", "<<", ">>", "|>", "+", "-", "*", "/", "%",
    "<", ">", "=", "~", "@", "|", "(", ")", "{", "}", "[", "]", ",", ":", ".", "?", "&", "^",
];

struct Scanner {
    src: Vec<char>,
    i: usize,
    line: u32,
    line_start: usize,
    toks: Vec<Token>,
    comments: Vec<Comment>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Scanner {
    fn at(&self, i: usize) -> char {
        self.src.get(i).copied().unwrap_or('\0')
    }

    fn col(&self, i: usize) -> u32 {
        (i - self.line_start + 1) as u32
    }

    fn emit(&mut self, tok: Tok, at: usize) {
        let col = self.col(at);
        self.toks.push(Token { tok, line: self.line, col, end: self.line });
    }

    fn newline(&mut self, at: usize) {
        self.line += 1;
        self.line_start = at + 1;
    }

    fn text(&self, a: usize, b: usize) -> String {
        self.src[a..b].iter().collect()
    }

    fn step(&mut self) -> Result<()> {
        let c = self.at(self.i);
        match c {
            '\n' => {
                self.newline(self.i);
                self.i += 1;
            }
            ' ' | '\t' | '\r' => self.i += 1,
            '#' => self.comment(),
            '"' if self.at(self.i + 1) == '"' && self.at(self.i + 2) == '"' => {
                return Err(Error::new("a string opens with one quote", self.line)
                    .hint("one pair of quotes can hold several lines, with \\\" for a quote inside"));
            }
            '"' => self.string()?,
            _ if c.is_ascii_digit() || (c == '.' && self.at(self.i + 1).is_ascii_digit()) => {
                self.number()?
            }
            _ if c.is_alphabetic() || c == '_' => self.word(),
            _ => self.operator()?,
        }
        Ok(())
    }

    fn comment(&mut self) {
        let start = self.i;
        while self.i < self.src.len() && self.src[self.i] != '\n' {
            self.i += 1;
        }
        // Only a ## that opens its line is a doc comment.
        let leads = self.src[self.line_start..start].iter().all(|c| c.is_whitespace());
        if self.at(start + 1) == '#' && leads {
            let text = self.text((start + 2).min(self.i), self.i);
            let text = text.strip_prefix(' ').unwrap_or(&text).trim_end().to_string();
            self.emit(Tok::Doc(text), start);
        } else {
            let text = self.text(start, self.i).trim_end().to_string();
            self.comments.push(Comment { line: self.line, text });
        }
    }

    fn number(&mut self) -> Result<()> {
        let start = self.i;
        let mut j = start;
        let digit_gap = |s: &Self, j: usize| {
            s.at(j) == '_' && j > start && s.at(j - 1).is_ascii_digit() && s.at(j + 1).is_ascii_digit()
        };
        while self.at(j).is_ascii_digit() || self.at(j) == '.' || digit_gap(self, j) {
            j += 1;
        }
        // An exponent needs its digits, so `2 else` and `3em` stay as they are.
        if matches!(self.at(j), 'e' | 'E') {
            let mut k = j + 1;
            if matches!(self.at(k), '+' | '-') {
                k += 1;
            }
            let digits = k;
            while self.at(k).is_ascii_digit() {
                k += 1;
            }
            if k > digits && !is_word(self.at(k)) {
                j = k;
            }
        }
        let text: String = self.src[start..j].iter().filter(|c| **c != '_').collect();
        // Nothing but an exponent or an s goes on from a trailing dot, so a
        // name there was meant as a method.
        let suffix = self.src[j..].iter().take_while(|c| is_word(**c)).collect::<String>();
        if let (Some(whole), true) = (text.strip_suffix('.'), !suffix.is_empty() && suffix != "s") {
            return Err(Error::new(format!("the dot in {text}{suffix} belongs to the number"), self.line)
                .hint(format!("({whole}).{suffix}")));
        }
        let value: f64 = text
            .parse()
            .map_err(|_| Error::new(format!("bad number '{text}'"), self.line))?;
        if self.at(j) == 's' && !is_word(self.at(j + 1)) {
            self.emit(Tok::Dur(value), start);
            j += 1;
        } else {
            let seconds = match suffix.as_str() {
                "ms" => 0.001,
                "min" => 60.0,
                "h" => 3600.0,
                "d" => 86400.0,
                _ => 0.0,
            };
            if seconds > 0.0 {
                let message = format!("a duration is written in seconds, and {text}{suffix} is not");
                return Err(Error::new(message, self.line).hint(format!("{}s", value * seconds)));
            }
            self.emit(Tok::Num(value), start);
        }
        self.i = j;
        Ok(())
    }

    fn word(&mut self) {
        let start = self.i;
        while is_word(self.at(self.i)) {
            self.i += 1;
        }
        let word = self.text(start, self.i);
        let tok = match KEYWORDS.iter().find(|k| **k == word) {
            Some(k) => Tok::Kw(k),
            None => Tok::Name(word),
        };
        self.emit(tok, start);
    }

    fn operator(&mut self) -> Result<()> {
        for op in OPERATORS {
            if op.chars().enumerate().all(|(k, c)| self.at(self.i + k) == c) {
                self.emit(Tok::Op(op), self.i);
                self.i += op.len();
                return Ok(());
            }
        }
        let e = Error::new(format!("unexpected character {:?}", self.at(self.i)), self.line);
        Err(match self.at(self.i) {
            '!' => e.hint("not ready"),
            '\'' | '`' => e.hint("text goes in double quotes, with \\\" for one inside"),
            _ => e,
        })
    }

    fn escape(&self, j: usize) -> Result<(char, usize)> {
        if j + 1 >= self.src.len() {
            return Err(Error::new("a string ends with a backslash", self.line));
        }
        let kind = self.at(j + 1);
        let simple = match kind {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '0' => '\0',
            '"' | '\\' | '$' => kind,
            'u' | 'x' => {
                let width = if kind == 'u' { 4 } else { 2 };
                let end = (j + 2 + width).min(self.src.len());
                let digits = self.text(j + 2, end);
                let ok = digits.chars().count() == width && digits.chars().all(|c| c.is_ascii_hexdigit());
                let c = ok.then(|| u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32)).flatten();
                return c.map(|c| (c, j + 2 + width)).ok_or_else(|| {
                    Error::new(format!("\\{kind} wants {width} hex digits"), self.line)
                        .hint("\\u65e5 is one character, \\x41 is another")
                });
            }
            _ => {
                return Err(Error::new(format!("unknown escape \\{kind}"), self.line)
                    .hint("a backslash that means itself is written \\\\"))
            }
        };
        Ok((simple, j + 2))
    }

    fn string(&mut self) -> Result<()> {
        let (line, col) = (self.line, self.col(self.i));
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut j = self.i + 1;
        loop {
            if j >= self.src.len() {
                return Err(Error::new("unterminated string", line));
            }
            match self.src[j] {
                '\\' => {
                    let (c, next) = self.escape(j)?;
                    text.push(c);
                    j = next;
                }
                '$' if self.at(j + 1) == '{' => {
                    if !text.is_empty() {
                        parts.push(FPiece::Text(std::mem::take(&mut text)));
                    }
                    let (l, c) = (self.line, self.col(j + 2));
                    let k = self.close_brace(j + 2, l)?;
                    let source = self.text(j + 2, k - 1);
                    if source.trim().is_empty() {
                        return Err(Error::new("empty ${} interpolation", l));
                    }
                    parts.push(FPiece::Expr(source, l, c));
                    j = k;
                }
                '"' => {
                    j += 1;
                    break;
                }
                c => {
                    if c == '\n' {
                        self.newline(j);
                    }
                    text.push(c);
                    j += 1;
                }
            }
        }
        let tok = if parts.is_empty() {
            Tok::Str(text)
        } else {
            if !text.is_empty() {
                parts.push(FPiece::Text(text));
            }
            Tok::FStr(parts)
        };
        self.toks.push(Token { tok, line, col, end: self.line });
        self.i = j;
        Ok(())
    }

    /// The index after the brace that closes an interpolation. A string in
    /// there means nothing by its braces, except by the `${` of its own. A
    /// remark is kept for the formatter, which has nowhere else to find it.
    fn close_brace(&mut self, mut k: usize, opened: u32) -> Result<usize> {
        // The braces open at each level, with a None for each string between.
        let mut open = vec![Some(1)];
        let mut remark = None;
        while k < self.src.len() {
            let c = self.src[k];
            match (open.last_mut(), c) {
                (_, '\n') => {
                    self.remark(remark.take(), k);
                    self.newline(k);
                }
                (_, '\\') if self.at(k + 1) != '\n' => k += 1,
                (Some(None), '"') => {
                    open.pop();
                }
                (Some(None), '$') if self.at(k + 1) == '{' => {
                    open.push(Some(1));
                    k += 1;
                }
                (Some(None), _) => {}
                (_, '"') => open.push(None),
                (_, '#') => {
                    remark.get_or_insert(k);
                }
                (Some(Some(braces)), '{') => *braces += 1,
                (Some(Some(braces)), '}') => {
                    *braces -= 1;
                    if *braces == 0 {
                        open.pop();
                    }
                    if open.is_empty() {
                        self.remark(remark, k);
                        return Ok(k + 1);
                    }
                }
                _ => {}
            }
            k += 1;
        }
        Err(Error::new("unterminated ${} interpolation", opened))
    }

    fn remark(&mut self, start: Option<usize>, end: usize) {
        if let Some(start) = start {
            let text = self.text(start, end).trim_end().to_string();
            self.comments.push(Comment { line: self.line, text });
        }
    }
}

pub fn scan(src: &str) -> Result<(Vec<Token>, Vec<Comment>)> {
    let mut s = Scanner {
        src: src.chars().collect(),
        i: 0,
        line: 1,
        line_start: 0,
        toks: Vec::new(),
        comments: Vec::new(),
    };
    // Some editors open a file with a byte order mark.
    if s.at(0) == '\u{feff}' {
        (s.i, s.line_start) = (1, 1);
    }
    while s.i < s.src.len() {
        s.step()?;
    }
    s.emit(Tok::Eof, s.src.len());
    Ok((s.toks, s.comments))
}

pub fn lex(src: &str) -> Result<Vec<Token>> {
    scan(src).map(|(toks, _)| toks)
}
