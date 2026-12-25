//! The one layout a program has.
//!
//! The tree does not hold comments, so the formatter walks it beside the list
//! of comments and writes each one before the first statement below it.

use crate::ast::*;
use crate::cells::{cells, CellKind};
use crate::error::{Error, Result};
use crate::lexer::{scan, Comment, Tok};
use crate::parser::{default_alias, parse};

/// Loosest binding first, in the order the parser descends.
fn tier(op: BinOp) -> u8 {
    use BinOp::*;
    match op {
        Bar => 1,
        Or => 2,
        And => 3,
        At => 4,
        Eq | Ne | Lt | Le | Gt | Ge | In => COMPARE,
        BitXor => 7,
        BitAnd => 8,
        Coalesce => 9,
        Like => 10,
        To => 11,
        Shl | Shr => 12,
        Add | Sub => 13,
        Mul | Div | Rem => 14,
        Pow => POWER,
    }
}

const NOT: u8 = 5;
const COMPARE: u8 = 6;
const UNARY: u8 = 15;
const POWER: u8 = 16;
/// A receiver, a call target or anything else that never needs brackets.
const ATOMIC: u8 = 17;

fn precedence(e: &Expr) -> u8 {
    match &e.kind {
        ExprKind::Binary(op, ..) => tier(*op),
        ExprKind::Near { .. } => COMPARE,
        ExprKind::Unary(op, _) => unary_tier(*op),
        _ => ATOMIC,
    }
}

fn unary_tier(op: UnOp) -> u8 {
    if op == UnOp::Not { NOT } else { UNARY }
}

/// What the last token of an expression would take from the text after it.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    Closed,
    /// Ends in a type, which reads on through `or`, `&` and `in`.
    Type,
    /// Ends in a `where` or an arrow, whose expression reads on through
    /// every operator.
    Open,
}

fn tail(e: &Expr) -> Tail {
    let unless = |bracketed: bool, inner: &Expr| if bracketed { Tail::Closed } else { tail(inner) };
    match &e.kind {
        ExprKind::Fn(f) if f.arrow => Tail::Open,
        ExprKind::As { ty, .. } => {
            if ends_in_where(ty) { Tail::Open } else { Tail::Type }
        }
        ExprKind::Unary(op, x) => unless(precedence(x) < unary_tier(*op), x),
        ExprKind::Binary(op, _, r) => {
            let (own, inner) = (tier(*op), precedence(r));
            unless(inner < own || (inner == own && *op != BinOp::Coalesce), r)
        }
        ExprKind::Near { right, within, .. } => {
            let last = within.as_ref().unwrap_or(right);
            unless(precedence(last) <= COMPARE || is_range(last), last)
        }
        _ => Tail::Closed,
    }
}

fn ends_in_where(t: &TypeExpr) -> bool {
    match t {
        TypeExpr::Refined(..) => true,
        TypeExpr::Fn(_, ret) => ends_in_where(ret),
        TypeExpr::And(_, right) => ends_in_where(right),
        _ => false,
    }
}

fn is_range(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Binary(BinOp::To, ..))
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// A number in decimal, as many digits as it takes to read back unchanged.
pub fn number(v: f64) -> String {
    v.to_string()
}

/// A string literal as the lexer reads it back.
pub fn string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    escape_into(&mut out, value, false);
    out.push('"');
    out
}

/// `broken` keeps a line break as one, for a string its author wrote across
/// lines.
fn escape_into(out: &mut String, value: &str, broken: bool) {
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' if broken => out.push('\n'),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '$' if chars.peek() == Some(&'{') => out.push_str("\\$"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

fn literal(lit: &Lit) -> String {
    match lit {
        Lit::Num(n) => number(*n),
        Lit::Dur(n) => format!("{}s", number(*n)),
        Lit::Str(s) => string(s),
        Lit::Bool(b) => b.to_string(),
    }
}

fn joined<T>(items: &[T], f: impl FnMut(&T) -> String) -> String {
    items.iter().map(f).collect::<Vec<_>>().join(", ")
}

/// A suffix binds to the whole of what precedes it, so these need brackets
/// before one: `fn() -> num[]` would otherwise read as the return type.
fn suffixed(t: &TypeExpr) -> String {
    let text = type_source(t);
    match t {
        TypeExpr::Fn(..) | TypeExpr::Union(_) | TypeExpr::Refined(..) | TypeExpr::And(..) => {
            format!("({text})")
        }
        _ => text,
    }
}

/// A type as it is written in source.
pub fn type_source(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Named(name, _) => name.clone(),
        TypeExpr::App(name, args, _) => format!("{name}[{}]", joined(args, type_source)),
        TypeExpr::Quantity(factors) => quantity_source(factors),
        TypeExpr::List(inner) => format!("{}[]", suffixed(inner)),
        TypeExpr::Opt(inner) => format!("{}?", suffixed(inner)),
        TypeExpr::Tuple(parts) => format!("({})", joined(parts, type_source)),
        TypeExpr::Fn(params, ret) => {
            format!("fn({}) -> {}", joined(params, type_source), type_source(ret))
        }
        TypeExpr::Record(fields) => format!("{{{}}}", joined(fields, field_source)),
        TypeExpr::Lit(lit) => literal(lit),
        TypeExpr::Union(members) => union_source(members),
        TypeExpr::Refined(base, pred) => {
            let pred = Formatter::detached().expr(pred).unwrap_or_default();
            format!("{} where {pred}", type_source(base))
        }
        TypeExpr::And(left, right) => {
            let open = matches!(**left, TypeExpr::Union(_) | TypeExpr::Fn(..)) || ends_in_where(left);
            let left = if open { format!("({})", type_source(left)) } else { type_source(left) };
            let closed = matches!(**right, TypeExpr::Union(_) | TypeExpr::And(..));
            let right = if closed { format!("({})", type_source(right)) } else { type_source(right) };
            format!("{left} & {right}")
        }
    }
}

fn quantity_source(factors: &[(String, i32)]) -> String {
    let mut out = String::from("num[");
    for (i, (name, power)) in factors.iter().enumerate() {
        out.push_str(match (i, *power > 0) {
            (0, true) => "",
            (0, false) => "1/",
            (_, true) => "*",
            (_, false) => "/",
        });
        out.push_str(name);
        if power.abs() > 1 {
            out.push_str(&format!("^{}", power.abs()));
        }
    }
    out.push(']');
    out
}

/// Past three members the ors stop reading as a choice, so the same type is
/// written as a membership. A single member has no `or` to write.
fn union_source(members: &[Lit]) -> String {
    let texts: Vec<String> = members.iter().map(literal).collect();
    if (2..=3).contains(&texts.len()) {
        return texts.join(" or ");
    }
    let base = match members.first() {
        Some(Lit::Str(_)) => "str",
        Some(Lit::Bool(_)) => "bool",
        Some(Lit::Dur(_)) => "dur",
        _ => "num",
    };
    format!("{base} in [{}]", texts.join(", "))
}

fn field_source(f: &TypeField) -> String {
    let default = f.default.as_ref().map(|d| format!(" = {}", literal(d))).unwrap_or_default();
    format!("{}: {}{default}", f.name, type_source(&f.ty))
}

/// `[T, U: ord]`, or nothing.
pub fn tyvars_source(vars: &TyVars) -> String {
    if vars.names.is_empty() {
        return String::new();
    }
    let names = joined(&vars.names, |n| match vars.bounds.iter().find(|(v, _)| v == n) {
        Some((_, bound)) => format!("{n}: {bound}"),
        None => n.clone(),
    });
    format!("[{names}]")
}

/// `name[T](a: num) -> R needs { S }`, without the `fn`.
pub fn signature(sig: &Signature) -> Result<String> {
    Formatter::detached().signature(sig)
}

/// An expression on its own, without its comments.
pub fn expression(e: &Expr) -> Result<String> {
    Formatter::detached().expr(e)
}

/// The last source line any part of an expression was written on. A closing
/// bracket is no part of the tree and does not count.
fn last_line(e: &Expr) -> u32 {
    let mut last = 0;
    lines_of_expr(e, &mut |line| last = last.max(line));
    last
}

fn first_line(e: &Expr) -> u32 {
    let mut first = e.pos.line;
    lines_of_expr(e, &mut |line| if line > 0 { first = first.min(line) });
    first
}

fn lines_of_expr(e: &Expr, see: &mut dyn FnMut(u32)) {
    see(e.pos.line);
    match &e.kind {
        ExprKind::Num(_) | ExprKind::Dur(_) | ExprKind::Str(_) | ExprKind::Bool(_)
        | ExprKind::Missing | ExprKind::Hole | ExprKind::Name(_) => {}
        ExprKind::FString(parts) => parts.iter().for_each(|p| {
            if let FPart::Expr(x) = p {
                lines_of_expr(x, see)
            }
        }),
        ExprKind::Fn(f) => {
            f.params.iter().for_each(|p| lines_of_param(p, see));
            f.ret.iter().for_each(|t| lines_of_type(t, see));
            lines_of_block(&f.body, see);
        }
        ExprKind::List(items) | ExprKind::Tuple(items) => {
            items.iter().for_each(|x| lines_of_expr(x, see))
        }
        ExprKind::Record(items) => items.iter().for_each(|item| match item {
            RecordItem::Field(_, x) | RecordItem::Spread(x) => lines_of_expr(x, see),
        }),
        ExprKind::Unary(_, x) | ExprKind::Attr(x, _) | ExprKind::Maybe(x) => lines_of_expr(x, see),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            lines_of_expr(a, see);
            lines_of_expr(b, see);
        }
        ExprKind::Near { left, right, within } => {
            lines_of_expr(left, see);
            lines_of_expr(right, see);
            within.iter().for_each(|x| lines_of_expr(x, see));
        }
        ExprKind::Call(f, args) | ExprKind::Method(f, _, args) => {
            lines_of_expr(f, see);
            args.positional.iter().for_each(|x| lines_of_expr(x, see));
            args.named.iter().for_each(|(_, x)| lines_of_expr(x, see));
        }
        ExprKind::Slice(x, a, b) => {
            lines_of_expr(x, see);
            a.iter().chain(b).for_each(|x| lines_of_expr(x, see));
        }
        ExprKind::Pick(x, a, b) => {
            lines_of_expr(x, see);
            for axis in [a, b] {
                match &**axis {
                    Axis::At(x) => lines_of_expr(x, see),
                    Axis::Span(a, b) => a.iter().chain(b).for_each(|x| lines_of_expr(x, see)),
                }
            }
        }
        ExprKind::As { expr, ty, .. } => {
            lines_of_expr(expr, see);
            lines_of_type(ty, see);
        }
        ExprKind::If { cond, then, other } => {
            for x in [cond, then, other] {
                lines_of_expr(x, see);
            }
        }
        ExprKind::Match(subject, arms) => {
            lines_of_expr(subject, see);
            for arm in arms {
                see(arm.pos.line);
                lines_of_pattern(&arm.pattern, see);
                arm.guard.iter().for_each(|x| lines_of_expr(x, see));
                match &arm.body {
                    ArmBody::Expr(x) => lines_of_expr(x, see),
                    ArmBody::Block(b) => lines_of_block(b, see),
                }
            }
        }
        ExprKind::Provide(layers, body) => {
            layers.iter().for_each(|x| lines_of_expr(x, see));
            lines_of_block(body, see);
        }
    }
}

fn lines_of_param(p: &Param, see: &mut dyn FnMut(u32)) {
    see(p.pos.line);
    p.ty.iter().for_each(|t| lines_of_type(t, see));
    p.default.iter().for_each(|x| lines_of_expr(x, see));
    p.pattern.iter().for_each(|x| lines_of_pattern(x, see));
}

fn lines_of_pattern(p: &Pattern, see: &mut dyn FnMut(u32)) {
    see(p.pos.line);
    match &p.kind {
        PatternKind::Or(items) | PatternKind::Tuple(items) | PatternKind::List(items, _) => {
            items.iter().for_each(|x| lines_of_pattern(x, see))
        }
        PatternKind::Record(fields, _) => fields.iter().for_each(|(_, x)| lines_of_pattern(x, see)),
        _ => {}
    }
}

fn lines_of_type(t: &TypeExpr, see: &mut dyn FnMut(u32)) {
    match t {
        TypeExpr::Named(_, pos) => see(pos.line),
        TypeExpr::App(_, args, pos) => {
            see(pos.line);
            args.iter().for_each(|t| lines_of_type(t, see));
        }
        TypeExpr::List(t) | TypeExpr::Opt(t) => lines_of_type(t, see),
        TypeExpr::Tuple(parts) => parts.iter().for_each(|t| lines_of_type(t, see)),
        TypeExpr::Fn(params, ret) => {
            params.iter().for_each(|t| lines_of_type(t, see));
            lines_of_type(ret, see);
        }
        TypeExpr::Record(fields) => fields.iter().for_each(|f| lines_of_type(&f.ty, see)),
        TypeExpr::Lit(_) | TypeExpr::Union(_) | TypeExpr::Quantity(_) => {}
        TypeExpr::Refined(base, pred) => {
            lines_of_type(base, see);
            lines_of_expr(pred, see);
        }
        TypeExpr::And(a, b) => {
            lines_of_type(a, see);
            lines_of_type(b, see);
        }
    }
}

fn lines_of_block(body: &[Stmt], see: &mut dyn FnMut(u32)) {
    for s in body {
        see(s.pos.line);
        match &s.kind {
            StmtKind::Let { ty, value, .. } => {
                ty.iter().for_each(|t| lines_of_type(t, see));
                lines_of_expr(value, see);
            }
            StmtKind::LetPattern { pattern, value } => {
                lines_of_pattern(pattern, see);
                lines_of_expr(value, see);
            }
            StmtKind::LetPair { value, .. } | StmtKind::Yield(value) | StmtKind::Assert(value)
            | StmtKind::Expr(value) | StmtKind::Return(Some(value)) => lines_of_expr(value, see),
            StmtKind::Assign { target, value } => {
                lines_of_expr(target, see);
                lines_of_expr(value, see);
            }
            StmtKind::Fn(f) => {
                f.sig.params.iter().for_each(|p| lines_of_param(p, see));
                f.sig.ret.iter().for_each(|t| lines_of_type(t, see));
                lines_of_block(&f.body, see);
            }
            StmtKind::Type { ty, .. } => lines_of_type(ty, see),
            StmtKind::If { cond, then, other } => {
                lines_of_expr(cond, see);
                lines_of_block(then, see);
                other.iter().for_each(|b| lines_of_block(b, see));
            }
            StmtKind::For { target, iter, body } => {
                lines_of_pattern(target, see);
                lines_of_expr(iter, see);
                lines_of_block(body, see);
            }
            StmtKind::While { cond, body } => {
                lines_of_expr(cond, see);
                lines_of_block(body, see);
            }
            StmtKind::AssertFails(body) => lines_of_block(body, see),
            // The rest hold nothing, or belong at the top level, where no
            // expression can contain them.
            _ => {}
        }
    }
}

/// Whether two statements that share a line would read as one. The parser
/// ends an expression at the line break before each of these.
fn runs_on(before: &str, after: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let first: String = after.chars().take_while(|c| word(*c)).collect();
    let last = before.rsplit(|c: char| !word(c)).next().unwrap_or("");
    after.starts_with(['(', '[', '@'])
        || ["near", "to", "within", "where"].contains(&first.as_str())
        || (!first.is_empty() && ["provide", "service", "layer"].contains(&last))
}

struct Formatter<'a> {
    source: Vec<&'a str>,
    comments: Vec<Comment>,
    next_comment: usize,
    lines: Vec<String>,
    /// The indent of the statement being written, for the expressions that
    /// break across lines and line their continuations up with it.
    indent: usize,
}

fn pad(indent: usize) -> String {
    "  ".repeat(indent)
}

impl<'a> Formatter<'a> {
    fn new(source: &'a str, comments: Vec<Comment>) -> Self {
        Formatter {
            source: source.split('\n').collect(),
            comments,
            next_comment: 0,
            lines: Vec::new(),
            indent: 0,
        }
    }

    /// For a fragment whose source is not at hand.
    fn detached() -> Self {
        Self::new("", Vec::new())
    }

    fn emit(&mut self, text: &str, indent: usize) {
        self.lines.push(pad(indent) + text);
    }

    /// Writes a statement with the comment that sat beside its first line. It
    /// stays on that line, since one after a closing bracket would belong to
    /// the next statement when read back.
    fn emit_with(&mut self, text: &str, comment: &str, indent: usize) {
        if comment.is_empty() {
            return self.emit(text, indent);
        }
        let (first, rest) = match text.split_once('\n') {
            Some((first, rest)) => (first, Some(rest)),
            None => (text, None),
        };
        // The break can fall inside a template's ${...}, where a comment
        // would become part of the string.
        if rest.is_some() && scan(first).is_err() {
            self.emit(comment, indent);
            return self.emit(text, indent);
        }
        let rest = rest.map(|r| format!("\n{r}")).unwrap_or_default();
        self.emit(&format!("{first}  {comment}{rest}"), indent);
    }

    fn blank_before(&mut self, line: u32) {
        let above = (line as usize).checked_sub(2).and_then(|i| self.source.get(i));
        let blank = above.is_some_and(|l| l.trim().is_empty());
        if blank && self.lines.last().is_some_and(|l| !l.is_empty()) {
            self.lines.push(String::new());
        }
    }

    fn comments_before(&mut self, line: u32, indent: usize) {
        while let Some(c) = self.comments.get(self.next_comment).filter(|c| c.line < line).cloned() {
            self.blank_before(c.line);
            self.emit(&c.text, indent);
            self.next_comment += 1;
        }
    }

    fn comment_at(&mut self, line: u32) -> String {
        match self.comments.get(self.next_comment) {
            Some(c) if c.line == line => {
                self.next_comment += 1;
                c.text.clone()
            }
            _ => String::new(),
        }
    }

    fn program(mut self, statements: &[Stmt]) -> Result<String> {
        self.block(statements, 0)?;
        self.comments_before(u32::MAX, 0);
        Ok(self.lines.join("\n").trim_end().to_string() + "\n")
    }

    // ── statements ─────────────────────────────────────────────────────

    fn block(&mut self, statements: &[Stmt], indent: usize) -> Result<()> {
        statements.iter().try_for_each(|s| self.statement(s, indent))
    }

    /// The lines a block renders to, for a block that sits inside an
    /// expression. `end` is its closing line, or 0 to leave the comments
    /// above the brace to the next statement.
    fn capture(&mut self, statements: &[Stmt], indent: usize, end: u32) -> Result<Vec<String>> {
        let held = std::mem::take(&mut self.lines);
        let outer = self.indent;
        let done = self.block(statements, indent);
        if end > 0 {
            self.comments_before(end, indent);
        }
        self.indent = outer;
        let lines = std::mem::replace(&mut self.lines, held);
        done.map(|()| lines)
    }

    /// A statement whose body is a block. Comments between the last
    /// statement and the closing brace belong inside it.
    fn braced(&mut self, header: &str, comment: &str, body: &[Stmt], end: u32, indent: usize) -> Result<()> {
        self.emit_with(&format!("{header} {{"), comment, indent);
        self.block(body, indent + 1)?;
        self.comments_before(end, indent + 1);
        self.emit("}", indent);
        Ok(())
    }

    /// What stands above a declaration: the remarks, the doc comment and the
    /// attributes. Gives back the remark beside its first line.
    fn heading(&mut self, doc: Option<&Doc>, attrs: &[Attribute], line: u32, indent: usize) -> Result<String> {
        self.indent = indent;
        let first_attr = attrs.first().map(|a| a.pos.line);
        let anchor = doc.map(|d| d.line).or(first_attr).unwrap_or(line);
        self.comments_before(anchor, indent);
        self.blank_before(anchor);
        for text in doc.iter().flat_map(|d| d.text.split('\n')) {
            self.emit(format!("## {text}").trim_end(), indent);
        }
        for attr in attrs {
            self.comments_before(attr.pos.line, indent);
            let comment = self.comment_at(attr.pos.line);
            let text = self.attribute(attr)?;
            self.emit_with(&text, &comment, indent);
        }
        if !attrs.is_empty() {
            self.comments_before(line, indent);
        }
        Ok(self.comment_at(line))
    }

    fn attribute(&mut self, attr: &Attribute) -> Result<String> {
        let args = self.arguments(attr.pos.line, &attr.args, &attr.named)?;
        Ok(if args.is_empty() { format!("@{}", attr.name) } else { format!("@{}({args})", attr.name) })
    }

    fn statement(&mut self, node: &Stmt, indent: usize) -> Result<()> {
        let comment = self.heading(node.doc.as_ref(), &node.attrs, node.pos.line, indent)?;
        let (c, end) = (comment.as_str(), node.pos.end);
        match &node.kind {
            StmtKind::Fn(f) => self.function(f, c, end, indent),
            StmtKind::If { cond, then, other } => {
                let header = format!("if {} {{", self.expr(cond)?);
                self.emit_with(&header, c, indent);
                self.block(then, indent + 1)?;
                self.else_tail(other.as_deref(), indent)
            }
            StmtKind::For { target, iter, body } => {
                let header = format!("for {} in {}", pattern(target), self.expr(iter)?);
                self.braced(&header, c, body, end, indent)
            }
            StmtKind::While { cond, body } => {
                let header = format!("while {}", self.expr(cond)?);
                self.braced(&header, c, body, end, indent)
            }
            StmtKind::Type { name, tyvars, ty } => {
                self.type_decl(name, tyvars, ty, c, indent);
                Ok(())
            }
            StmtKind::Test { name, cases, body } => {
                let mut header = format!("test {}", string(name));
                if let Some((target, cases)) = cases {
                    header += &format!(" for {} in ", pattern(target));
                    let used = indent * 2 + header.chars().count();
                    header += &self.cases(cases, indent, used)?;
                }
                self.braced(&header, c, body, end, indent)
            }
            StmtKind::Before(body) => self.braced("before", c, body, end, indent),
            StmtKind::After(body) => self.braced("after", c, body, end, indent),
            StmtKind::AssertFails(body) => self.braced("assert fails", c, body, end, indent),
            StmtKind::Foreign { lib, decls } => {
                self.emit_with(&format!("foreign {} {{", string(lib)), c, indent);
                for decl in decls {
                    self.emit(&foreign_decl(decl), indent + 1);
                }
                self.emit("}", indent);
                Ok(())
            }
            StmtKind::Service(s) => self.service(s, c, end, indent),
            StmtKind::Layer(l) => self.layer(l, c, end, indent),
            _ => {
                let text = self.simple(node)?;
                self.emit_with(&text, c, indent);
                Ok(())
            }
        }
    }

    fn function(&mut self, f: &FnDef, comment: &str, end: u32, indent: usize) -> Result<()> {
        let head = format!("fn {}", self.signature(&f.sig)?);
        match f.body.as_slice() {
            [Stmt { kind: StmtKind::Return(Some(value)), .. }] if f.arrow => {
                let text = format!("{head} => {}", self.expr(value)?);
                self.emit_with(&text, comment, indent);
                Ok(())
            }
            body => self.braced(&head, comment, body, end, indent),
        }
    }

    fn signature(&mut self, sig: &Signature) -> Result<String> {
        let mut out = format!("{}{}({})", sig.name, tyvars_source(&sig.tyvars), self.params(&sig.params)?);
        if let Some(ret) = &sig.ret {
            out += &format!(" -> {}", type_source(ret));
        }
        match sig.needs.as_deref() {
            None => {}
            Some([]) => out += " needs {}",
            Some(names) => out += &format!(" needs {{ {} }}", joined(names, |(n, _)| n.clone())),
        }
        Ok(out)
    }

    fn service(&mut self, s: &ServiceDef, comment: &str, end: u32, indent: usize) -> Result<()> {
        let default = s.default.as_ref().map(|d| format!(" default {d}")).unwrap_or_default();
        self.emit_with(&format!("service {}{default} {{", s.name), comment, indent);
        for op in &s.ops {
            let comment = self.heading(op.doc.as_ref(), &op.attrs, op.pos.line, indent + 1)?;
            let text = format!("fn {}", self.signature(op)?);
            self.emit_with(&text, &comment, indent + 1);
        }
        self.comments_before(end, indent + 1);
        self.emit("}", indent);
        Ok(())
    }

    fn layer(&mut self, l: &LayerDef, comment: &str, end: u32, indent: usize) -> Result<()> {
        let params = if l.params.is_empty() { String::new() } else { format!("({})", self.params(&l.params)?) };
        self.emit_with(&format!("layer {}{params}: {} {{", l.name, l.service), comment, indent);
        // The tree files bindings and operations apart. Position puts them
        // back in the order they were written, which the comments follow.
        let at = |p: Pos| (p.line, p.col);
        let (mut state, mut ops) = (l.state.iter().peekable(), l.ops.iter().peekable());
        loop {
            match (state.peek(), ops.peek()) {
                (Some(s), op) if op.is_none_or(|f| at(s.pos) < at(f.sig.pos)) => {
                    self.statement(s, indent + 1)?;
                    state.next();
                }
                (_, Some(f)) => {
                    let sig = &f.sig;
                    let comment = self.heading(sig.doc.as_ref(), &sig.attrs, sig.pos.line, indent + 1)?;
                    self.function(f, &comment, sig.pos.end, indent + 1)?;
                    ops.next();
                }
                _ => break,
            }
        }
        self.comments_before(end, indent + 1);
        self.emit("}", indent);
        Ok(())
    }

    fn type_decl(&mut self, name: &str, tyvars: &[String], ty: &TypeExpr, comment: &str, indent: usize) {
        let vars = if tyvars.is_empty() { String::new() } else { format!("[{}]", tyvars.join(", ")) };
        match ty {
            TypeExpr::Record(fields) if !fields.is_empty() => {
                self.emit_with(&format!("type {name}{vars} = {{"), comment, indent);
                for field in fields {
                    self.emit(&format!("{},", field_source(field)), indent + 1);
                }
                self.emit("}", indent);
            }
            _ => self.emit_with(&format!("type {name}{vars} = {}", type_source(ty)), comment, indent),
        }
    }

    fn else_tail(&mut self, other: Option<&[Stmt]>, indent: usize) -> Result<()> {
        match other {
            None => {}
            Some([Stmt { kind: StmtKind::If { cond, then, other }, .. }]) => {
                self.indent = indent;
                let header = format!("}} else if {} {{", self.expr(cond)?);
                self.emit(&header, indent);
                self.block(then, indent + 1)?;
                return self.else_tail(other.as_deref(), indent);
            }
            Some(body) => {
                self.emit("} else {", indent);
                self.block(body, indent + 1)?;
            }
        }
        self.emit("}", indent);
        Ok(())
    }

    /// A case table is the one list that routinely outgrows a line, so it
    /// breaks one case per line. The budget counts the whole header.
    fn cases(&mut self, cases: &Expr, indent: usize, used: usize) -> Result<String> {
        let cursor = self.next_comment;
        let inline = self.expr(cases)?;
        let ExprKind::List(items) = &cases.kind else { return Ok(inline) };
        if used + inline.chars().count() <= 80 {
            return Ok(inline);
        }
        // The first rendering is thrown away, and must not take the
        // comments it holds with it.
        self.next_comment = cursor;
        let mut out = String::from("[\n");
        for item in items {
            out += &format!("{}{},\n", pad(indent + 1), self.expr(item)?);
        }
        Ok(out + &pad(indent) + "]")
    }

    /// A statement that holds no block of its own, so it reads the same
    /// inside a one-line body as it does on its own line.
    fn simple(&mut self, node: &Stmt) -> Result<String> {
        Ok(match &node.kind {
            StmtKind::Let { name, ty, value } => {
                let ty = ty.as_ref().map(|t| format!(": {}", type_source(t))).unwrap_or_default();
                format!("let {name}{ty} = {}", self.expr(value)?)
            }
            StmtKind::LetPattern { pattern: p, value } => format!("let {} = {}", pattern(p), self.expr(value)?),
            StmtKind::LetPair { first, second, value, .. } => {
                format!("let {first}, {second} = {}", self.expr(value)?)
            }
            StmtKind::Assign { target, value } => format!("{} = {}", self.leading(target)?, self.expr(value)?),
            StmtKind::Break => "break".into(),
            StmtKind::Continue => "continue".into(),
            StmtKind::Return(None) => "return".into(),
            StmtKind::Return(Some(value)) => format!("return {}", self.expr(value)?),
            StmtKind::Yield(value) => format!("yield {}", self.expr(value)?),
            StmtKind::NativeType { name } => format!("native type {name}"),
            StmtKind::NativeFn(sig) => format!("native fn {}", self.signature(sig)?),
            StmtKind::Use { path, alias } if *alias == default_alias(path) => format!("use {}", string(path)),
            StmtKind::Use { path, alias } => format!("use {} as {alias}", string(path)),
            StmtKind::Expr(e) => self.leading(e)?,
            StmtKind::Assert(e) => format!("assert {}", self.expr(e)?),
            other => return Err(cannot_inline(other, node.pos.line)),
        })
    }

    /// An expression that opens a statement. An `if` there is read as the
    /// statement, so a value that starts with one keeps its brackets.
    fn leading(&mut self, e: &Expr) -> Result<String> {
        let text = self.expr(e)?;
        Ok(if text.starts_with("if ") { format!("({text})") } else { text })
    }

    /// A statement on one line, for the body of an anonymous function.
    fn inline(&mut self, node: &Stmt) -> Result<String> {
        Ok(match &node.kind {
            StmtKind::If { cond, then, other } => {
                let mut text = format!("if {} {{ {} }}", self.expr(cond)?, self.inline_block(then)?);
                if let Some(other) = other {
                    text += &format!(" else {{ {} }}", self.inline_block(other)?);
                }
                text
            }
            StmtKind::For { target, iter, body } => {
                format!("for {} in {} {{ {} }}", pattern(target), self.expr(iter)?, self.inline_block(body)?)
            }
            StmtKind::While { cond, body } => {
                format!("while {} {{ {} }}", self.expr(cond)?, self.inline_block(body)?)
            }
            _ => self.simple(node)?,
        })
    }

    fn inline_block(&mut self, body: &[Stmt]) -> Result<String> {
        let mut out = String::new();
        for s in body {
            let text = self.inline(s)?;
            if !out.is_empty() {
                out.push(' ');
            }
            out += &text;
        }
        Ok(out)
    }

    // ── expressions ────────────────────────────────────────────────────

    fn expr(&mut self, e: &Expr) -> Result<String> {
        self.graded(e, 0, false)
    }

    /// `parent` is the precedence of the operator above, and `right` says the
    /// operand sits on the side that operator does not associate towards.
    fn graded(&mut self, e: &Expr, parent: u8, right: bool) -> Result<String> {
        let own = precedence(e);
        let text = match &e.kind {
            ExprKind::Unary(op, x) => {
                let sign = match op {
                    UnOp::Neg => "-",
                    UnOp::BitNot => "~",
                    UnOp::Not => "not ",
                };
                let text = format!("{sign}{}", self.graded(x, own, false)?);
                return Ok(if own < parent { format!("({text})") } else { text });
            }
            ExprKind::Near { left, right, within } => {
                let mut text = format!("{} near ", self.left(left, COMPARE, None)?);
                text += &match within {
                    Some(within) => {
                        let right = self.comparand(right, true)?;
                        format!("{right} within {}", self.graded(within, COMPARE, true)?)
                    }
                    None => self.comparand(right, false)?,
                };
                text
            }
            ExprKind::Binary(op, a, b) => {
                let left = self.left(a, own, Some(*op))?;
                let right = match op {
                    // The one operator whose right side takes a bare minus.
                    BinOp::Pow => self.graded(b, UNARY, false)?,
                    _ => self.graded(b, own, *op != BinOp::Coalesce)?,
                };
                format!("{left} {} {right}", op.source())
            }
            ExprKind::As { expr, ty, optional } => {
                let mark = if *optional { "as?" } else { "as" };
                let text = format!("{} {mark} {}", self.graded(expr, ATOMIC, false)?, type_source(ty));
                return Ok(if parent >= ATOMIC { format!("({text})") } else { text });
            }
            ExprKind::Fn(f) => {
                let text = self.fn_expr(f, e.pos.end)?;
                return Ok(if f.arrow && parent >= ATOMIC { format!("({text})") } else { text });
            }
            _ => return self.plain(e),
        };
        Ok(if own < parent || (right && own == parent) { format!("({text})") } else { text })
    }

    /// The right side of a `near`. A range has to read as one value there,
    /// and so does anything that would swallow a `within`.
    fn comparand(&mut self, e: &Expr, followed: bool) -> Result<String> {
        if is_range(e) || (followed && precedence(e) > COMPARE && tail(e) == Tail::Open) {
            return Ok(format!("({})", self.expr(e)?));
        }
        self.graded(e, COMPARE, true)
    }

    /// The left operand of `op`, or of a `near`. A comparison groups a range,
    /// as in (20 to 40) > 35, and `@` groups the evidence it judges.
    fn left(&mut self, e: &Expr, own: u8, op: Option<BinOp>) -> Result<String> {
        let compares = op.is_none_or(BinOp::is_comparison);
        let evidence = op == Some(BinOp::At) && matches!(e.kind, ExprKind::Binary(..) | ExprKind::Near { .. });
        let swallows = match tail(e) {
            Tail::Closed => false,
            Tail::Type => matches!(op, Some(BinOp::Or | BinOp::BitAnd | BinOp::In)),
            Tail::Open => true,
        };
        // Neither of these chains to the left, so an equal operand needs
        // brackets to read back.
        let right = matches!(op, Some(BinOp::Coalesce | BinOp::To | BinOp::Pow));
        let inner = precedence(e);
        if evidence || swallows || (compares && is_range(e)) || inner < own || (right && inner == own) {
            return Ok(format!("({})", self.expr(e)?));
        }
        self.graded(e, own, right)
    }

    fn plain(&mut self, e: &Expr) -> Result<String> {
        Ok(match &e.kind {
            ExprKind::Num(v) => self.spelled(e, &Tok::Num(*v)).unwrap_or_else(|| number(*v)),
            ExprKind::Dur(v) => {
                self.spelled(e, &Tok::Dur(*v)).unwrap_or_else(|| format!("{}s", number(*v)))
            }
            ExprKind::Str(s) => {
                let mut out = String::from("\"");
                escape_into(&mut out, s, self.runs_over(e));
                out + "\""
            }
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Missing => "missing".into(),
            ExprKind::Hole => "?".into(),
            ExprKind::Name(n) => n.clone(),
            ExprKind::FString(parts) => {
                let mut out = String::from("\"");
                let broken = self.runs_over(e);
                for part in parts {
                    match part {
                        FPart::Text(t) => escape_into(&mut out, t, broken),
                        FPart::Expr(x) => out += &format!("${{{}}}", self.expr(x)?),
                    }
                }
                out + "\""
            }
            ExprKind::Match(subject, arms) => self.match_source(subject, arms)?,
            ExprKind::If { cond, then, other } => {
                let text = format!("if {} {{ {} }} else ", self.expr(cond)?, self.expr(then)?);
                let other_text = self.expr(other)?;
                match other.kind {
                    ExprKind::If { .. } => text + &other_text,
                    _ => format!("{text}{{ {other_text} }}"),
                }
            }
            ExprKind::List(items) => self.list(e, items)?,
            ExprKind::Tuple(items) => format!("({})", self.each(items)?.join(", ")),
            ExprKind::Record(items) => {
                let items: Vec<(String, &Expr)> = items
                    .iter()
                    .map(|item| match item {
                        RecordItem::Spread(x) => ("...".to_string(), x),
                        RecordItem::Field(name, x) if is_name(name) => (format!("{name}: "), x),
                        RecordItem::Field(name, x) => (format!("{}: ", string(name)), x),
                    })
                    .collect();
                format!("{{{}}}", self.items(e.pos.line, &items)?)
            }
            ExprKind::Call(f, args) => {
                let target = self.graded(f, ATOMIC, false)?;
                self.call(e, target, args)?
            }
            ExprKind::Method(obj, name, args) => {
                let target = format!("{}.{name}", self.receiver(obj)?);
                self.call(e, target, args)?
            }
            ExprKind::Maybe(x) => format!("{}?", self.receiver(x)?),
            ExprKind::Attr(obj, name) => format!("{}.{name}", self.receiver(obj)?),
            ExprKind::Index(obj, key) => {
                format!("{}[{}]", self.graded(obj, ATOMIC, false)?, self.expr(key)?)
            }
            ExprKind::Slice(obj, a, b) => {
                let obj = self.graded(obj, ATOMIC, false)?;
                format!("{obj}[{}]", self.span(a.as_deref(), b.as_deref())?)
            }
            ExprKind::Pick(obj, x, y) => {
                let obj = self.graded(obj, ATOMIC, false)?;
                format!("{obj}[{}, {}]", self.axis(x)?, self.axis(y)?)
            }
            ExprKind::Provide(layers, body) => {
                let head = self.each(layers)?.join(", ");
                let lines = self.capture(body, self.indent + 1, e.pos.end)?;
                wrapped(&format!("provide {head} {{"), lines, self.indent)
            }
            ExprKind::Unary(..) | ExprKind::Binary(..) | ExprKind::Near { .. }
            | ExprKind::As { .. } | ExprKind::Fn(_) => self.expr(e)?,
        })
    }

    /// Whether the string that starts here ends on a later line.
    fn runs_over(&self, e: &Expr) -> bool {
        let Some(line) = (e.pos.line as usize).checked_sub(1).and_then(|i| self.source.get(i)) else { return false };
        let rest: String = line.chars().skip((e.pos.col as usize).saturating_sub(1)).collect();
        // Some prefix is the whole string unless the line ends first.
        let closes = |(i, _): (usize, char)| {
            matches!(scan(&rest[..=i]).as_ref().map(|(t, _)| t.as_slice()), Ok([t, _]) if matches!(t.tok, Tok::Str(_) | Tok::FStr(_)))
        };
        rest.starts_with('"') && !rest.char_indices().filter(|(_, c)| *c == '"').any(closes)
    }

    /// The text of a literal whose author chose a spelling worth keeping,
    /// 3_200_000_000 or 1e-6. The tree holds only the value.
    fn spelled(&self, e: &Expr, want: &Tok) -> Option<String> {
        let line = self.source.get((e.pos.line as usize).checked_sub(1)?)?;
        let text: String = line
            .chars()
            .skip((e.pos.col as usize).checked_sub(1)?)
            .take_while(|c| c.is_ascii_alphanumeric() || "_.+-".contains(*c))
            .collect();
        // The run can go on past the literal, as in 1e-6+x, so the longest
        // prefix that is this one token is the literal.
        let end = (1..=text.len()).rev().find(|i| {
            matches!(scan(&text[..*i]).as_ref().map(|(toks, _)| toks.as_slice()), Ok([t, _]) if t.tok == *want)
        })?;
        let found = text[..end].to_ascii_lowercase();
        found.contains(['_', 'e']).then_some(found)
    }

    fn each(&mut self, items: &[Expr]) -> Result<Vec<String>> {
        items.iter().map(|x| self.expr(x)).collect()
    }

    fn arguments(&mut self, open: u32, args: &[Expr], named: &[(String, Expr)]) -> Result<String> {
        let args = args.iter().map(|x| (String::new(), x));
        let named = named.iter().map(|(name, x)| (format!("{name}: "), x));
        self.items(open, &args.chain(named).collect::<Vec<_>>())
    }

    /// What goes between a pair of brackets, each item with the label before
    /// it. `open` is the opening bracket's line. When the author began the
    /// items on a line below it they stay on the lines they were written on.
    fn items(&mut self, open: u32, items: &[(String, &Expr)]) -> Result<String> {
        if items.first().is_none_or(|(_, x)| first_line(x) <= open) {
            let all: Result<Vec<_>> = items.iter().map(|(label, x)| Ok(label.clone() + &self.expr(x)?)).collect();
            return Ok(all?.join(", "));
        }
        self.indent += 1;
        let mut rows: Vec<(u32, Vec<String>)> = Vec::new();
        for (label, x) in items {
            let (line, text) = (first_line(x), label.clone() + &self.expr(x)?);
            match rows.last_mut() {
                Some((last, row)) if *last == line => row.push(text),
                _ => rows.push((line, vec![text])),
            }
        }
        self.indent -= 1;
        let inner = pad(self.indent + 1);
        let rows: String = rows.iter().map(|(_, row)| format!("{inner}{},\n", row.join(", "))).collect();
        Ok(format!("\n{rows}{}", pad(self.indent)))
    }

    /// What goes before a dot. A number reads its own dot, so 3.twice()
    /// would be the number 3. and a name.
    fn receiver(&mut self, e: &Expr) -> Result<String> {
        let text = self.graded(e, ATOMIC, false)?;
        Ok(if matches!(e.kind, ExprKind::Num(_)) { format!("({text})") } else { text })
    }

    /// A call, in the spelling the author chose. A pipe chain they broke
    /// stays broken, one step a line at one indent.
    fn call(&mut self, e: &Expr, target: String, args: &Args) -> Result<String> {
        let (subject, rest) = match (args.piped, args.positional.split_first()) {
            (Pipe::None, _) | (_, None) => {
                return Ok(format!("{target}({})", self.arguments(e.pos.line, &args.positional, &args.named)?))
            }
            (_, Some(split)) => split,
        };
        let left = self.graded(subject, ATOMIC, false)?;
        let step = match args.piped {
            Pipe::Bare => format!("|> {target}"),
            _ => format!("|> {target}({})", self.arguments(e.pos.line, rest, &args.named)?),
        };
        Ok(if last_line(subject) == e.pos.line {
            format!("{left} {step}")
        } else {
            format!("{left}\n{}{step}", pad(self.indent + 1))
        })
    }

    /// A literal the author broke stays broken, with the items on the lines
    /// they were written on, so a table of data reads as a table.
    fn list(&mut self, e: &Expr, items: &[Expr]) -> Result<String> {
        if last_line(e) == e.pos.line {
            return Ok(format!("[{}]", self.each(items)?.join(", ")));
        }
        self.indent += 1;
        let mut rows: Vec<(u32, Vec<String>)> = Vec::new();
        for item in items {
            let text = self.expr(item)?;
            match rows.last_mut() {
                Some((line, row)) if *line == item.pos.line => row.push(text),
                _ => rows.push((item.pos.line, vec![text])),
            }
        }
        self.indent -= 1;
        let mut out = String::from("[\n");
        for (_, row) in rows {
            out += &format!("{}{},\n", pad(self.indent + 1), row.join(", "));
        }
        Ok(out + &pad(self.indent) + "]")
    }

    fn span(&mut self, a: Option<&Expr>, b: Option<&Expr>) -> Result<String> {
        let start = a.map(|x| self.expr(x)).transpose()?.unwrap_or_default();
        let stop = b.map(|x| self.expr(x)).transpose()?.unwrap_or_default();
        Ok(format!("{start}:{stop}"))
    }

    fn axis(&mut self, axis: &Axis) -> Result<String> {
        match axis {
            Axis::At(x) => self.expr(x),
            Axis::Span(a, b) => self.span(a.as_ref(), b.as_ref()),
        }
    }

    fn params(&mut self, params: &[Param]) -> Result<String> {
        let mut out = Vec::new();
        for p in params {
            let mut text = p.pattern.as_ref().map(pattern).unwrap_or_else(|| p.name.clone());
            if let Some(ty) = &p.ty {
                text += &format!(": {}", type_source(ty));
            }
            if let Some(default) = &p.default {
                text += &format!(" = {}", self.expr(default)?);
            }
            out.push(text);
        }
        Ok(out.join(", "))
    }

    fn fn_expr(&mut self, f: &FnExpr, end: u32) -> Result<String> {
        let ret = f.ret.as_ref().map(|t| format!(" -> {}", type_source(t))).unwrap_or_default();
        let head = format!("fn({}){ret}", self.params(&f.params)?);
        if let (true, [Stmt { kind: StmtKind::Return(Some(value)), .. }]) = (f.arrow, f.body.as_slice()) {
            return Ok(format!("{head} => {}", self.expr(value)?));
        }
        // Two statements the author put on their own lines stay there.
        let broken = f.body.len() > 1 && f.body[0].pos.line < end;
        if broken || self.breaks_apart(&f.body)? {
            let lines = self.capture(&f.body, self.indent + 1, end)?;
            return Ok(wrapped(&format!("{head} {{"), lines, self.indent));
        }
        let body = self.inline_block(&f.body)?;
        Ok(format!("{head} {{ {body} }}"))
    }

    /// Whether some pair of statements in a body, at any depth, has to stay
    /// on separate lines.
    fn breaks_apart(&mut self, body: &[Stmt]) -> Result<bool> {
        let cursor = self.next_comment;
        let (mut found, mut before) = (false, String::new());
        for s in body {
            let text = self.inline(s)?;
            found |= !before.is_empty() && runs_on(&before, &text);
            found |= match &s.kind {
                StmtKind::If { then, other, .. } => {
                    self.breaks_apart(then)? || self.breaks_apart(other.as_deref().unwrap_or(&[]))?
                }
                StmtKind::For { body, .. } | StmtKind::While { body, .. } => self.breaks_apart(body)?,
                _ => false,
            };
            before = text;
        }
        self.next_comment = cursor;
        Ok(found)
    }

    fn match_source(&mut self, subject: &Expr, arms: &[Arm]) -> Result<String> {
        let indent = self.indent;
        let head = format!("match {} {{", self.expr(subject)?);
        let mut heads = Vec::new();
        for arm in arms {
            let guard = match &arm.guard {
                Some(guard) => format!(" if {}", self.expr(guard)?),
                None => String::new(),
            };
            heads.push(pattern(&arm.pattern) + &guard);
        }
        let width = heads.iter().map(|h| h.chars().count()).max().unwrap_or(0);
        let mut lines = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            let gap = " ".repeat(width - heads[i].chars().count());
            let start = format!("{}{}{gap} =>", pad(indent + 1), heads[i]);
            match &arm.body {
                ArmBody::Block(body) => {
                    let inner = self.capture(body, indent + 2, 0)?;
                    lines.push(wrapped(&format!("{start} {{"), inner, indent + 1));
                }
                ArmBody::Expr(body) => {
                    let mut text = self.expr(body)?;
                    // Empty braces after the arrow are an empty block.
                    if text.starts_with("{}") {
                        text = format!("({text})");
                    }
                    // A line break does not end an expression before a minus,
                    // nor a type before [].
                    if heads.get(i + 1).is_some_and(|next| next.starts_with('-') || next.starts_with("[]")) {
                        text.push(',');
                    }
                    lines.push(format!("{start} {text}"));
                }
            }
        }
        Ok(wrapped(&head, lines, indent))
    }
}

fn wrapped(head: &str, lines: Vec<String>, indent: usize) -> String {
    let mut out = vec![head.to_string()];
    out.extend(lines);
    out.push(pad(indent) + "}");
    out.join("\n")
}

fn cannot_inline(kind: &StmtKind, line: u32) -> Error {
    let what = match kind {
        StmtKind::Fn(_) => "a named fn",
        StmtKind::Type { .. } => "a type declaration",
        StmtKind::AssertFails(_) => "an assert fails",
        _ => "this declaration",
    };
    Error::new(format!("cannot inline {what} in the body of an anonymous fn"), line)
        .hint("give the function a name and pass the name")
}

fn pattern(p: &Pattern) -> String {
    let with_rest = |mut parts: Vec<String>, rest: &Option<Rest>| {
        parts.extend(rest.iter().map(|r| format!("...{}", r.name)));
        parts.join(", ")
    };
    match &p.kind {
        PatternKind::Wild => "_".into(),
        PatternKind::Bind(name) => name.clone(),
        PatternKind::Lit(lit) => literal(lit),
        PatternKind::Missing => "missing".into(),
        PatternKind::Or(options) => options.iter().map(pattern).collect::<Vec<_>>().join(" or "),
        PatternKind::Record(fields, rest) => {
            let parts = fields.iter().map(|(name, sub)| match &sub.kind {
                PatternKind::Bind(bound) if bound == name => name.clone(),
                _ => format!("{name}: {}", pattern(sub)),
            });
            format!("{{{}}}", with_rest(parts.collect(), rest))
        }
        PatternKind::List(items, rest) => {
            format!("[{}]", with_rest(items.iter().map(pattern).collect(), rest))
        }
        PatternKind::Tuple(items) => format!("({})", joined(items, pattern)),
    }
}

fn foreign_decl(decl: &ForeignDecl) -> String {
    let labelled = |params: &[(String, CType)]| {
        joined(params, |(name, t)| {
            if name.is_empty() { c_type(t) } else { format!("{name}: {}", c_type(t)) }
        })
    };
    match decl {
        ForeignDecl::Struct { name, fields, .. } => format!("struct {name} {{{}}}", labelled(fields)),
        ForeignDecl::Fn { name, params, ret, .. } => {
            format!("fn {name}({}){}", labelled(params), c_return(ret))
        }
    }
}

fn c_type(t: &CType) -> String {
    match t {
        CType::Scalar(name) | CType::Struct(name, _) => name.clone(),
        CType::Callback(params, ret) => format!("fn({}){}", joined(params, c_type), c_return(ret)),
    }
}

fn c_return(t: &CType) -> String {
    match t {
        CType::Scalar(name) if name == "nil" => String::new(),
        _ => format!(" -> {}", c_type(t)),
    }
}

fn format_code(src: &str) -> Result<String> {
    let (_, comments) = scan(src)?;
    Formatter::new(src, comments).program(&parse(src)?)
}

fn format_once(src: &str) -> Result<String> {
    let mut out = String::with_capacity(src.len());
    let mut copied = 0;
    for cell in cells(src).into_iter().filter(|c| c.kind == CellKind::Code) {
        out += &src[copied..cell.start];
        // A cell parses in isolation, so its lines restart at one, and the
        // reader has the whole file open.
        out += &format_code(&src[cell.start..cell.end]).map_err(|mut e| {
            if e.line > 0 {
                e.line += cell.start_line - 1;
            }
            e
        })?;
        copied = cell.end;
    }
    Ok(out + &src[copied..])
}

/// Formats a program. The result is a fixed point.
///
/// Whether a list or a chain breaks depends on the lines its parts sit on,
/// and one pass can move those parts, as when a match written on one line
/// opens out inside a list. Another pass lays out what surrounds them.
pub fn format_source(src: &str) -> Result<String> {
    let mut text = format_once(src)?;
    for _ in 0..16 {
        let next = format_once(&text)?;
        if next == text {
            break;
        }
        text = next;
    }
    Ok(text)
}
