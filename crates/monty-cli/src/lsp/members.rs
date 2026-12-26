//! What can follow a dot, and where each of those is declared.

use super::analysis::{derived, Analysis};
use crate::doc::describe;
use monty_check::algebra::{self, Subst};
use monty_check::services::PRELUDE_SOURCE;
use monty_check::signatures::{by_name, table, Sig};
use monty_check::{own_name, Loader, Module, Target, Ty, Type};
use monty_syntax::ast::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Function,
    Method,
    Field,
    Type,
    Value,
    Service,
}

/// A file and the place in it, by the checker's line and column. No file is
/// the program itself.
#[derive(Clone)]
pub struct Home {
    pub path: Option<PathBuf>,
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

pub struct Member {
    pub name: String,
    pub kind: Kind,
    /// As its author would declare it.
    pub text: String,
    pub doc: String,
    pub home: Option<Home>,
    /// What a call takes, and what the parameters are called.
    pub call: Option<Call>,
}

#[derive(Clone)]
pub struct Call {
    pub label: String,
    /// Each parameter as it reads in the label, with its name.
    pub params: Vec<(String, String)>,
    /// The ones a caller may give by name.
    pub nameable: Vec<String>,
}

pub fn members(a: &Analysis, ty: &Ty) -> Vec<Member> {
    let mut out: Vec<Member> = Vec::new();
    match &**ty {
        Type::Module(m) => match a.loader().module(&m.name) {
            Some(module) => out.extend(exports(a.loader(), &module)),
            None => out.extend(written(a, &m.name)),
        },
        Type::Service(s) => {
            out.extend(operations(a, &s.name));
            out.extend(written(a, &s.name));
        }
        Type::Record(r) => out.extend(r.fields.iter().map(|f| Member {
            name: f.name.to_string(),
            kind: Kind::Field,
            text: format!("{}: {}", f.name, a.pretty(&f.ty)),
            doc: String::new(),
            home: field_home(a, ty, &f.name),
            call: match &*f.ty {
                Type::Fn(_) => call_of(a, &f.name, &f.ty),
                _ => None,
            },
        })),
        Type::Table(row) => {
            if let Type::Record(r) = &*algebra::widen(row) {
                out.extend(r.fields.iter().map(|f| Member {
                    name: f.name.to_string(),
                    kind: Kind::Field,
                    text: format!("{}: Column[{}]", f.name, a.pretty(&f.ty)),
                    doc: String::new(),
                    home: field_home(a, row, &f.name),
                    call: None,
                }));
            }
        }
        _ => {}
    }
    let methods = table().all().iter().filter(|s| answers(ty, s));
    out.extend(methods.map(method));
    out.extend(functions_taking(a, ty));
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| !m.name.starts_with('_') && seen.insert(m.name.clone()));
    out
}

/// Whether a method in the table is one a value of this type has. `sum` says
/// `num[]`, so a list of records is not offered it.
fn answers(ty: &Ty, sig: &Sig) -> bool {
    let of = |inner: &Ty, only: &str, any: &str| {
        let inner = algebra::widen(inner);
        let wants = match sig.recv.strip_prefix("Column[").and_then(|r| r.strip_suffix(']')).or(sig.recv.strip_suffix("[]")) {
            Some("num") => algebra::numeric(&inner),
            Some("bool") => *inner == Type::Bool,
            _ => true,
        };
        (sig.key == any || sig.key.starts_with(only)) && wants
    };
    match &*algebra::widen(ty) {
        Type::List(x) => of(x, "T[]", "T[]"),
        Type::Col(x) => of(x, "Column[", "Column[T]"),
        Type::Str => sig.key == "str",
        Type::Stream(_) => sig.key == "Stream[T]",
        Type::Map(..) => sig.key == "Map[K, V]",
        Type::Set(_) => sig.key == "Set[T]",
        Type::Table(_) => sig.key == "Table[T]",
        Type::Json => sig.key == "Json",
        Type::Opaque(name) => sig.key == &**name,
        _ => false,
    }
}

pub fn method(sig: &Sig) -> Member {
    let params = sig.params.iter().map(|p| {
        let mark = if p.optional { "?" } else { "" };
        (p.name.to_string(), format!("{}{mark}: {}", p.name, p.ty))
    });
    let params: Vec<_> = params.collect();
    let shown: Vec<&str> = params.iter().map(|(_, text)| text.as_str()).collect();
    let label = format!("{}.{}({}) -> {}", sig.recv, sig.name, shown.join(", "), sig.ret);
    Member {
        name: sig.name.to_string(),
        kind: Kind::Method,
        text: label.clone(),
        doc: sig.doc.to_string(),
        home: None,
        call: Some(Call {
            label,
            params,
            nameable: sig.params.iter().filter(|p| p.named_only).map(|p| p.name.to_string()).collect(),
        }),
    }
}

/// Every meaning of a method, for a receiver nothing is known about. To pick
/// one would describe the wrong method.
pub fn meanings(name: &str) -> Vec<Member> {
    by_name(name).map(method).collect()
}

/// The functions a value can be handed to with a dot, because one module
/// declares both its type and a function that takes it first.
fn functions_taking(a: &Analysis, ty: &Ty) -> Vec<Member> {
    if !matches!(**ty, Type::Record(_) | Type::Opaque(_) | Type::Refined(_) | Type::Union(_)) {
        return Vec::new();
    }
    let first_takes = |t: &Ty| match &**t {
        Type::Fn(f) => f.params.first().is_some_and(|p| {
            matches!(**p, Type::Record(_) | Type::Opaque(_) | Type::Refined(_) | Type::Union(_))
                && Subst::default().assignable(ty, p)
        }),
        _ => false,
    };
    let mut modules: Vec<Rc<Module>> = a.modules().into_iter().map(|(_, m)| m).collect();
    if let Type::Opaque(id) = &**ty {
        modules.extend(id.rsplit_once("::").and_then(|(key, _)| a.loader().module(key)));
    }
    let mut out = Vec::new();
    for module in modules {
        let takes = |name: &str| module.values.iter().any(|(n, b)| **n == *name && first_takes(&b.ty));
        out.extend(exports(a.loader(), &module).into_iter().filter(|m| takes(&m.name)));
    }
    let own = |name: &str| a.checked.occs.iter().any(|o| &*o.name == name && first_takes(&o.ty));
    out.extend(declarations(&a.tree, None, &HashMap::new()).into_iter().filter(|m| m.kind == Kind::Function && own(&m.name)));
    let mark = own_name(ty, "");
    for m in &mut out {
        if let Some(short) = mark.as_deref().and_then(|mark| m.name.strip_prefix(mark)) {
            m.name = short.to_string();
        }
        // The receiver is already written.
        if let Some(call) = &mut m.call {
            if !call.params.is_empty() {
                let (name, _) = call.params.remove(0);
                call.nameable.retain(|n| *n != name);
            }
        }
    }
    out
}

/// What a module gives away. A folder is one module of many files, so each
/// is read on its own to say where a name is.
fn exports(loader: &Loader, module: &Module) -> Vec<Member> {
    let printer = |t: &Ty| algebra::pretty(t, &|x: &Ty| {
        module.types.iter().find(|(_, vars, known)| vars.is_empty() && known == x).map(|(n, ..)| n.to_string())
    });
    let types: HashMap<String, String> = module.values.iter().map(|(n, b)| (n.to_string(), printer(&b.ty))).collect();
    let files: Vec<PathBuf> = match &module.target {
        Target::Shipped(_) => return declarations(&module.tree, None, &types).into_iter().map(nowhere).collect(),
        Target::Path(p) if p.is_dir() => files_in(p),
        Target::Path(p) => return declarations(&module.tree, Some(p), &types),
    };
    let read = |p: &PathBuf| {
        let source = loader.source(&Target::Path(p.clone())).ok()?;
        Some(declarations(&monty_syntax::parse(&source).ok()?, Some(p), &types))
    };
    files.iter().filter_map(read).flatten().collect()
}

fn nowhere(m: Member) -> Member {
    Member { home: None, ..m }
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<PathBuf> = entries.filter(|p| p.extension().is_some_and(|e| e == "mt")).collect();
    files.sort();
    files
}

/// Every declaration at the top of a tree.
pub fn declarations(tree: &[Stmt], path: Option<&Path>, types: &HashMap<String, String>) -> Vec<Member> {
    let member = |s: &Stmt| {
        let (name, kind, text) = describe(&s.kind, types).ok().flatten()?;
        let kind = match kind {
            "fn" | "native fn" => Kind::Function,
            "type" | "native type" => Kind::Type,
            "service" => Kind::Service,
            _ => Kind::Value,
        };
        let params: Option<&[Param]> = match &s.kind {
            StmtKind::Fn(f) => Some(&f.sig.params),
            StmtKind::NativeFn(sig) => Some(&sig.params),
            StmtKind::Layer(l) => Some(&l.params),
            _ => None,
        };
        let len = name.chars().count() as u32;
        Some(Member {
            call: params.map(|p| call_from(&text, p)),
            doc: s.doc.as_ref().map(|d| d.text.clone()).unwrap_or_default(),
            home: Some(Home { path: path.map(Path::to_path_buf), line: s.pos.line, col: s.pos.col, len }),
            name,
            kind,
            text,
        })
    };
    tree.iter().filter_map(member).collect()
}

/// The parameters as they read in a declaration, so an editor can underline
/// the one being written.
fn call_from(text: &str, params: &[Param]) -> Call {
    let names = params.iter().map(|p| match &p.pattern {
        Some(_) => String::new(),
        None => p.name.clone(),
    });
    let label = text.strip_prefix("fn ").or(text.strip_prefix("layer ")).unwrap_or(text).to_string();
    let open = label.find('(').map_or(label.len(), |i| i + 1);
    let params: Vec<(String, String)> = names.zip(split_top(&label[open..])).collect();
    let nameable = params.iter().map(|(n, _)| n.clone()).filter(|n| !n.is_empty()).collect();
    Call { label, params, nameable }
}

/// The parts of an argument list, up to the bracket that ends it.
fn split_top(text: &str) -> Vec<String> {
    let (mut depth, mut quoted, mut parts) = (0, false, vec![String::new()]);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                parts.last_mut().expect("there is always one part").extend([Some(c), chars.next()].into_iter().flatten());
                continue;
            }
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("there is always one part").push(c);
    }
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// A function known by its type alone.
pub fn call_of(a: &Analysis, name: &str, ty: &Ty) -> Option<Call> {
    let Type::Fn(f) = &**ty else { return None };
    let required = f.required();
    let params: Vec<(String, String)> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = f.meta.names.get(i).map(|n| n.to_string()).unwrap_or_default();
            let lead = if name.is_empty() { String::new() } else { format!("{name}: ") };
            let default = if i >= required { " = ..." } else { "" };
            (name, format!("{lead}{}{default}", a.pretty(p)))
        })
        .collect();
    let nameable = params.iter().map(|(n, _)| n.clone()).filter(|n| !n.is_empty()).collect();
    let shown: Vec<&str> = params.iter().map(|(_, text)| text.as_str()).collect();
    Some(Call { label: format!("{name}({}) -> {}", shown.join(", "), a.pretty(&f.ret)), params, nameable })
}

/// The operations of a service, from the declaration that has its identity.
fn operations(a: &Analysis, id: &str) -> Vec<Member> {
    let (home, name) = id.rsplit_once("::").unwrap_or(("", id));
    let owner = a.loader().module(home);
    let find = |tree: &[Stmt], path: Option<&Path>, known: bool| {
        tree.iter().find_map(|s| match &s.kind {
            StmtKind::Service(def) if def.name == name => {
                Some(def.ops.iter().map(|op| operation(op, path, known)).collect::<Vec<_>>())
            }
            _ => None,
        })
    };
    if let Some(module) = owner {
        let path = match &module.target {
            Target::Path(p) if !p.is_dir() => Some(p.as_path()),
            _ => None,
        };
        return find(&module.tree, path, path.is_some()).unwrap_or_default();
    }
    let host = || find(&monty_syntax::parse(PRELUDE_SOURCE).ok()?, None, false);
    find(&a.tree, None, true).or_else(host).unwrap_or_default()
}

fn operation(op: &Signature, path: Option<&Path>, known: bool) -> Member {
    let text = StmtKind::NativeFn(Box::new(op.clone()));
    let text = describe(&text, &HashMap::new()).ok().flatten().map(|(_, _, t)| t).unwrap_or_default();
    let len = op.name.chars().count() as u32;
    Member {
        name: op.name.clone(),
        kind: Kind::Method,
        doc: op.doc.as_ref().map(|d| d.text.clone()).unwrap_or_default(),
        home: known.then(|| Home { path: path.map(Path::to_path_buf), line: op.pos.line, col: op.pos.col, len }),
        call: Some(call_from(&text, &op.params)),
        text,
    }
}

/// What a derive wrote on a type or a service. There is no source for it to
/// point at but the attribute that asked for it.
fn written(a: &Analysis, key: &monty_check::Name) -> Vec<Member> {
    let Some((body, pos, owner)) = derived(a, key) else { return Vec::new() };
    let path = match owner.as_ref().map(|m| &m.target) {
        Some(Target::Path(p)) => Some(p.clone()),
        Some(Target::Shipped(_)) => return declarations(&body, None, &HashMap::new()).into_iter().map(nowhere).collect(),
        None => None,
    };
    let home = Home { path, line: pos.line, col: pos.col, len: "derive".len() as u32 };
    let mut all = declarations(&body, None, &HashMap::new());
    all.iter_mut().for_each(|m| m.home = Some(home.clone()));
    all.retain(|m| matches!(m.kind, Kind::Function | Kind::Value));
    all
}

/// The line that declares a field. The tree keeps no position for one, so
/// this reads the declaration of the type it belongs to.
fn field_home(a: &Analysis, ty: &Ty, field: &str) -> Option<Home> {
    let owner = a.pretty(ty);
    let decl = a.tree.iter().find(|s| matches!(&s.kind, StmtKind::Type { name, .. } if *name == owner))?;
    let (tokens, _) = monty_syntax::lexer::scan(&a.program.source).ok()?;
    let from = tokens.iter().position(|t| (t.line, t.col) == (decl.pos.line, decl.pos.col))?;
    let (mut depth, mut before) = (0, None);
    for pair in tokens[from + 1..].windows(2) {
        use monty_syntax::lexer::Tok;
        match &pair[0].tok {
            Tok::Op("{" | "(" | "[") => depth += 1,
            Tok::Op("}" | ")" | "]") if depth <= 1 => return None,
            Tok::Op("}" | ")" | "]") => depth -= 1,
            Tok::Name(name) if depth == 1 && name == field && pair[1].tok == Tok::Op(":") => {
                let len = field.chars().count() as u32;
                before = Some(Home { path: None, line: pair[0].line, col: pair[0].col, len });
            }
            _ => {}
        }
        if before.is_some() {
            break;
        }
    }
    before
}
