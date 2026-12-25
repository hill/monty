//! `@derive(...)` as source. Each derive writes monty a person could have
//! written, and `monty expand` prints it.
//!
//! What a derive writes is a module named after the type or service it is on.
//! It is checked with the file's own types, services and layers in scope,
//! because its functions take and return them.

mod args;
mod cli;
mod csv;
mod gen;
mod http;
mod module;
mod row;
mod types;

use module::Module;
use monty_syntax::ast::*;
use monty_syntax::{Error, Result};
use types::{Shape, Types};

/// The derives, and whether each belongs on a type or on a service.
const DERIVES: &[(&str, bool)] =
    &[("Row", true), ("Csv", true), ("Args", true), ("Gen", true), ("Http", false), ("Cli", false)];

/// The source every derive in a file writes, as (module name, monty source)
/// in the order of the declarations.
pub fn expand(program: &Block) -> Result<Vec<(String, String)>> {
    let types = Types::of(program);
    let mut out = Vec::new();
    for stmt in program {
        let mut module = Module::default();
        let mut seen: Vec<&str> = Vec::new();
        for attr in stmt.attrs.iter().filter(|a| a.name == "derive") {
            if attr.args.is_empty() || !attr.named.is_empty() {
                return Err(Error::new("@derive takes the names of what to write", attr.pos.line).hint("@derive(Row, Csv)"));
            }
            for arg in &attr.args {
                let ask = Ask::read(arg, attr.pos.line)?;
                if seen.contains(&ask.derive) {
                    return Err(Error::new(format!("{} is derived twice", ask.derive), ask.line));
                }
                seen.push(ask.derive);
                module.begin(ask.derive);
                apply(&types, stmt, &ask, &mut module)?;
            }
        }
        if !seen.is_empty() {
            let name = name_of(stmt);
            out.push((name.to_string(), module.source(name)?));
        }
    }
    Ok(out)
}

/// Parses a file and puts what its derives write into the tree, each as a
/// `Module` after the declaration it came from.
pub fn parse(src: &str) -> Result<Block> {
    let (program, mut last_id) = monty_syntax::parse_from(src, 0)?;
    let derives = |s: &Stmt| s.attrs.iter().find(|a| a.name == "derive").map(|a| a.pos);
    if !program.iter().any(|s| derives(s).is_some()) {
        return Ok(program);
    }
    let mut written = expand(&program)?.into_iter();
    let mut out = Vec::with_capacity(program.len());
    for stmt in program {
        let at = derives(&stmt);
        out.push(stmt);
        let Some(pos) = at else { continue };
        let Some((name, source)) = written.next() else { continue };
        let (body, last) = monty_syntax::parse_from(&source, last_id)
            .map_err(|e| Error::new(format!("what @derive wrote for {name} does not parse: {}", e.message), pos.line))?;
        last_id = last;
        out.push(Stmt { pos, kind: StmtKind::Module { name, body }, doc: None, attrs: Vec::new() });
    }
    Ok(out)
}

fn name_of(stmt: &Stmt) -> &str {
    match &stmt.kind {
        StmtKind::Type { name, .. } => name,
        StmtKind::Service(s) => &s.name,
        StmtKind::Layer(l) => &l.name,
        StmtKind::Fn(f) => &f.sig.name,
        _ => "",
    }
}

fn apply(types: &Types, stmt: &Stmt, ask: &Ask, module: &mut Module) -> Result<()> {
    match &stmt.kind {
        StmtKind::Type { name, tyvars, ty } if ask.on_type() => {
            if !tyvars.is_empty() {
                return Err(Error::new(format!("{} cannot tell what {name}[{}] holds", ask.derive, tyvars.join(", ")), ask.line)
                    .hint(format!("name the type you mean, as in type Nums = {name}[num]")));
            }
            let on = On { types, name, ty, doc: stmt.doc.as_ref(), ask };
            match ask.derive {
                "Row" => row::derive(&on, module),
                "Csv" => csv::derive(&on, module),
                "Args" => args::derive(&on, module),
                _ => gen::derive(&on, module),
            }
        }
        StmtKind::Service(service) if !ask.on_type() => {
            for op in &service.ops {
                if op.params.iter().any(|p| p.ty.is_none() || p.name.is_empty()) {
                    return Err(Error::new(format!("{} needs a name and a type for every argument of {}", ask.derive, op.name), op.pos.line));
                }
                if !op.tyvars.names.is_empty() {
                    return Err(Error::new(format!("{} cannot carry the generic operation {}", ask.derive, op.name), op.pos.line));
                }
            }
            match ask.derive {
                "Http" => http::derive(types, service, stmt.doc.as_ref(), ask, module),
                _ => cli::derive(types, service, stmt.doc.as_ref(), ask, module),
            }
        }
        _ => {
            let right = if ask.on_type() { "type" } else { "service" };
            Err(Error::new(format!("{} is for a {right}, and {} is not one", ask.derive, name_of(stmt)), ask.line)
                .hint(on_hint(!ask.on_type())))
        }
    }
}

fn on_hint(service: bool) -> String {
    let fits: Vec<&str> = DERIVES.iter().filter(|(_, on_type)| *on_type == service).map(|(n, _)| *n).collect();
    format!("a {} takes {}", if service { "type" } else { "service" }, fits.join(", "))
}

/// One name inside `@derive(...)`, with the settings it was given.
pub(crate) struct Ask {
    pub derive: &'static str,
    pub line: u32,
    settings: Vec<(String, String)>,
}

impl Ask {
    fn read(arg: &Expr, line: u32) -> Result<Ask> {
        let line = if arg.pos.line > 0 { arg.pos.line } else { line };
        let (name, args) = match &arg.kind {
            ExprKind::Name(name) => (name, None),
            ExprKind::Call(f, args) => match &f.kind {
                ExprKind::Name(name) => (name, Some(args)),
                _ => return Err(unknown("that", line)),
            },
            _ => return Err(unknown("that", line)),
        };
        let derive = DERIVES.iter().map(|(n, _)| *n).find(|n| n == name).ok_or_else(|| unknown(name, line))?;
        let allowed: &[&str] = match derive {
            "Row" => &["key", "table"],
            "Args" | "Cli" => &["name"],
            _ => &[],
        };
        let mut settings = Vec::new();
        if let Some(args) = args {
            if !args.positional.is_empty() {
                return Err(Error::new(format!("{derive} takes its settings by name"), line));
            }
            for (key, value) in &args.named {
                let ExprKind::Str(text) = &value.kind else {
                    return Err(Error::new(format!("{key} wants plain text"), line).hint(format!("{derive}({key}: \"...\")")));
                };
                if !allowed.contains(&key.as_str()) {
                    let e = Error::new(format!("{derive} has no setting {key}"), line);
                    return Err(if allowed.is_empty() { e } else { e.hint(format!("it has {}", allowed.join(" and "))) });
                }
                settings.push((key.clone(), text.clone()));
            }
        }
        Ok(Ask { derive, line, settings })
    }

    fn on_type(&self) -> bool {
        DERIVES.iter().any(|(n, on_type)| *n == self.derive && *on_type)
    }

    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

fn unknown(name: &str, line: u32) -> Error {
    let all: Vec<&str> = DERIVES.iter().map(|(n, _)| *n).collect();
    Error::new(format!("there is no derive named {name}"), line).hint(all.join(", "))
}

/// The type a derive is on.
pub(crate) struct On<'a> {
    pub types: &'a Types<'a>,
    pub name: &'a str,
    pub ty: &'a TypeExpr,
    pub doc: Option<&'a Doc>,
    pub ask: &'a Ask,
}

impl On<'_> {
    /// The fields of the record, for a derive that needs one.
    pub fn fields(&self) -> Result<Vec<TypeField>> {
        match self.types.shape(self.ty, self.ask.line)?.base() {
            Shape::Record(fields) if fields.is_empty() => {
                Err(Error::new(format!("{} has no fields for {} to work with", self.name, self.ask.derive), self.ask.line))
            }
            Shape::Record(fields) => {
                for f in fields {
                    if let Some(bad) = types::unwritable(self.types, &f.ty, self.ask.line)? {
                        return Err(Error::new(
                            format!("{} cannot carry {}.{}, because {bad} has no written form", self.ask.derive, self.name, f.name),
                            self.ask.line,
                        )
                        .hint("keep a path or an id in its place"));
                    }
                }
                Ok(fields.clone())
            }
            _ => Err(Error::new(format!("{} wants a record, and {} is not one", self.ask.derive, self.name), self.ask.line)
                .hint(format!("type {} = {{id: num, name: str}}", self.name))),
        }
    }
}
