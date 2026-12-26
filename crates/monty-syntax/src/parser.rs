use crate::ast::*;
use crate::error::{Error, Result};
use crate::lexer::{lex, FPiece, Tok, Token};
use std::collections::HashMap;

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    /// Block nesting, so a test can be refused below the top level.
    depth: u32,
    loops: u32,
    /// The line of the brace that closed the last block.
    block_end: u32,
    next_id: NodeId,
    /// How many expressions, types, patterns and statements are open.
    nested: u32,
    layout: Option<Layout>,
    /// The lines of the record type read last, as `Layout::fields` holds them.
    field_lines: Vec<u32>,
}

/// Lines the tree has no room for, which the formatter needs to put a remark
/// back inside the brackets it was written in.
#[derive(Debug, Default)]
pub struct Layout {
    /// The line each expression ends on, by id.
    pub ends: Vec<u32>,
    /// The line of the brace that closes the first branch of the `if`
    /// statement at a line and column.
    pub branches: HashMap<(u32, u32), u32>,
    /// The line of each field and then of the closing brace, for the record
    /// type declared under the name at a line and column.
    pub fields: HashMap<(u32, u32), Vec<u32>>,
}

/// Everything that reads the tree recurses, so the depth of a tree is a
/// promise about the stack.
const MAX_NESTED: u32 = 1000;
/// `a + b + c` leans to the left, one level deeper with every operator.
const MAX_CHAIN: u32 = 50_000;
/// The names that carry on the expression before them.
pub(crate) const INFIX_WORDS: &[&str] = &["to", "near", "within", "where"];

const CHOICE: &str = "if ready { a } else { b }";

fn show(tok: &Tok) -> String {
    match tok {
        Tok::Num(n) | Tok::Dur(n) => format!("{n:?}"),
        Tok::Str(s) | Tok::Name(s) | Tok::Doc(s) => format!("'{s}'"),
        Tok::Kw(s) | Tok::Op(s) => format!("'{s}'"),
        Tok::FStr(_) => "a template string".into(),
        Tok::Eof => "the end of the file".into(),
    }
}

fn boxed(e: Expr) -> Box<Expr> {
    Box::new(e)
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        Self::from_id(toks, 0)
    }

    /// Ids continue from `next_id`, so several parses can share one id space.
    pub fn from_id(toks: Vec<Token>, next_id: NodeId) -> Self {
        Parser { toks, pos: 0, depth: 0, loops: 0, block_end: 0, next_id, nested: 0, layout: None, field_lines: Vec::new() }
    }

    pub fn next_id(&self) -> NodeId {
        self.next_id
    }

    fn peek_at(&self, k: usize) -> &Token {
        &self.toks[(self.pos + k).min(self.toks.len() - 1)]
    }

    fn peek(&self) -> &Token {
        self.peek_at(0)
    }

    fn line(&self) -> u32 {
        self.peek().line
    }

    fn here(&self) -> Pos {
        let t = self.peek();
        Pos { line: t.line, col: t.col, end: 0 }
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        self.pos += 1;
        t
    }

    fn op_at(&self, k: usize, op: &str) -> bool {
        matches!(self.peek_at(k).tok, Tok::Op(o) if o == op)
    }

    fn at_op(&self, op: &str) -> bool {
        self.op_at(0, op)
    }

    fn at_kw(&self, kw: &str) -> bool {
        matches!(self.peek().tok, Tok::Kw(k) if k == kw)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        let hit = self.at_op(op);
        if hit {
            self.pos += 1;
        }
        hit
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        let hit = self.at_kw(kw);
        if hit {
            self.pos += 1;
        }
        hit
    }

    /// Whether the next token sits on the line the last one ended on.
    fn same_line(&self) -> bool {
        self.pos > 0 && self.line() == self.toks[self.pos - 1].end
    }

    fn at_soft(&self, word: &str) -> bool {
        matches!(&self.peek().tok, Tok::Name(n) if n == word)
    }

    /// A soft keyword that opens a declaration: a name has to follow it on
    /// the same line, which no expression allows unless that name is itself
    /// an operator, as in `layer to 3`, or opens the `needs` of a signature
    /// that ends in one.
    fn at_soft_head(&self, word: &str) -> bool {
        self.at_soft(word)
            && matches!(&self.peek_at(1).tok, Tok::Name(n) if n != "needs" && !INFIX_WORDS.contains(&n.as_str()))
            && self.peek_at(1).line == self.line()
    }

    /// A soft keyword that opens a block. A brace on the next line is a record,
    /// and the word before it a name.
    fn at_soft_block(&self, word: &str) -> bool {
        self.at_soft(word) && self.op_at(1, "{") && self.peek_at(1).line == self.line()
    }

    /// A soft keyword that extends the expression before it, so it has to
    /// sit on that expression's line.
    fn at_infix(&self, word: &str) -> bool {
        self.at_soft(word) && self.same_line()
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T> {
        Err(Error::new(message, self.line()))
    }

    fn expect_op(&mut self, op: &str) -> Result<()> {
        if self.eat_op(op) {
            return Ok(());
        }
        match &self.peek().tok {
            Tok::Eof => self.fail(format!("expected '{op}' before the end of the file")),
            t => {
                let e = Error::new(format!("expected '{op}', found {}", show(t)), self.line());
                Err(match (op, t) {
                    ("{", Tok::Op(":")) => e.hint("braces round a block, if x > 0 { ... }"),
                    ("{", Tok::Kw("else")) => e.hint(CHOICE),
                    (",", Tok::Op("=>")) => e.hint("fn(x) => x + 1"),
                    (",", Tok::Kw("for")) => e.hint("xs.map(fn(x) => x * 2), and xs.filter(fn(x) => x > 0) to choose"),
                    _ => e,
                })
            }
        }
    }

    fn separator(&mut self, closer: &str) -> Result<()> {
        if self.peek().tok == Tok::Eof {
            return self.fail("unexpected end of file");
        }
        if !self.at_op(closer) {
            self.expect_op(",")?;
        }
        Ok(())
    }

    fn name(&mut self, what: &str) -> Result<(String, Pos)> {
        let pos = self.here();
        let line = pos.line;
        match self.next().tok {
            Tok::Name(n) => Ok((n, pos)),
            Tok::Kw(k) => Err(Error::new(format!("expected {what}, and '{k}' is a keyword"), line)),
            _ => Err(Error::new(format!("expected {what}"), line)),
        }
    }

    /// A field or member name. A keyword is fine here, since nothing else
    /// could stand in this position and `type` is a real column.
    fn field(&mut self, what: &str) -> Result<(String, Pos)> {
        let pos = self.here();
        match self.next().tok {
            Tok::Name(n) => Ok((n, pos)),
            Tok::Kw(k) => Ok((k.to_string(), pos)),
            _ => Err(Error::new(format!("expected {what}"), pos.line)),
        }
    }

    fn mk(&mut self, pos: Pos, kind: ExprKind) -> Expr {
        self.next_id += 1;
        if let Some(layout) = &mut self.layout {
            layout.ends.resize(self.next_id as usize, 0);
            layout.ends.push(self.toks[self.pos.clamp(1, self.toks.len()) - 1].end);
        }
        Expr { id: self.next_id, pos, kind }
    }

    /// Runs one level of the grammar. An error ends the parse, so only a
    /// level that succeeds has to be counted out again.
    fn nest<T>(&mut self, level: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.nested += 1;
        if self.nested > MAX_NESTED {
            return Err(Error::new(format!("this nests more than {MAX_NESTED} levels deep"), self.line())
                .hint("give an inner part a name of its own"));
        }
        let out = level(self)?;
        self.nested -= 1;
        Ok(out)
    }

    /// Counts one more operator onto a chain.
    fn link(&self, chain: &mut u32) -> Result<()> {
        *chain += 1;
        if *chain > MAX_CHAIN {
            return Err(Error::new(format!("one expression chains more than {MAX_CHAIN} operators"), self.line())
                .hint("put the values in a list, or name a part of it"));
        }
        Ok(())
    }

    // ── statements ─────────────────────────────────────────────────────

    pub fn program(&mut self) -> Result<Block> {
        let mut out = Vec::new();
        while self.peek().tok != Tok::Eof {
            out.push(self.statement()?);
        }
        Ok(out)
    }

    fn block(&mut self) -> Result<Block> {
        self.expect_op("{")?;
        self.depth += 1;
        let mut out = Vec::new();
        while !self.at_op("}") {
            if self.peek().tok == Tok::Eof {
                return self.fail("unterminated block");
            }
            out.push(self.statement()?);
        }
        self.depth -= 1;
        self.block_end = self.next().line;
        Ok(out)
    }

    fn doc(&mut self) -> Option<Doc> {
        let line = self.line();
        let mut parts = Vec::new();
        while let Tok::Doc(text) = &self.peek().tok {
            parts.push(text.clone());
            self.pos += 1;
        }
        (!parts.is_empty()).then(|| Doc { text: parts.join("\n"), line })
    }

    fn attributes(&mut self) -> Result<Vec<Attribute>> {
        let mut out = Vec::new();
        while self.at_op("@") {
            self.pos += 1;
            let (mut name, pos) = self.field("an attribute name after '@'")?;
            while self.eat_op(".") {
                name = format!("{name}.{}", self.field("a name after '.'")?.0);
            }
            let args = if self.at_op("(") { self.call_args()? } else { (vec![], vec![]) };
            out.push(Attribute { pos, name, args: args.0, named: args.1 });
        }
        Ok(out)
    }

    fn statement(&mut self) -> Result<Stmt> {
        self.nest(Self::statement_inner)
    }

    fn statement_inner(&mut self) -> Result<Stmt> {
        let doc = self.doc();
        let attrs = self.attributes()?;
        let mut stmt = self.bare_statement()?;
        use StmtKind::*;
        let documented = matches!(
            stmt.kind,
            Let { .. } | LetPattern { .. } | LetPair { .. } | Fn(_) | Type { .. } | NativeFn(_)
                | NativeType { .. } | Service(_) | Layer(_)
        );
        if let (Some(d), false) = (&doc, documented) {
            return Err(Error::new("a ## doc comment sits on a let, fn or type declaration", d.line)
                .hint("use # for a remark"));
        }
        if let (Some(a), false) = (attrs.first(), matches!(stmt.kind, Fn(_) | Type { .. } | Service(_) | Layer(_))) {
            return Err(Error::new(format!("@{} belongs above a fn, type, service or layer", a.name), a.pos.line));
        }
        match &mut stmt.kind {
            Fn(f) => {
                f.sig.doc = doc.clone();
                f.sig.attrs = attrs.clone();
            }
            NativeFn(sig) => sig.doc = doc.clone(),
            _ => {}
        }
        stmt.doc = doc;
        stmt.attrs = attrs;
        Ok(stmt)
    }

    fn bare_statement(&mut self) -> Result<Stmt> {
        let mut pos = self.here();
        let kind = match self.peek().tok {
            Tok::Kw("let") => return self.let_stmt(),
            Tok::Kw("fn") if !self.op_at(1, "(") => {
                self.pos += 1;
                let mut sig = self.signature("a function name")?;
                let (body, arrow) = self.fn_body()?;
                sig.pos.end = self.block_end;
                pos = sig.pos;
                StmtKind::Fn(Box::new(FnDef { sig, body, arrow }))
            }
            Tok::Kw("type") => {
                self.pos += 1;
                let (name, at) = self.name("a type name")?;
                pos = at;
                let tyvars = self.tyvars()?;
                if !tyvars.bounds.is_empty() {
                    return Err(Error::new("a type alias takes no bound on its parameters", at.line)
                        .hint("a bound only means something where the body can use it"));
                }
                self.expect_op("=")?;
                self.field_lines.clear();
                let ty = self.type_expr()?;
                if let Some(layout) = &mut self.layout {
                    layout.fields.insert((pos.line, pos.col), std::mem::take(&mut self.field_lines));
                }
                StmtKind::Type { name, tyvars: tyvars.names, ty }
            }
            Tok::Kw("foreign") => {
                let kind = self.foreign()?;
                pos.end = self.toks[self.pos - 1].line;
                kind
            }
            Tok::Kw("native") => return self.native(),
            Tok::Kw("use") => self.use_stmt()?,
            Tok::Kw("test") => {
                self.pos += 1;
                self.top_level(pos.line, "a test")?;
                let Tok::Str(name) = self.next().tok else {
                    return Err(Error::new("a test wants a plain name, ${} does not belong here", pos.line)
                        .hint("test \"it works\" { ... }"));
                };
                let mut cases = None;
                if self.eat_kw("for") {
                    let target = self.loop_target("a case variable")?;
                    if !self.eat_kw("in") {
                        return Err(Error::new("expected 'in' after a test's case variable", pos.line));
                    }
                    cases = Some((target, self.expression()?));
                }
                let body = self.block()?;
                pos.end = self.block_end;
                StmtKind::Test { name, cases, body }
            }
            Tok::Kw("assert") => {
                self.pos += 1;
                if self.at_soft_block("fails") {
                    self.pos += 1;
                    let body = self.block()?;
                    pos.end = self.block_end;
                    StmtKind::AssertFails(body)
                } else {
                    StmtKind::Assert(self.expression()?)
                }
            }
            Tok::Kw("if") => return self.if_stmt(),
            Tok::Kw("for") => {
                self.pos += 1;
                let target = self.loop_target("a loop variable")?;
                if !self.eat_kw("in") {
                    let e = Error::new("expected 'in' in for loop", target.pos.line);
                    return Err(match (&target.kind, &self.peek().tok, &self.peek_at(1).tok) {
                        (PatternKind::Bind(a), Tok::Op(","), Tok::Name(b)) => {
                            e.hint(format!("for ({a}, {b}) in pairs, where xs.zip(ys) or map.items() gives the pairs"))
                        }
                        _ => e,
                    });
                }
                let iter = self.expression()?;
                pos.line = target.pos.line;
                let body = self.loop_body()?;
                pos.end = self.block_end;
                StmtKind::For { target, iter, body }
            }
            Tok::Kw("while") => {
                self.pos += 1;
                let cond = self.expression()?;
                let body = self.loop_body()?;
                pos.end = self.block_end;
                StmtKind::While { cond, body }
            }
            Tok::Kw(word @ ("break" | "continue")) => {
                self.pos += 1;
                if self.loops == 0 {
                    return Err(Error::new(format!("{word} belongs inside a loop"), pos.line));
                }
                if word == "break" { StmtKind::Break } else { StmtKind::Continue }
            }
            Tok::Kw("yield") => {
                self.pos += 1;
                if self.block_ends() {
                    return Err(Error::new("yield wants a value", pos.line));
                }
                StmtKind::Yield(self.expression()?)
            }
            Tok::Kw("return") => {
                self.pos += 1;
                StmtKind::Return(if self.block_ends() { None } else { Some(self.expression()?) })
            }
            _ if self.at_soft_block("before") || self.at_soft_block("after") => {
                let before = self.at_soft("before");
                self.pos += 1;
                self.top_level(pos.line, if before { "'before'" } else { "'after'" })?;
                let body = self.block()?;
                pos.end = self.block_end;
                if before { StmtKind::Before(body) } else { StmtKind::After(body) }
            }
            _ if self.at_soft_head("service") => return self.service(),
            _ if self.at_soft_head("layer") => return self.layer(),
            _ => {
                if let Some(e) = self.borrowed_keyword() {
                    return Err(e);
                }
                let expr = self.expression()?;
                let assignable =
                    matches!(expr.kind, ExprKind::Name(_) | ExprKind::Index(..) | ExprKind::Attr(..));
                if assignable && self.eat_op("=") {
                    StmtKind::Assign { target: expr, value: self.expression()? }
                } else {
                    StmtKind::Expr(expr)
                }
            }
        };
        Ok(Self::stmt(pos, kind))
    }

    fn stmt(pos: Pos, kind: StmtKind) -> Stmt {
        Stmt { pos, kind, doc: None, attrs: Vec::new() }
    }

    fn top_level(&self, line: u32, what: &str) -> Result<()> {
        if self.depth > 0 {
            return Err(Error::new(format!("{what} belongs at the top level of a file"), line));
        }
        Ok(())
    }

    fn block_ends(&self) -> bool {
        self.at_op("}") || self.peek().tok == Tok::Eof
    }

    fn loop_body(&mut self) -> Result<Block> {
        self.loops += 1;
        let body = self.block();
        self.loops -= 1;
        body
    }

    fn let_stmt(&mut self) -> Result<Stmt> {
        let pos = self.here();
        self.pos += 1;
        if self.at_op("{") || self.at_op("[") || self.at_op("(") {
            let pattern = self.pattern(false)?;
            self.expect_op("=")?;
            return Ok(Self::stmt(pos, StmtKind::LetPattern { pattern, value: self.expression()? }));
        }
        let (name, pos) = self.name("a name after let")?;
        if self.eat_op(",") {
            let (second, at) = self.name("a second name after ','")?;
            self.expect_op("=")?;
            let value = self.expression()?;
            if !matches!(value.kind, ExprKind::As { optional: false, .. }) {
                return Err(Error::new("a two-name let takes an 'as' conversion", pos.line)
                    .hint("let orders, issues = raw as Order[], or let [a, b] = xs to unpack"));
            }
            return Ok(Self::stmt(pos, StmtKind::LetPair { first: name, second, second_col: at.col, value }));
        }
        let ty = if self.eat_op(":") { Some(self.type_expr()?) } else { None };
        self.expect_op("=")?;
        Ok(Self::stmt(pos, StmtKind::Let { name, ty, value: self.expression()? }))
    }

    /// `name[T](params) -> R needs { A }`, after the `fn`.
    fn signature(&mut self, what: &str) -> Result<Signature> {
        let (name, pos) = self.name(what)?;
        let tyvars = self.tyvars()?;
        self.expect_op("(")?;
        let params = self.params()?;
        let ret = if self.eat_op("->") { Some(self.type_expr()?) } else { None };
        let needs = self.needs()?;
        Ok(Signature { pos, name, tyvars, params, ret, needs, doc: None, attrs: vec![] })
    }

    fn needs(&mut self) -> Result<Option<Vec<(String, Pos)>>> {
        if !(self.at_soft("needs") && self.op_at(1, "{")) {
            return Ok(None);
        }
        self.pos += 2;
        let mut out = Vec::new();
        while !self.at_op("}") {
            out.push(self.dotted("a service name")?);
            self.separator("}")?;
        }
        self.pos += 1;
        Ok(Some(out))
    }

    fn dotted(&mut self, what: &str) -> Result<(String, Pos)> {
        let (mut name, pos) = self.name(what)?;
        while self.at_op(".") && matches!(self.peek_at(1).tok, Tok::Name(_)) {
            self.pos += 1;
            name = format!("{name}.{}", self.name(what)?.0);
        }
        Ok((name, pos))
    }

    fn service(&mut self) -> Result<Stmt> {
        let at = self.line();
        self.pos += 1;
        self.top_level(at, "a service")?;
        let (name, mut pos) = self.name("a service name")?;
        let default = if self.at_soft("default") {
            self.pos += 1;
            Some(self.dotted("a layer name after 'default'")?.0)
        } else {
            None
        };
        self.expect_op("{")?;
        let mut ops = Vec::new();
        while !self.at_op("}") {
            let doc = self.doc();
            let attrs = self.attributes()?;
            if !self.eat_kw("fn") {
                return self.fail("a service holds fn signatures");
            }
            let mut sig = self.signature("an operation name")?;
            if self.at_op("{") || self.at_op("=>") {
                return Err(Error::new("a service operation has no body", sig.pos.line)
                    .hint(format!("layer Live: {name} {{ fn {}(...) {{ ... }} }}", sig.name)));
            }
            sig.doc = doc;
            sig.attrs = attrs;
            ops.push(sig);
        }
        pos.end = self.next().line;
        Ok(Self::stmt(pos, StmtKind::Service(Box::new(ServiceDef { name, default, ops }))))
    }

    fn layer(&mut self) -> Result<Stmt> {
        let at = self.line();
        self.pos += 1;
        self.top_level(at, "a layer")?;
        let (name, mut pos) = self.name("a layer name")?;
        let params = if self.eat_op("(") { self.params()? } else { vec![] };
        self.expect_op(":")?;
        let service = self.dotted("the service this layer answers")?.0;
        self.expect_op("{")?;
        self.depth += 1;
        let (mut state, mut ops) = (Vec::new(), Vec::new());
        while !self.at_op("}") {
            let stmt = self.statement()?;
            match stmt.kind {
                StmtKind::Fn(f) => ops.push(*f),
                StmtKind::Let { .. } | StmtKind::LetPattern { .. } => state.push(stmt),
                _ => return Err(Error::new("a layer holds let and fn declarations", stmt.pos.line)),
            }
        }
        self.depth -= 1;
        pos.end = self.next().line;
        Ok(Self::stmt(pos, StmtKind::Layer(Box::new(LayerDef { name, service, params, state, ops }))))
    }

    fn native(&mut self) -> Result<Stmt> {
        let line = self.line();
        self.pos += 1;
        self.top_level(line, "a native declaration")?;
        if self.eat_kw("type") {
            let (name, pos) = self.name("a type name after 'native type'")?;
            return Ok(Self::stmt(pos, StmtKind::NativeType { name }));
        }
        if !self.eat_kw("fn") {
            return Err(Error::new("native declares a type or a function", line)
                .hint("native fn open(path: str) -> Db"));
        }
        let sig = self.signature("a function name")?;
        Ok(Self::stmt(sig.pos, StmtKind::NativeFn(Box::new(sig))))
    }

    fn use_stmt(&mut self) -> Result<StmtKind> {
        let line = self.line();
        self.pos += 1;
        self.top_level(line, "a use")?;
        let Tok::Str(path) = self.next().tok else {
            return Err(Error::new("a use wants a plain path, ${} does not belong here", line)
                .hint("use \"packages/sqlite\" as sqlite"));
        };
        let alias = if self.eat_kw("as") {
            self.name("a namespace after 'as'")?.0
        } else {
            default_alias(&path)
        };
        Ok(StmtKind::Use { path, alias })
    }

    fn if_stmt(&mut self) -> Result<Stmt> {
        self.nest(Self::if_stmt_inner)
    }

    fn if_stmt_inner(&mut self) -> Result<Stmt> {
        let mut pos = self.here();
        self.pos += 1;
        let cond = self.expression()?;
        let then = self.block()?;
        pos.end = self.block_end;
        if let Some(layout) = &mut self.layout {
            layout.branches.insert((pos.line, pos.col), self.block_end);
        }
        let mut other = None;
        if self.eat_kw("else") {
            if self.at_kw("if") {
                let nested = self.if_stmt()?;
                pos.end = nested.pos.end;
                other = Some(vec![nested]);
            } else {
                other = Some(self.block()?);
                pos.end = self.block_end;
            }
        }
        Ok(Self::stmt(pos, StmtKind::If { cond, then, other }))
    }

    fn loop_target(&mut self, what: &str) -> Result<Pattern> {
        if self.at_op("{") || self.at_op("[") || self.at_op("(") {
            return self.pattern(false);
        }
        let (name, pos) = self.name(what)?;
        Ok(Pattern { pos, kind: PatternKind::Bind(name) })
    }

    fn fn_body(&mut self) -> Result<(Block, bool)> {
        let pos = self.here();
        if self.eat_op("=>") {
            let value = self.expression()?;
            self.block_end = 0;
            return Ok((vec![Self::stmt(pos, StmtKind::Return(Some(value)))], true));
        }
        // A function body starts its own loops, so a break in a closure
        // cannot reach the loop the closure was written in.
        let loops = std::mem::take(&mut self.loops);
        let body = self.block();
        self.loops = loops;
        Ok((body?, false))
    }

    fn params(&mut self) -> Result<Vec<Param>> {
        let mut out: Vec<Param> = Vec::new();
        while !self.at_op(")") {
            if self.at_op("{") || self.at_op("[") || self.at_op("(") {
                let pattern = self.pattern(false)?;
                self.expect_op(":")?;
                let ty = Some(self.type_expr()?);
                out.push(Param { pos: pattern.pos, name: String::new(), ty, default: None, pattern: Some(pattern) });
            } else {
                let (name, pos) = self.name("a parameter name")?;
                let ty = if self.eat_op(":") { Some(self.type_expr()?) } else { None };
                let default = if self.eat_op("=") { Some(self.expression()?) } else { None };
                if default.is_none() && out.iter().any(|p| p.default.is_some()) {
                    return Err(Error::new(
                        format!("parameter '{name}' without a default follows one with a default"),
                        pos.line,
                    ));
                }
                out.push(Param { pos, name, ty, default, pattern: None });
            }
            self.separator(")")?;
        }
        self.pos += 1;
        Ok(out)
    }

    // ── foreign blocks ─────────────────────────────────────────────────

    fn foreign(&mut self) -> Result<StmtKind> {
        let line = self.line();
        self.pos += 1;
        self.top_level(line, "a foreign block")?;
        let Tok::Str(lib) = self.next().tok else {
            return Err(Error::new("a foreign block names its library plainly, ${} does not belong here", line)
                .hint("foreign \"sqlite3\" { ... }"));
        };
        self.expect_op("{")?;
        let mut structs: Vec<(String, Vec<(String, CType)>)> = Vec::new();
        let mut decls = Vec::new();
        while !self.at_op("}") {
            if self.peek().tok == Tok::Eof {
                return Err(Error::new("unterminated foreign block", line));
            }
            if self.at_kw("type") {
                return self.fail("a C struct is declared with 'struct'");
            }
            let at = self.line();
            if self.at_soft("struct") {
                self.pos += 1;
                let (name, mut pos) = self.name("a struct name")?;
                pos.line = at;
                self.expect_op("{")?;
                let mut fields = Vec::new();
                while !self.at_op("}") {
                    let (field, _) = self.field("a field name")?;
                    self.expect_op(":")?;
                    fields.push((field, self.ctype(&structs)?));
                    self.separator("}")?;
                }
                self.pos += 1;
                structs.push((name.clone(), fields.clone()));
                decls.push(ForeignDecl::Struct { pos, name, fields });
            } else if self.eat_kw("fn") {
                let (name, mut pos) = self.name("a C function name")?;
                pos.line = at;
                let (params, ret) = self.csignature(&structs)?;
                decls.push(ForeignDecl::Fn { pos, name, params, ret });
            } else {
                return self.fail("a foreign block holds struct and fn declarations");
            }
        }
        self.pos += 1;
        Ok(StmtKind::Foreign { lib, decls })
    }

    #[allow(clippy::type_complexity)]
    fn csignature(&mut self, structs: &[(String, Vec<(String, CType)>)]) -> Result<(Vec<(String, CType)>, CType)> {
        self.expect_op("(")?;
        let mut params = Vec::new();
        while !self.at_op(")") {
            let labelled = matches!(self.peek().tok, Tok::Name(_) | Tok::Kw(_)) && self.op_at(1, ":");
            let label = if labelled {
                let (name, _) = self.field("a parameter name")?;
                self.pos += 1;
                name
            } else {
                String::new()
            };
            params.push((label, self.ctype(structs)?));
            self.separator(")")?;
        }
        self.pos += 1;
        let ret = if self.eat_op("->") { self.ctype(structs)? } else { CType::Scalar("nil".into()) };
        Ok((params, ret))
    }

    fn ctype(&mut self, structs: &[(String, Vec<(String, CType)>)]) -> Result<CType> {
        if self.eat_kw("fn") {
            let (params, ret) = self.nest(|p| p.csignature(structs))?;
            return Ok(CType::Callback(params.into_iter().map(|(_, t)| t).collect(), Box::new(ret)));
        }
        let (name, _) = self.field("a C type")?;
        Ok(match structs.iter().rev().find(|(n, _)| *n == name) {
            Some((_, fields)) => CType::Struct(name, fields.clone()),
            None => CType::Scalar(name),
        })
    }

    // ── patterns ───────────────────────────────────────────────────────

    fn pattern(&mut self, refutable: bool) -> Result<Pattern> {
        self.nest(|p| p.pattern_inner(refutable))
    }

    fn pattern_inner(&mut self, refutable: bool) -> Result<Pattern> {
        let first = self.pattern_base(refutable)?;
        if refutable && self.at_kw("or") {
            let pos = first.pos;
            let mut options = vec![first];
            while self.eat_kw("or") {
                options.push(self.pattern_base(true)?);
            }
            return Ok(Pattern { pos, kind: PatternKind::Or(options) });
        }
        Ok(first)
    }

    fn pattern_base(&mut self, refutable: bool) -> Result<Pattern> {
        let pos = self.here();
        let tok = self.peek().tok.clone();
        let literal = match &tok {
            Tok::Num(n) => Some(Lit::Num(*n)),
            Tok::Dur(n) => Some(Lit::Dur(*n)),
            Tok::Str(s) => Some(Lit::Str(s.clone())),
            Tok::Kw("true") => Some(Lit::Bool(true)),
            Tok::Kw("false") => Some(Lit::Bool(false)),
            Tok::Op("-") if refutable => match self.peek_at(1).tok {
                Tok::Num(n) => Some(Lit::Num(-n)),
                Tok::Dur(n) => Some(Lit::Dur(-n)),
                _ => None,
            },
            _ => None,
        };
        if !refutable && (literal.is_some() || tok == Tok::Kw("missing")) {
            return Err(Error::new("a pattern here must bind; literals only match in a match", pos.line)
                .hint("match x { 0 => ... }"));
        }
        if let Some(lit) = literal {
            self.pos += if tok == Tok::Op("-") { 2 } else { 1 };
            return Ok(Pattern { pos, kind: PatternKind::Lit(lit) });
        }
        let kind = match tok {
            Tok::Kw("missing") => {
                self.pos += 1;
                PatternKind::Missing
            }
            Tok::Name(n) => {
                self.pos += 1;
                if refutable && n == "_" { PatternKind::Wild } else { PatternKind::Bind(n) }
            }
            Tok::Op("{") => self.record_pattern(refutable)?,
            Tok::Op("[") => self.list_pattern(refutable)?,
            Tok::Op("(") => {
                self.pos += 1;
                let mut items = Vec::new();
                while !self.at_op(")") {
                    items.push(self.pattern(refutable)?);
                    self.separator(")")?;
                }
                self.pos += 1;
                if items.len() < 2 {
                    return Err(Error::new("a tuple pattern wants at least two positions", pos.line));
                }
                PatternKind::Tuple(items)
            }
            _ => return Err(Error::new("expected a pattern", pos.line)),
        };
        Ok(Pattern { pos, kind })
    }

    fn rest(&mut self, closer: &str) -> Result<Rest> {
        let line = self.line();
        self.pos += 1;
        let (name, pos) = self.name("a name after '...'")?;
        if !self.at_op(closer) {
            return Err(Error::new("'...' gathers the rest, so it comes last", line));
        }
        Ok(Rest { pos, name })
    }

    fn record_pattern(&mut self, refutable: bool) -> Result<PatternKind> {
        let line = self.line();
        self.pos += 1;
        let (mut fields, mut rest) = (Vec::new(), None);
        while !self.at_op("}") {
            if self.at_op("...") {
                rest = Some(self.rest("}")?);
                break;
            }
            let (name, pos) = self.field("a field name")?;
            let sub = if self.eat_op(":") {
                self.pattern(refutable)?
            } else {
                Pattern { pos, kind: PatternKind::Bind(name.clone()) }
            };
            fields.push((name, sub));
            self.separator("}")?;
        }
        self.expect_op("}")?;
        if fields.is_empty() && rest.is_none() {
            return Err(Error::new("an empty record pattern binds nothing", line));
        }
        Ok(PatternKind::Record(fields, rest))
    }

    fn list_pattern(&mut self, refutable: bool) -> Result<PatternKind> {
        let line = self.line();
        self.pos += 1;
        let (mut items, mut rest) = (Vec::new(), None);
        while !self.at_op("]") {
            if self.at_op("...") {
                rest = Some(self.rest("]")?);
                break;
            }
            items.push(self.pattern(refutable)?);
            self.separator("]")?;
        }
        self.expect_op("]")?;
        // Refutably, [] names the empty list, so only a let refuses it.
        if items.is_empty() && rest.is_none() && !refutable {
            return Err(Error::new("an empty list pattern binds nothing", line));
        }
        Ok(PatternKind::List(items, rest))
    }

    // ── types ──────────────────────────────────────────────────────────

    fn tyvars(&mut self) -> Result<TyVars> {
        let mut out = TyVars::default();
        if !self.eat_op("[") {
            return Ok(out);
        }
        while !self.at_op("]") {
            let (name, _) = self.name("a type parameter name")?;
            if self.eat_op(":") {
                let (bound, pos) = self.name("a bound")?;
                if !["ord", "lit", "nums", "numeric"].contains(&bound.as_str()) {
                    return Err(Error::new(format!("'{bound}' is not a bound"), pos.line)
                        .hint("'ord' is a type with an order, 'lit' one written-out string, 'nums' a num[] or Column[num], 'numeric' a num, Dist[num] or Column[num]"));
                }
                out.bounds.push((name.clone(), bound));
            }
            out.names.push(name);
            self.separator("]")?;
        }
        self.pos += 1;
        if out.names.is_empty() {
            return self.fail("an empty type parameter list");
        }
        Ok(out)
    }

    pub fn type_expr(&mut self) -> Result<TypeExpr> {
        self.nest(Self::type_expr_inner)
    }

    fn type_expr_inner(&mut self) -> Result<TypeExpr> {
        let first = self.type_and()?;
        if let (TypeExpr::Lit(a), true) = (&first, self.at_op("|")) {
            let error = Error::new("'or' goes between literal types, not '|'", self.line());
            let shown = |l: &Lit| match l {
                Lit::Num(n) | Lit::Dur(n) => n.to_string(),
                Lit::Str(s) => format!("{s:?}"),
                Lit::Bool(b) => b.to_string(),
            };
            return Err(match &self.peek_at(1).tok {
                Tok::Num(n) => error.hint(format!("{} or {n}", shown(a))),
                Tok::Str(s) => error.hint(format!("{} or {s:?}", shown(a))),
                _ => error,
            });
        }
        if !self.at_kw("or") {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat_kw("or") {
            members.push(self.type_and()?);
        }
        let line = self.line();
        let mut lits = Vec::new();
        for m in members {
            let TypeExpr::Lit(lit) = m else {
                return Err(Error::new("only literal types can form an 'or' union", line)
                    .hint("type Currency = \"USD\" or \"AUD\" or \"EUR\""));
            };
            lits.push(lit);
        }
        let kind = std::mem::discriminant(&lits[0]);
        if lits.iter().any(|l| std::mem::discriminant(l) != kind) {
            return Err(Error::new("an 'or' union must mix one kind of literal", line));
        }
        Ok(TypeExpr::Union(lits))
    }

    fn type_and(&mut self) -> Result<TypeExpr> {
        let mut left = self.type_constrained()?;
        let mut chain = 0;
        while self.eat_op("&") {
            self.link(&mut chain)?;
            left = TypeExpr::And(Box::new(left), Box::new(self.type_constrained()?));
        }
        Ok(left)
    }

    fn type_constrained(&mut self) -> Result<TypeExpr> {
        let mut base = self.type_postfix()?;
        if self.at_kw("in") {
            base = self.type_membership(base)?;
        }
        if !self.at_infix("where") {
            return Ok(base);
        }
        let line = self.line();
        self.pos += 1;
        let fits = match &base {
            TypeExpr::List(_) | TypeExpr::Quantity(_) => true,
            TypeExpr::Named(n, _) => {
                n.contains('.') || !BUILTIN_TYPES.contains(&n.as_str()) || matches!(n.as_str(), "num" | "str" | "bool" | "dur")
            }
            _ => false,
        };
        if let TypeExpr::Opt(inner) = &base {
            let name = if let TypeExpr::Named(n, _) = &**inner { n } else { "T" };
            return Err(Error::new("where constrains a value, and this one may be missing", line)
                .hint(format!("({name} where ...)?")));
        }
        if !fits {
            return Err(Error::new("where constrains num, str, bool, dur or a list", line));
        }
        Ok(TypeExpr::Refined(Box::new(base), boxed(self.expression()?)))
    }

    fn type_membership(&mut self, base: TypeExpr) -> Result<TypeExpr> {
        let line = self.line();
        self.pos += 1;
        let want = match &base {
            TypeExpr::Named(n, _) if matches!(n.as_str(), "num" | "str" | "bool") => n.clone(),
            _ => return Err(Error::new("a membership type starts from num, str or bool", line)),
        };
        self.expect_op("[")?;
        let mut members = Vec::new();
        while !self.at_op("]") {
            let at = self.line();
            let lit = match self.next().tok {
                Tok::Num(n) => Lit::Num(n),
                Tok::Str(s) => Lit::Str(s),
                Tok::Kw(b @ ("true" | "false")) => Lit::Bool(b == "true"),
                _ => return Err(Error::new("a membership type lists literal values", at)),
            };
            let kind = match lit {
                Lit::Num(_) => "num",
                Lit::Str(_) => "str",
                _ => "bool",
            };
            if kind != want {
                return Err(Error::new(format!("a {kind} is not a {want}, and the base type is {want}"), line));
            }
            members.push(lit);
            self.separator("]")?;
        }
        self.pos += 1;
        if members.is_empty() {
            return Err(Error::new("a membership type wants at least one value", line));
        }
        Ok(TypeExpr::Union(members))
    }

    fn type_postfix(&mut self) -> Result<TypeExpr> {
        let mut base = self.type_base()?;
        let mut levels = 0;
        loop {
            // As after an expression, a ? or [ on a fresh line is a new
            // statement.
            if !self.same_line() {
                return Ok(base);
            }
            levels += 1;
            if self.nested + levels > MAX_NESTED {
                return self.fail(format!("this nests more than {MAX_NESTED} levels deep"));
            }
            if self.eat_op("?") {
                base = TypeExpr::Opt(Box::new(base));
            } else if self.at_op("[") && self.op_at(1, "]") {
                self.pos += 2;
                base = TypeExpr::List(Box::new(base));
            } else {
                return Ok(base);
            }
        }
    }

    fn type_base(&mut self) -> Result<TypeExpr> {
        let pos = self.here();
        let tok = self.next().tok;
        Ok(match tok {
            Tok::Num(n) => TypeExpr::Lit(Lit::Num(n)),
            Tok::Str(s) => TypeExpr::Lit(Lit::Str(s)),
            Tok::Kw(b @ ("true" | "false")) => TypeExpr::Lit(Lit::Bool(b == "true")),
            Tok::Name(mut name) => {
                while self.at_op(".") && matches!(self.peek_at(1).tok, Tok::Name(_)) {
                    self.pos += 1;
                    name = format!("{name}.{}", self.name("a type name")?.0);
                }
                let applied = self.at_op("[") && self.same_line() && !self.op_at(1, "]");
                if name == "num" && applied {
                    self.unit()?
                } else if applied {
                    self.pos += 1;
                    let mut args = vec![self.type_expr()?];
                    while self.eat_op(",") {
                        args.push(self.type_expr()?);
                    }
                    self.expect_op("]")?;
                    TypeExpr::App(name, args, pos)
                } else {
                    TypeExpr::Named(name, pos)
                }
            }
            Tok::Kw("fn") => {
                self.expect_op("(")?;
                let mut params = Vec::new();
                while !self.at_op(")") {
                    params.push(self.type_expr()?);
                    self.separator(")")?;
                }
                self.pos += 1;
                self.expect_op("->")?;
                TypeExpr::Fn(params, Box::new(self.type_expr()?))
            }
            Tok::Op("{") => self.record_type()?,
            Tok::Op("(") => {
                let mut parts = vec![self.type_expr()?];
                while self.eat_op(",") {
                    parts.push(self.type_expr()?);
                }
                self.expect_op(")")?;
                if parts.len() == 1 { parts.remove(0) } else { TypeExpr::Tuple(parts) }
            }
            other => return Err(Error::new(format!("expected a type, found {}", show(&other)), pos.line)),
        })
    }

    /// The brackets of `num[m/s^2]`. Each `/` divides by the one name after
    /// it, and 1 stands where nothing is on top, as in `num[1/s]`.
    fn unit(&mut self) -> Result<TypeExpr> {
        self.expect_op("[")?;
        let mut factors = Vec::new();
        let mut sign = 1;
        loop {
            let line = self.line();
            match self.next().tok {
                Tok::Num(1.0) if factors.is_empty() && sign == 1 && self.at_op("/") => {}
                Tok::Name(name) => {
                    let power = self.unit_power()?;
                    factors.push((name, sign * power));
                }
                other => {
                    return Err(Error::new(format!("expected a unit, found {}", show(&other)), line)
                        .hint("num[m], num[m/s^2], num[1/s]"))
                }
            }
            if self.eat_op("]") {
                return Ok(TypeExpr::Quantity(factors));
            }
            sign = if self.eat_op("*") {
                1
            } else if self.eat_op("/") {
                -1
            } else {
                return self.fail(format!("expected * or / between units, found {}", show(&self.peek().tok)));
            };
        }
    }

    fn unit_power(&mut self) -> Result<i32> {
        if !self.eat_op("^") {
            return Ok(1);
        }
        let line = self.line();
        match self.next().tok {
            Tok::Num(n) if n >= 1.0 && n.fract() == 0.0 && n <= 99.0 => Ok(n as i32),
            _ => Err(Error::new("a unit's power is a whole number from 1 to 99", line)),
        }
    }

    fn record_type(&mut self) -> Result<TypeExpr> {
        let mut fields: Vec<TypeField> = Vec::new();
        let mut lines = Vec::new();
        while !self.at_op("}") {
            let (name, pos) = self.field("a field name")?;
            self.expect_op(":")?;
            let ty = self.type_expr()?;
            let mut default = None;
            if self.at_op("=") {
                let line = self.line();
                self.pos += 1;
                if matches!(ty, TypeExpr::Opt(_)) {
                    return Err(Error::new(format!("field '{name}' cannot be both optional and defaulted"), line)
                        .hint("a field with a default is never missing; drop the ?"));
                }
                default = Some(self.literal_default(&name)?);
            }
            if fields.iter().any(|f| f.name == name) {
                return Err(Error::new(format!("field '{name}' is declared twice"), pos.line));
            }
            fields.push(TypeField { name, ty, default });
            lines.push(pos.line);
            self.separator("}")?;
        }
        lines.push(self.line());
        self.field_lines = lines;
        self.pos += 1;
        Ok(TypeExpr::Record(fields))
    }

    fn literal_default(&mut self, field: &str) -> Result<Lit> {
        let line = self.line();
        let negate = self.eat_op("-");
        match self.next().tok {
            Tok::Num(n) => Ok(Lit::Num(if negate { -n } else { n })),
            Tok::Dur(n) if !negate => Ok(Lit::Dur(n)),
            Tok::Str(s) if !negate => Ok(Lit::Str(s)),
            Tok::Kw(b @ ("true" | "false")) if !negate => Ok(Lit::Bool(b == "true")),
            _ => Err(Error::new(format!("the default for '{field}' must be a literal"), line)),
        }
    }

    // ── expressions, loosest first ─────────────────────────────────────

    fn binary(&mut self, op: BinOp, pos: Pos, left: Expr, right: Expr) -> Expr {
        self.mk(pos, ExprKind::Binary(op, boxed(left), boxed(right)))
    }

    pub fn expression(&mut self) -> Result<Expr> {
        self.nest(Self::expression_inner)
    }

    fn expression_inner(&mut self) -> Result<Expr> {
        let mut left = self.or_expr()?;
        let mut chain = 0;
        while self.at_op("|") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.or_expr()?;
            left = self.binary(BinOp::Bar, pos, left, right);
        }
        Ok(left)
    }

    fn or_expr(&mut self) -> Result<Expr> {
        let mut left = self.and_expr()?;
        let mut chain = 0;
        while self.at_kw("or") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.and_expr()?;
            left = self.binary(BinOp::Or, pos, left, right);
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Expr> {
        let mut left = self.conf_expr()?;
        let mut chain = 0;
        while self.at_kw("and") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.conf_expr()?;
            left = self.binary(BinOp::And, pos, left, right);
        }
        Ok(left)
    }

    fn conf_expr(&mut self) -> Result<Expr> {
        let mut left = self.not_expr()?;
        let mut chain = 0;
        // An @ on a fresh line opens an attribute, not a confidence.
        while self.at_op("@") && self.same_line() {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.not_expr()?;
            left = self.binary(BinOp::At, pos, left, right);
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> Result<Expr> {
        let pos = self.here();
        if self.eat_kw("not") {
            let inner = self.nest(Self::not_expr)?;
            return Ok(self.mk(pos, ExprKind::Unary(UnOp::Not, boxed(inner))));
        }
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Expr> {
        let mut left = self.bit_xor()?;
        let mut chain = 0;
        loop {
            let pos = self.here();
            let op = match self.peek().tok {
                Tok::Op("==") => BinOp::Eq,
                Tok::Op("!=") => BinOp::Ne,
                Tok::Op("<") => BinOp::Lt,
                Tok::Op("<=") => BinOp::Le,
                Tok::Op(">") => BinOp::Gt,
                Tok::Op(">=") => BinOp::Ge,
                Tok::Kw("in") => BinOp::In,
                _ if self.at_infix("near") => {
                    self.pos += 1;
                    self.link(&mut chain)?;
                    let right = self.bit_xor()?;
                    let within = if self.at_infix("within") {
                        self.pos += 1;
                        Some(boxed(self.bit_xor()?))
                    } else {
                        None
                    };
                    left = self.mk(pos, ExprKind::Near { left: boxed(left), right: boxed(right), within });
                    continue;
                }
                _ => return Ok(left),
            };
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.bit_xor()?;
            left = self.binary(op, pos, left, right);
        }
    }

    fn bit_xor(&mut self) -> Result<Expr> {
        let mut left = self.bit_and()?;
        let mut chain = 0;
        while self.at_op("^") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.bit_and()?;
            left = self.binary(BinOp::BitXor, pos, left, right);
        }
        Ok(left)
    }

    fn bit_and(&mut self) -> Result<Expr> {
        let mut left = self.coalesce()?;
        let mut chain = 0;
        while self.at_op("&") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.coalesce()?;
            left = self.binary(BinOp::BitAnd, pos, left, right);
        }
        Ok(left)
    }

    fn coalesce(&mut self) -> Result<Expr> {
        let left = self.similarity()?;
        let pos = self.here();
        if self.eat_op("??") {
            let right = self.nest(Self::coalesce)?;
            return Ok(self.binary(BinOp::Coalesce, pos, left, right));
        }
        Ok(left)
    }

    fn similarity(&mut self) -> Result<Expr> {
        let mut left = self.estimate()?;
        let mut chain = 0;
        while self.at_op("~") {
            let pos = self.here();
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.estimate()?;
            left = self.binary(BinOp::Like, pos, left, right);
        }
        Ok(left)
    }

    fn estimate(&mut self) -> Result<Expr> {
        let left = self.shift()?;
        if !self.at_infix("to") {
            return Ok(left);
        }
        let pos = self.here();
        self.pos += 1;
        let right = self.shift()?;
        if self.at_infix("to") {
            return self.fail("'to' does not chain, write one range");
        }
        Ok(self.binary(BinOp::To, pos, left, right))
    }

    fn shift(&mut self) -> Result<Expr> {
        let mut left = self.additive()?;
        let mut chain = 0;
        loop {
            let pos = self.here();
            let op = match self.peek().tok {
                Tok::Op("<<") => BinOp::Shl,
                Tok::Op(">>") => BinOp::Shr,
                _ => return Ok(left),
            };
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.additive()?;
            left = self.binary(op, pos, left, right);
        }
    }

    fn additive(&mut self) -> Result<Expr> {
        let mut left = self.multiplicative()?;
        let mut chain = 0;
        loop {
            let pos = self.here();
            let op = match self.peek().tok {
                Tok::Op("+") => BinOp::Add,
                Tok::Op("-") => BinOp::Sub,
                _ => return Ok(left),
            };
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.multiplicative()?;
            left = self.binary(op, pos, left, right);
        }
    }

    fn multiplicative(&mut self) -> Result<Expr> {
        let mut left = self.unary()?;
        let mut chain = 0;
        loop {
            let pos = self.here();
            let op = match self.peek().tok {
                Tok::Op("*") => BinOp::Mul,
                Tok::Op("/") => BinOp::Div,
                Tok::Op("%") => BinOp::Rem,
                _ => return Ok(left),
            };
            self.pos += 1;
            self.link(&mut chain)?;
            let right = self.unary()?;
            left = self.binary(op, pos, left, right);
        }
    }

    fn unary(&mut self) -> Result<Expr> {
        let pos = self.here();
        let op = match self.peek().tok {
            Tok::Op("-") => UnOp::Neg,
            Tok::Op("~") => UnOp::BitNot,
            _ => return self.power(),
        };
        self.pos += 1;
        let inner = self.nest(Self::unary)?;
        Ok(self.mk(pos, ExprKind::Unary(op, boxed(inner))))
    }

    /// `**` binds tighter than a minus on its left and looser than one on its
    /// right, so -x ** 2 is -(x ** 2) and x ** -1 needs no brackets.
    fn power(&mut self) -> Result<Expr> {
        let base = self.postfix()?;
        let pos = self.here();
        if !self.eat_op("**") {
            return Ok(base);
        }
        let exponent = self.nest(Self::unary)?;
        Ok(self.binary(BinOp::Pow, pos, base, exponent))
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut node = self.primary()?;
        let mut chain = 0;
        loop {
            self.link(&mut chain)?;
            let pos = self.here();
            // A line that opens with ( or [ is a new statement, not the
            // tail of the one above it.
            let same_line = self.same_line();
            match self.peek().tok {
                Tok::Op("(" | "[") if !same_line => return Ok(node),
                Tok::Op("(") => {
                    let (positional, named) = self.call_args()?;
                    let args = Args { positional, named, piped: Pipe::None };
                    node = self.mk(pos, ExprKind::Call(boxed(node), args));
                }
                Tok::Op(dot @ ("." | "?.")) => {
                    self.pos += 1;
                    if dot == "?." {
                        node = self.mk(pos, ExprKind::Maybe(boxed(node)));
                    }
                    let (name, pos) = self.field("a name after '.'")?;
                    node = if self.at_op("(") && self.same_line() {
                        let (positional, named) = self.call_args()?;
                        let args = Args { positional, named, piped: Pipe::None };
                        self.mk(pos, ExprKind::Method(boxed(node), name, args))
                    } else {
                        self.mk(pos, ExprKind::Attr(boxed(node), name))
                    };
                }
                Tok::Op("[") => {
                    self.pos += 1;
                    node = self.subscript(node, pos)?;
                }
                Tok::Op("|>") => {
                    self.pos += 1;
                    node = self.pipe_target(node)?;
                }
                Tok::Kw("as") => {
                    self.pos += 1;
                    let optional = self.eat_op("?");
                    let ty = self.type_expr()?;
                    node = self.mk(pos, ExprKind::As { expr: boxed(node), ty, optional });
                }
                _ => return Ok(node),
            }
        }
    }

    fn subscript(&mut self, node: Expr, pos: Pos) -> Result<Expr> {
        let first = self.axis()?;
        if self.eat_op(",") {
            let second = self.axis()?;
            self.expect_op("]")?;
            return Ok(self.mk(pos, ExprKind::Pick(boxed(node), Box::new(first), Box::new(second))));
        }
        self.expect_op("]")?;
        let kind = match first {
            Axis::At(key) => ExprKind::Index(boxed(node), boxed(key)),
            Axis::Span(a, b) => ExprKind::Slice(boxed(node), a.map(boxed), b.map(boxed)),
        };
        Ok(self.mk(pos, kind))
    }

    fn axis(&mut self) -> Result<Axis> {
        let start = if self.at_op(":") { None } else { Some(self.expression()?) };
        if !self.eat_op(":") {
            return Ok(Axis::At(start.expect("a key without a colon was parsed above")));
        }
        let open = self.at_op("]") || self.at_op(",");
        let stop = if open { None } else { Some(self.expression()?) };
        Ok(Axis::Span(start, stop))
    }

    /// The right side of `|>`, with the subject as its first argument. The
    /// position is the target's, so an error points at the function.
    fn pipe_target(&mut self, subject: Expr) -> Result<Expr> {
        let mut path = vec![self.name("a function name after '|>'")?];
        while self.at_op(".") && matches!(self.peek_at(1).tok, Tok::Name(_) | Tok::Kw(_)) {
            self.pos += 1;
            path.push(self.field("a name after '.'")?);
        }
        // A bracket on the next line starts a statement of its own.
        let brackets = self.at_op("(") && self.same_line();
        let (mut positional, named) = if brackets { self.call_args()? } else { (vec![], vec![]) };
        positional.insert(0, subject);
        let piped = if brackets { Pipe::Call } else { Pipe::Bare };
        let args = Args { positional, named, piped };
        let (last, at) = path.pop().expect("a path has at least its first name");
        if path.is_empty() {
            let callee = self.mk(at, ExprKind::Name(last));
            return Ok(self.mk(at, ExprKind::Call(boxed(callee), args)));
        }
        let mut steps = path.into_iter();
        let (root, pos) = steps.next().expect("the path is not empty");
        let mut obj = self.mk(pos, ExprKind::Name(root));
        for (step, pos) in steps {
            obj = self.mk(pos, ExprKind::Attr(boxed(obj), step));
        }
        Ok(self.mk(at, ExprKind::Method(boxed(obj), last, args)))
    }

    #[allow(clippy::type_complexity)]
    fn call_args(&mut self) -> Result<(Vec<Expr>, Vec<(String, Expr)>)> {
        self.expect_op("(")?;
        let (mut args, mut named) = (Vec::new(), Vec::new());
        while !self.at_op(")") {
            // A keyword may name an argument, since the colon settles it.
            let labelled = matches!(self.peek().tok, Tok::Name(_) | Tok::Kw(_)) && self.op_at(1, ":");
            if labelled {
                let (name, _) = self.field("an argument name")?;
                self.pos += 1;
                named.push((name, self.expression()?));
            } else {
                if !named.is_empty() {
                    return self.fail("positional argument after a named one");
                }
                args.push(self.expression()?);
            }
            self.separator(")")?;
        }
        self.pos += 1;
        Ok((args, named))
    }

    /// An operator of another language, once the token that no expression
    /// starts with has been read.
    fn borrowed_operator(&self, line: u32) -> Option<Error> {
        let back = |k: usize| self.pos.checked_sub(k).map(|i| &self.toks[i]);
        let (last, before) = (back(1)?, back(2)?);
        let (Tok::Op(b), Tok::Op(a)) = (&last.tok, &before.tok) else {
            let ternary = last.tok == Tok::Op(":") && matches!(back(3).map(|t| &t.tok), Some(Tok::Op("?")));
            return ternary.then(|| Error::new("there is no '? :'", line).hint(CHOICE));
        };
        if before.line != last.line || before.col + 1 != last.col {
            return None;
        }
        let of = match back(3).map(|t| &t.tok) {
            Some(Tok::Name(n)) => n.as_str(),
            _ => "x",
        };
        let hint = match (*a, *b) {
            ("+" | "-" | "*" | "/" | "%", "=") => format!("{of} = {of} {a} ..."),
            ("+", "+") => format!("{of} = {of} + 1"),
            ("&", "&") => "a and b".into(),
            ("|", "|") => "a or b".into(),
            ("(" | ",", "|") => return Some(Error::new("a function is written with fn", line).hint("fn(x) => x + 1")),
            ("/", "/") => "floor(a / b)".into(),
            _ => return None,
        };
        Some(Error::new(format!("there is no '{a}{b}'"), line).hint(hint))
    }

    /// A statement that opens with a keyword of another language, which here
    /// is a name with another word straight after it.
    fn borrowed_keyword(&self) -> Option<Error> {
        let Tok::Name(word) = &self.peek().tok else { return None };
        let next = self.peek_at(1);
        let follows = match &next.tok {
            Tok::Name(n) => !INFIX_WORDS.contains(&n.as_str()),
            Tok::Str(_) | Tok::Num(_) => true,
            Tok::Kw(k) => matches!(*k, "true" | "false" | "not" | "match" | "if"),
            _ => false,
        };
        if !follows || next.line != self.line() {
            return None;
        }
        let hint = match word.as_str() {
            "def" | "function" | "func" => "fn double(x: num) -> num => x * 2",
            "import" | "from" | "library" => "use \"stats\"",
            "elif" | "elseif" | "elsif" => "else if",
            "const" | "var" | "val" => "let x = 1",
            "print" => "print(x)",
            _ => return None,
        };
        Some(Error::new(format!("there is no '{word}'"), self.line()).hint(hint))
    }

    fn primary(&mut self) -> Result<Expr> {
        let pos = self.here();
        if self.at_soft_head("provide") {
            self.pos += 1;
            let mut layers = vec![self.expression()?];
            while self.eat_op(",") {
                layers.push(self.expression()?);
            }
            let body = self.block()?;
            let pos = Pos { end: self.block_end, ..pos };
            return Ok(self.mk(pos, ExprKind::Provide(layers, body)));
        }
        let kind = match self.next().tok {
            Tok::Eof => return Err(Error::new("unexpected end of file", pos.line)),
            Tok::Op("?") => ExprKind::Hole,
            Tok::Num(n) => ExprKind::Num(n),
            Tok::Dur(n) => ExprKind::Dur(n),
            Tok::Str(s) => ExprKind::Str(s),
            Tok::Name(n) => ExprKind::Name(n),
            Tok::FStr(pieces) => {
                let mut parts = Vec::new();
                for piece in pieces {
                    parts.push(match piece {
                        FPiece::Text(t) => FPart::Text(t),
                        FPiece::Expr(src, line, col) => FPart::Expr(self.interpolation(&src, line, col)?),
                    });
                }
                ExprKind::FString(parts)
            }
            Tok::Kw(b @ ("true" | "false")) => ExprKind::Bool(b == "true"),
            Tok::Kw("missing") => ExprKind::Missing,
            Tok::Kw("match") => return self.match_expr(pos),
            Tok::Kw("if") => return self.if_expr(pos),
            Tok::Kw("fn") if self.at_op("(") => {
                self.pos += 1;
                let params = self.params()?;
                let ret = if self.eat_op("->") { Some(self.type_expr()?) } else { None };
                let (body, arrow) = self.fn_body()?;
                let pos = Pos { end: self.block_end, ..pos };
                return Ok(self.mk(pos, ExprKind::Fn(Box::new(FnExpr { params, ret, body, arrow }))));
            }
            Tok::Kw(k) => return Err(Error::new(format!("unexpected keyword '{k}'"), pos.line)),
            Tok::Op("(") => {
                let first = self.expression()?;
                if !self.at_op(",") {
                    self.expect_op(")")?;
                    return Ok(first);
                }
                let mut items = vec![first];
                while self.eat_op(",") {
                    if self.at_op(")") {
                        break;
                    }
                    items.push(self.expression()?);
                }
                self.expect_op(")")?;
                ExprKind::Tuple(items)
            }
            Tok::Op("[") => {
                let mut items = Vec::new();
                while !self.at_op("]") {
                    items.push(self.expression()?);
                    if self.at_kw("for") {
                        return Err(Error::new("a list holds values, and a loop is not one", self.line())
                            .hint("xs.filter(fn(x) => x > 0).map(fn(x) => x * 2)"));
                    }
                    self.separator("]")?;
                }
                self.pos += 1;
                ExprKind::List(items)
            }
            Tok::Op("{") => {
                let mut fields = Vec::new();
                while !self.at_op("}") {
                    if self.eat_op("...") {
                        fields.push(RecordItem::Spread(self.expression()?));
                    } else {
                        let line = self.line();
                        let name = match self.next().tok {
                            Tok::Name(n) | Tok::Str(n) => n,
                            Tok::Kw(k) => k.to_string(),
                            _ => return Err(Error::new("expected a field name", line)),
                        };
                        self.expect_op(":")?;
                        fields.push(RecordItem::Field(name, self.expression()?));
                    }
                    self.separator("}")?;
                }
                self.pos += 1;
                ExprKind::Record(fields)
            }
            other => {
                return Err(self.borrowed_operator(pos.line).unwrap_or_else(|| {
                    Error::new(format!("unexpected token {}", show(&other)), pos.line)
                }));
            }
        };
        Ok(self.mk(pos, kind))
    }

    /// One `${...}`, parsed on its own with its tokens moved onto the place
    /// it occupies, so an error inside it points at the original source.
    fn interpolation(&mut self, src: &str, line: u32, col: u32) -> Result<Expr> {
        let mut toks = lex(src).map_err(|e| Error { line: line + e.line.saturating_sub(1), ..e })?;
        let place = |l: &mut u32, c: &mut u32| {
            if *l == 1 {
                *c += col - 1;
            }
            *l += line - 1;
        };
        for t in &mut toks {
            place(&mut t.line, &mut t.col);
            t.end += line - 1;
            if let Tok::FStr(pieces) = &mut t.tok {
                for piece in pieces {
                    if let FPiece::Expr(_, l, c) = piece {
                        place(l, c);
                    }
                }
            }
        }
        let mut sub = Parser { nested: self.nested, ..Parser::from_id(toks, self.next_id) };
        let expr = sub.expression()?;
        if sub.peek().tok != Tok::Eof {
            let e = Error::new(format!("unexpected {} in ${{}} interpolation", show(&sub.peek().tok)), sub.line());
            return Err(if sub.at_op(":") { e.hint("${round(x, 2)}, and str(x).pad_start(8) for a width") } else { e });
        }
        self.next_id = sub.next_id;
        Ok(expr)
    }

    fn match_expr(&mut self, mut pos: Pos) -> Result<Expr> {
        let subject = self.expression()?;
        self.expect_op("{")?;
        let mut arms = Vec::new();
        while !self.at_op("}") {
            let mut at = self.here();
            let pattern = self.pattern(true)?;
            let guard = if self.eat_kw("if") { Some(self.expression()?) } else { None };
            self.expect_op("=>")?;
            let body = if self.at_op("{") && !self.at_record() {
                let block = self.block()?;
                at.end = self.block_end;
                ArmBody::Block(block)
            } else {
                ArmBody::Expr(self.expression()?)
            };
            // The comma is optional, since a new pattern cannot extend the
            // expression before it.
            self.eat_op(",");
            arms.push(Arm { pos: at, pattern, guard, body });
        }
        pos.end = self.next().line;
        if arms.is_empty() {
            return Err(Error::new("match wants at least one arm", pos.line));
        }
        Ok(self.mk(pos, ExprKind::Match(boxed(subject), arms)))
    }

    /// Whether a brace opens a record and not a block, which no statement
    /// starts like.
    fn at_record(&self) -> bool {
        let ahead = |n: usize| self.toks.get(self.pos + n).map(|t| &t.tok);
        match ahead(1) {
            Some(Tok::Op("...")) => true,
            Some(Tok::Name(_) | Tok::Str(_) | Tok::Kw(_)) => ahead(2) == Some(&Tok::Op(":")),
            _ => false,
        }
    }

    fn if_expr(&mut self, pos: Pos) -> Result<Expr> {
        let cond = self.expression()?;
        let then = self.braced_value("if")?;
        if !self.eat_kw("else") {
            return Err(Error::new("an if used as a value needs an else", self.line())
                .hint("let d = if up { 1 } else { -1 }"));
        }
        let at = self.here();
        let other = if self.eat_kw("if") { self.nest(|p| p.if_expr(at))? } else { self.braced_value("else")? };
        Ok(self.mk(pos, ExprKind::If { cond: boxed(cond), then: boxed(then), other: boxed(other) }))
    }

    fn braced_value(&mut self, what: &str) -> Result<Expr> {
        self.expect_op("{")?;
        if self.at_op("}") {
            return self.fail(format!("the {what} branch of a value needs an expression"));
        }
        let value = self.expression()?;
        self.expect_op("}")?;
        Ok(value)
    }
}

pub const BUILTIN_TYPES: &[&str] = &[
    "num", "str", "bool", "dur", "nil", "View", "Json", "Colour", "ptr", "cell", "Socket", "Image",
    "Region", "Audio", "Transcript", "Video", "Clip", "Seq",
];

/// The namespace a `use` gets when none is written.
pub fn default_alias(path: &str) -> String {
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    last.trim_end_matches(".mt").chars().map(|c| if is_name(c) { c } else { '_' }).collect()
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Parses and keeps the lines that only the formatter asks for.
pub fn parse_with_layout(src: &str) -> Result<(Block, Layout)> {
    let mut parser = Parser::new(lex(src)?);
    parser.layout = Some(Layout::default());
    let program = parser.program()?;
    Ok((program, parser.layout.unwrap_or_default()))
}

pub fn parse(src: &str) -> Result<Block> {
    parse_from(src, 0).map(|(program, _)| program)
}

/// Parses with ids that follow `next_id`, and gives back the last one used, so
/// that several sources can end up in one tree.
pub fn parse_from(src: &str, next_id: NodeId) -> Result<(Block, NodeId)> {
    let mut parser = Parser::from_id(lex(src)?, next_id);
    let program = parser.program()?;
    Ok((program, parser.next_id))
}
