//! The answers to an editor's questions about one place in a program.

use super::analysis::{probe, scope, Analysis, Probed, World};
use super::members::{call_of, declarations, meanings, members, method, Call, Home, Kind, Member};
use super::text::{read, word_start, Program, Reading};
use super::words::{builtins, host, ATTRIBUTES, DERIVES, WORDS};
use crate::doc::describe;
use monty_check::algebra::Subst;
use monty_check::signatures::table;
use monty_check::types::ModuleType;
use monty_check::{Occ, OccKind, Target, Ty, Type};
use monty_syntax::ast::*;
use monty_syntax::lexer::KEYWORDS;
use monty_syntax::parser::BUILTIN_TYPES;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::rc::Rc;

/// A document as it is now, and the last version of it that parsed. The two
/// are the same program whenever the code is whole.
pub struct View<'a> {
    pub world: &'a World,
    pub program: &'a Program,
    pub good: Option<&'a Analysis>,
}

/// The types that take other types.
pub const GENERIC: &[&str] = &["Dist", "Stream", "Map", "Set", "Table", "Column"];

impl View<'_> {
    /// The mention of a name that an offset touches.
    fn occ(&self, offset: usize) -> Option<&Occ> {
        let (line, col) = self.program.place(offset);
        let (.., word) = self.program.word(offset)?;
        let good = self.good?;
        let here = |o: &&Occ| o.line == line && o.col <= col && col <= o.end;
        // An older version can have something else at the same place.
        let same = |o: &&Occ| o.name.split('.').any(|part| part == word);
        let mut found: Vec<&Occ> = good.checked.occs.iter().filter(here).filter(same).collect();
        found.sort_by_key(|o| o.end - o.col);
        found.first().copied()
    }

    /// What follows a dot: the member at `start..end`, of whatever is before
    /// the dot.
    fn member(&self, dot: usize, name: &str, end: usize) -> Option<Member> {
        let probed = self.receiver(dot, end)?;
        members(&probed.analysis, &probed.ty).into_iter().find(|m| m.name == name)
    }

    fn receiver(&self, dot: usize, end: usize) -> Option<Probed> {
        let from = self.receiver_start(dot)?;
        let mut probed = probe(self.world, self.program, from..dot, from..end)?;
        if self.program.chars[dot] == '?' {
            probed.ty = present(&probed.ty);
        }
        Some(probed)
    }

    fn receiver_start(&self, dot: usize) -> Option<usize> {
        let chars = &self.program.chars[..dot];
        let reading = read(chars);
        let short = reading.expression(chars, dot, false)?;
        // A pipe reaches past the dot only when its last step is a call.
        let called = chars[short..].iter().rev().find(|c| !c.is_whitespace()) == Some(&')');
        if called { reading.expression(chars, dot, true) } else { Some(short) }
    }

    fn declared(&self) -> Vec<Member> {
        let Some(good) = self.good else { return Vec::new() };
        let types = good.checked.occs.iter().filter(|o| (o.line, o.col) == (o.def_line, o.def_col));
        let types: HashMap<String, String> = types.map(|o| (o.name.to_string(), good.pretty(&o.ty))).collect();
        let mut all = declarations(&good.tree, None, &types);
        for m in &mut all {
            let needs = good.needs.get(&m.name).filter(|n| !n.is_empty() && m.kind == Kind::Function);
            if let Some(needs) = needs.filter(|_| !m.text.contains(" needs {")) {
                m.text += &format!(" needs {{ {} }}", needs.join(", "));
            }
        }
        all
    }

    /// Everything known about the name at an offset.
    pub fn resolve(&self, offset: usize) -> Option<Member> {
        let (start, end, word) = self.program.word(offset)?;
        let reading = read(&self.program.chars[..start]);
        let referred = start > 0 && self.program.chars[start - 1] == '[';
        if reading.in_string() || (reading.in_comment && !referred) {
            return None;
        }
        if let (Some(dot), false) = (self.program.dot_before(start), reading.in_comment) {
            // The word before the dot in `b.Thing` has a type's span over it.
            return self.member(dot, &word, end).or_else(|| self.dotted_type(offset, &word)).or_else(|| {
                let mut all = meanings(&word);
                let first = all.pop()?;
                Some(all.into_iter().rev().fold(first, |m, other| Member {
                    text: format!("{}\n{}", other.text, m.text),
                    ..m
                }))
            });
        }
        if let Some(occ) = self.occ(offset).filter(|o| *o.name == *word) {
            return Some(self.mentioned(occ, &word));
        }
        if let Some(m) = self.alias(&word) {
            return Some(m);
        }
        // The checker marks no mention where a layer names its service, in a
        // `needs` list or in a doc comment.
        let own = self.declared().into_iter().find(|m| m.name == word);
        // `num` and `str` are types too, and only a call means the function.
        if own.is_none() && BUILTIN_TYPES.contains(&word.as_str()) && self.program.next(end) != Some('(') {
            return None;
        }
        own.or_else(|| host().into_iter().find(|m| m.name == word)).or_else(|| builtins().into_iter().find(|m| m.name == word))
    }

    fn mentioned(&self, occ: &Occ, word: &str) -> Member {
        if let Type::Module(_) = &*occ.ty {
            if let Some(m) = self.alias(word) {
                return m;
            }
        }
        let top = self.declared().into_iter().find(|m| {
            m.name == word && m.home.as_ref().is_some_and(|h| (h.line, h.col) == (occ.def_line, occ.def_col))
        });
        let good = self.good.expect("an occurrence comes from an analysis");
        let call = call_of(good, word, &occ.ty);
        let local = || {
            let home = Home { path: None, line: occ.def_line, col: occ.def_col, len: occ.def_end - occ.def_col };
            let home = (occ.def_line > 0).then_some(home);
            let text = format!("{word}: {}", good.pretty(&occ.ty));
            Member { name: word.to_string(), kind: Kind::Value, text, doc: String::new(), home, call }
        };
        match top {
            // A let is best said by its type, which its author may have left out.
            Some(m) if m.kind == Kind::Value && !m.text.starts_with("layer") => Member { doc: m.doc, ..local() },
            Some(m) => m,
            None => local(),
        }
    }

    /// The name a `use` gives a package or a file.
    fn alias(&self, word: &str) -> Option<Member> {
        let good = self.good?;
        let (_, module) = good.modules().into_iter().find(|(alias, _)| alias == word)?;
        let line = |s: &Stmt| match &s.kind {
            StmtKind::Use { path, alias } if alias == word => Some((s.pos.line, path.clone())),
            _ => None,
        };
        let (line, path) = good.tree.iter().find_map(line)?;
        let home = match &module.target {
            Target::Path(p) if p.is_file() => Home { path: Some(p.clone()), line: 1, col: 1, len: 0 },
            _ => Home { path: None, line, col: 1, len: "use".len() as u32 },
        };
        let text = format!("use {}", monty_syntax::format::string(&path));
        Some(Member { name: word.to_string(), kind: Kind::Value, text, doc: String::new(), home: Some(home), call: None })
    }

    /// The type in `b.Thing`, which only an annotation can name.
    fn dotted_type(&self, offset: usize, word: &str) -> Option<Member> {
        let start = word_start(&self.program.chars, offset);
        self.module(self.program.dot_before(start)?)?.into_iter().find(|m| m.name == word)
    }

    pub fn hover(&self, offset: usize) -> Option<Value> {
        let card = |text: &str, doc: &str| {
            let doc = if doc.is_empty() { String::new() } else { format!("\n\n{doc}") };
            json!({"contents": {"kind": "markdown", "value": format!("```monty\n{text}\n```{doc}")}})
        };
        let reading = read(&self.program.chars[..offset]);
        if reading.in_string() {
            return None;
        }
        if let Some((start, _, word)) = self.program.word(offset) {
            if self.program.chars[..start].ends_with(&['@']) {
                let (_, text, doc) = ATTRIBUTES.iter().find(|(name, ..)| *name == word)?;
                return Some(card(text, doc));
            }
            if self.in_derive(&reading) {
                let (name, _, doc) = DERIVES.iter().find(|(name, ..)| *name == word)?;
                return Some(card(&format!("@derive({name})"), doc));
            }
            if let Some(m) = self.resolve(offset) {
                return Some(card(&m.text, &m.doc));
            }
            let (_, text, doc) = WORDS.iter().find(|(name, ..)| *name == word).filter(|_| !reading.in_comment)?;
            return Some(card(text, doc));
        }
        if reading.in_comment {
            return None;
        }
        // An offset touches the symbol on either side of it, longest first.
        let touches = |symbol: &str| {
            let len = symbol.chars().count();
            (offset.saturating_sub(len)..=offset).any(|at| self.program.text(at, (at + len).min(self.program.chars.len())) == symbol)
        };
        let mut symbols: Vec<_> = WORDS.iter().filter(|(s, ..)| !s.starts_with(char::is_alphabetic) && touches(s)).collect();
        symbols.sort_by_key(|(s, ..)| std::cmp::Reverse(s.len()));
        symbols.first().map(|(_, text, doc)| card(text, doc))
    }

    pub fn definition(&self, offset: usize) -> Option<Value> {
        let home = self.resolve(offset).or_else(|| self.used(offset))?.home?;
        self.location(&home)
    }

    /// What the path in a `use` leads to.
    fn used(&self, offset: usize) -> Option<Member> {
        let (line, _) = self.program.place(offset);
        let alias = self.good?.tree.iter().filter(|s| s.pos.line == line).find_map(|s| match &s.kind {
            StmtKind::Use { alias, .. } => Some(alias),
            _ => None,
        })?;
        self.alias(alias)
    }

    /// The module a word names, where an expression cannot stand.
    fn module(&self, dot: usize) -> Option<Vec<Member>> {
        let name = self.program.text(word_start(&self.program.chars, dot), dot);
        // The imports stand on their own when the rest does not parse yet.
        let uses: Vec<&str> = self.program.source.lines().filter(|l| l.starts_with("use ")).collect();
        let imports = Analysis::of(self.world, self.program.with(uses.join("\n"))).ok()?;
        let (_, module) = imports.modules().into_iter().find(|(alias, _)| *alias == name)?;
        let ty = Type::Module(Rc::new(ModuleType { name: module.key.clone(), values: Vec::new() }));
        Some(members(&imports, &Rc::new(ty)))
    }

    fn location(&self, home: &Home) -> Option<Value> {
        let read;
        let (program, uri) = match &home.path {
            Some(path) => {
                read = Program::document(&self.world.uri(path), Some(path.clone()), self.world.read(path)?);
                (&read, Some(self.world.uri(path)))
            }
            None => (self.program, None),
        };
        let start = program.at(home.line, home.col);
        let (here, range) = program.range(start, (start + home.len as usize).min(program.chars.len()));
        Some(json!({"uri": uri.as_deref().unwrap_or(here), "range": range}))
    }

    fn in_derive(&self, reading: &Reading) -> bool {
        let Some(('(', at)) = reading.open.last() else { return false };
        self.program.chars[..*at].ends_with(&['@', 'd', 'e', 'r', 'i', 'v', 'e'])
    }

    // ── calls ──────────────────────────────────────────────────────────

    /// The call whose bracket is at `open`, and whether a pipe has already
    /// given it its first argument.
    fn call(&self, open: usize, cursor: usize) -> Option<(Vec<Call>, bool)> {
        let chars = &self.program.chars;
        let start = word_start(chars, open);
        let name = self.program.text(start, open);
        if name.is_empty() || KEYWORDS.contains(&name.as_str()) {
            return None;
        }
        let declares = |word: &str| self.program.text(0, start).trim_end().ends_with(word);
        if declares("fn") || declares("layer") || self.program.chars[..start].ends_with(&['@']) {
            return None;
        }
        let reading = read(&chars[..open]);
        let begins = reading.expression(chars, open, false)?;
        // The call and whatever is piped into it make way together.
        let whole = reading.expression(chars, open, true)?..cursor;
        let piped = self.program.text(0, begins).trim_end().ends_with("|>");
        if let Some(dot) = self.program.dot_before(start) {
            let from = reading.expression(chars, dot, !piped)?;
            let found = probe(self.world, self.program, from..dot, whole)
                .and_then(|p| {
                    let ty = if chars[dot] == '?' { present(&p.ty) } else { p.ty.clone() };
                    members(&p.analysis, &ty).into_iter().find(|m| m.name == name)
                });
            let calls: Vec<Call> = match found {
                Some(m) => m.call.into_iter().collect(),
                None => meanings(&name).into_iter().filter_map(|m| m.call).collect(),
            };
            return (!calls.is_empty()).then_some((calls, piped));
        }
        let local = probe(self.world, self.program, start..open, whole).and_then(|p| {
            let occ = p.analysis.checked.occs.iter().find(|o| *o.name == *name && matches!(&*o.ty, Type::Fn(_)))?;
            let declared = declarations(&p.analysis.tree, None, &HashMap::new());
            // A declaration shows its defaults, which a type does not keep.
            let top = declared.into_iter().find(|m| {
                m.name == name && m.home.as_ref().is_some_and(|h| h.line == occ.def_line && h.col == occ.def_col)
            });
            top.and_then(|m| m.call).or_else(|| call_of(&p.analysis, &name, &p.ty))
        });
        // `provide` takes a layer where no other expression can stand.
        let declared = || self.declared().into_iter().find(|m| m.name == name)?.call;
        let builtin = || builtins().into_iter().find(|m| m.name == name)?.call;
        local.or_else(declared).or_else(builtin).map(|call| (vec![call], piped))
    }

    pub fn signature(&self, cursor: usize) -> Option<Value> {
        let reading = read(&self.program.chars[..cursor]);
        if reading.in_comment {
            return None;
        }
        // Inside a list or a record that is an argument, the call around it
        // is still the one being written.
        let (_, open) = *reading.open.iter().rev().find(|(c, _)| *c == '(')?;
        let (calls, piped) = self.call(open, cursor)?;
        let given = Given::read(&self.program.chars[open + 1..cursor]);
        let signatures: Vec<Value> = calls
            .iter()
            .map(|c| {
                let params: Vec<Value> = c.params.iter().map(|(_, text)| json!({"label": text})).collect();
                json!({"label": c.label, "parameters": params})
            })
            .collect();
        let first = &calls[0];
        let named = given.writing.and_then(|name| first.params.iter().position(|(n, _)| *n == name));
        let at = named.unwrap_or(given.index + usize::from(piped));
        let active = if first.params.is_empty() { Value::Null } else { json!(at.min(first.params.len() - 1)) };
        Some(json!({"signatures": signatures, "activeSignature": 0, "activeParameter": active}))
    }

    // ── completion ─────────────────────────────────────────────────────

    pub fn complete(&self, cursor: usize) -> Vec<Value> {
        let chars = &self.program.chars;
        let start = word_start(chars, cursor);
        let end = self.program.word(cursor).map_or(cursor, |(_, end, _)| end);
        let reading = read(&chars[..start]);
        if reading.in_string() || reading.in_comment {
            return Vec::new();
        }
        if chars[..start].ends_with(&['@']) && chars[..start - 1].last().is_none_or(|c| c.is_whitespace()) && self.opens_line(start - 1) {
            return ATTRIBUTES.iter().map(|(name, text, doc)| item(name, 14, text, doc, "0")).collect();
        }
        if self.in_derive(&reading) {
            let on_type = !self.declares_service(cursor);
            let fits = DERIVES.iter().filter(|(_, t, _)| *t == on_type);
            return fits.map(|(name, _, doc)| item(name, 7, &format!("@derive({name})"), doc, "0")).collect();
        }
        if let Some(dot) = self.program.dot_before(start) {
            if chars[..dot].last().is_some_and(|c| c.is_ascii_digit()) && self.program.text(word_start(chars, dot), dot).parse::<u64>().is_ok() {
                return Vec::new();
            }
            let known = self.receiver(dot, end).map(|p| members(&p.analysis, &p.ty)).or_else(|| self.module(dot));
            let any = || table().all().iter().map(method).collect();
            return known.unwrap_or_else(any).iter().map(|m| offered(m, "0")).collect();
        }
        let mut items = Vec::new();
        if let Some(('(', open)) = reading.open.last() {
            let given = Given::read(&chars[open + 1..start]);
            if given.writing.is_none() {
                items.extend(self.named_arguments(*open, end, &given));
            }
        }
        items.extend(self.words(start, end));
        items
    }

    fn opens_line(&self, at: usize) -> bool {
        self.program.chars[..at].iter().rev().take_while(|c| **c != '\n').all(|c| c.is_whitespace())
    }

    /// Whether the attribute at the cursor stands above a service.
    fn declares_service(&self, cursor: usize) -> bool {
        let rest = self.program.text(cursor, self.program.chars.len());
        let below = rest.lines().skip(1).map(str::trim).find(|l| !l.is_empty() && !l.starts_with(['@', '#']));
        below.is_some_and(|l| l.starts_with("service "))
    }

    fn named_arguments(&self, open: usize, end: usize, given: &Given) -> Vec<Value> {
        let Some((calls, piped)) = self.call(open, end) else { return Vec::new() };
        let filled = given.positional + usize::from(piped);
        let mut out = Vec::new();
        for call in &calls {
            for (i, (name, text)) in call.params.iter().enumerate() {
                if i >= filled && call.nameable.contains(name) && !given.named.contains(name) {
                    let mut it = item(&format!("{name}:"), 5, text, "", "0");
                    it["insertText"] = json!(format!("{name}: "));
                    out.push(it);
                }
            }
        }
        out
    }

    /// Every name that can start an expression or a type here.
    fn words(&self, start: usize, end: usize) -> Vec<Value> {
        let mut items: Vec<(String, Value)> = Vec::new();
        let mut add = |name: &str, it: Value| {
            if !items.iter().any(|(n, _)| n == name) {
                items.push((name.to_string(), it));
            }
        };
        let declared = self.declared();
        if let Some((a, hole)) = scope(self.world, self.program, start, end) {
            let wanted = !matches!(*hole.required, Type::Var(_));
            for (name, ty) in hole.scope.iter().rev() {
                if name.contains("probe__") {
                    continue;
                }
                let fits = wanted && !matches!(**ty, Type::Var(_)) && Subst::default().assignable(ty, &hole.required);
                let rank = if fits { "1" } else { "2" };
                match self.alias(name).as_ref().or(declared.iter().find(|m| *m.name == **name)) {
                    Some(m) => add(name, offered(m, rank)),
                    None => {
                        let kind = if matches!(&**ty, Type::Fn(_)) { 3 } else { 6 };
                        add(name, item(name, kind, &a.pretty(ty), "", rank));
                    }
                }
            }
        }
        declared.iter().for_each(|m| add(&m.name, offered(m, "2")));
        host().iter().for_each(|m| add(&m.name, offered(m, "3")));
        builtins().iter().for_each(|m| add(&m.name, offered(m, "3")));
        for name in BUILTIN_TYPES.iter().chain(GENERIC) {
            add(name, item(name, 22, "", "", "4"));
        }
        let soft = ["service", "layer", "provide", "needs", "near", "within", "where", "to"];
        for word in KEYWORDS.iter().chain(&soft) {
            add(word, item(word, 14, "", "", "5"));
        }
        items.into_iter().map(|(_, it)| it).collect()
    }
}

/// What `?.` reaches into, which is the value when there is one.
fn present(ty: &Ty) -> Ty {
    match &**ty {
        Type::Opt(inner) => inner.clone(),
        _ => ty.clone(),
    }
}

/// The arguments before a cursor.
struct Given {
    index: usize,
    positional: usize,
    named: Vec<String>,
    /// The one being written, when it has its name.
    writing: Option<String>,
}

impl Given {
    fn read(chars: &[char]) -> Given {
        let reading = read(chars);
        // A comma inside brackets of its own separates something else.
        let mut inside: Vec<(usize, usize)> = reading.pairs.iter().map(|(close, open)| (*open, *close)).collect();
        inside.extend(reading.open.iter().map(|(_, open)| (*open, chars.len())));
        let own = |i: &usize| !inside.iter().any(|(from, to)| from < i && i < to);
        let commas: Vec<usize> = (0..chars.len()).filter(|i| chars[*i] == ',').filter(own).collect();
        let mut given = Given { index: commas.len(), positional: 0, named: Vec::new(), writing: None };
        let starts = std::iter::once(0).chain(commas.iter().map(|c| c + 1));
        let ends = commas.iter().copied().chain([chars.len()]);
        for (n, (start, end)) in starts.zip(ends).enumerate() {
            let text: String = chars[start..end].iter().collect();
            let text = text.trim_start();
            let name: String = text.chars().take_while(|c| super::text::is_word(*c)).collect();
            if !name.is_empty() && text[name.len()..].trim_start().starts_with(':') {
                given.named.push(name.clone());
                if n == commas.len() {
                    given.writing = Some(name);
                }
            } else if n < commas.len() && !text.is_empty() {
                given.positional += 1;
            }
        }
        given
    }
}

fn item(label: &str, kind: u8, detail: &str, doc: &str, rank: &str) -> Value {
    let mut it = json!({"label": label, "kind": kind, "sortText": format!("{rank}{label}")});
    if !detail.is_empty() {
        it["detail"] = json!(detail);
    }
    if !doc.is_empty() {
        it["documentation"] = json!({"kind": "markdown", "value": doc});
    }
    it
}

fn offered(m: &Member, rank: &str) -> Value {
    let kind = match m.kind {
        Kind::Function => 3,
        Kind::Method => 2,
        Kind::Field => 5,
        Kind::Type => 22,
        Kind::Value => 6,
        Kind::Service => 8,
    };
    // One line is all the room there is.
    let detail = m.text.split(" {\n").next().unwrap_or(&m.text);
    item(&m.name, kind, detail, &m.doc, rank)
}

/// The outline of one document. A cell of a notebook has its own.
pub fn symbols(source: &str) -> Option<Vec<Value>> {
    let tree = monty_syntax::parse(source).ok()?;
    let program = Program::document("", None, source.to_string());
    let symbol = |name: &str, kind: u8, pos: Pos, written: &str, children: Vec<Value>| {
        let (start, end) = program.whole_line(pos.line);
        let end = if pos.end > pos.line { program.whole_line(pos.end).1 } else { end };
        let at = program.at(pos.line, pos.col);
        let from = program.chars[at..end].windows(written.chars().count().max(1)).position(|w| w.iter().copied().eq(written.chars()));
        let (from, to) = from.map_or((start, end), |i| (at + i, at + i + written.chars().count()));
        json!({
            "name": if name.is_empty() { "test" } else { name },
            "kind": kind,
            "range": program.range(start.min(from), end).1,
            "selectionRange": program.range(from, to).1,
            "children": children,
        })
    };
    let ops = |sigs: Vec<&Signature>| sigs.into_iter().map(|s| symbol(&s.name, 6, s.pos, &s.name, Vec::new())).collect();
    let mut out = Vec::new();
    for s in &tree {
        match &s.kind {
            StmtKind::Test { name, .. } => out.push(symbol(name, 6, s.pos, &monty_syntax::format::string(name), Vec::new())),
            StmtKind::Service(def) => out.push(symbol(&def.name, 11, s.pos, &def.name, ops(def.ops.iter().collect()))),
            StmtKind::Layer(def) => {
                out.push(symbol(&def.name, 5, s.pos, &def.name, ops(def.ops.iter().map(|f| &f.sig).collect())))
            }
            StmtKind::LetPattern { pattern, .. } => {
                out.extend(pattern.names().into_iter().map(|name| symbol(name, 13, s.pos, name, Vec::new())));
            }
            StmtKind::LetPair { first, second, .. } => {
                out.extend([first, second].map(|name| symbol(name, 13, s.pos, name, Vec::new())));
            }
            kind => {
                let Some((name, what, _)) = describe(kind, &HashMap::new()).ok().flatten() else { continue };
                let number = match what {
                    "fn" | "native fn" => 12,
                    "type" | "native type" => 23,
                    _ => 13,
                };
                out.push(symbol(&name, number, s.pos, &name, Vec::new()));
            }
        }
    }
    Some(out)
}

/// Where every type is named, so a theme colours a declared one as it does a
/// built-in one.
pub fn types_named(good: &Analysis, uri: &str) -> Vec<u64> {
    let mut spots: Vec<(u64, u64, u64)> = Vec::new();
    for o in good.checked.occs.iter().filter(|o| o.kind == OccKind::Type) {
        let (here, range) = good.program.range(good.program.at(o.line, o.col), good.program.at(o.line, o.end));
        let number = |v: &Value| v.as_u64().unwrap_or(0);
        let (line, from, to) =
            (number(&range["start"]["line"]), number(&range["start"]["character"]), number(&range["end"]["character"]));
        if here == uri && to > from {
            spots.push((line, from, to - from));
        }
    }
    spots.sort_unstable();
    spots.dedup();
    let (mut data, mut line, mut col) = (Vec::new(), 0, 0);
    for (l, c, len) in spots {
        if l == line && c < col {
            continue;
        }
        data.extend([l - line, if l == line { c - col } else { c }, len, 0, 0]);
        (line, col) = (l, c);
    }
    data
}
