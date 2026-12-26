//! Type names in scope, and turning a written type into a resolved one.

use crate::{Error, Result};
use monty_check::algebra::open;
use monty_check::types::{Field, FnMeta, FnType, Knot, RecordType, Refinement};
use monty_check::{Ty, Type};
use monty_syntax::ast::{Lit, TypeExpr};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct Decl {
    vars: Vec<String>,
    body: TypeExpr,
    /// What an ordinary declaration resolved to, so that every use of a name
    /// shares one type and with it one compiled predicate.
    done: RefCell<Option<Ty>>,
    /// The arguments it is being resolved at, and what a mention of it from
    /// the inside stands for.
    busy: RefCell<Vec<(Vec<Ty>, Rc<Knot>)>>,
}

#[derive(Default)]
pub struct TypeEnv {
    parent: Option<Rc<TypeEnv>>,
    decls: RefCell<HashMap<String, Rc<Decl>>>,
    modules: RefCell<HashMap<String, Rc<TypeEnv>>>,
}

/// See `TypeEnv::snapshot`.
pub struct Declared(HashMap<String, Rc<Decl>>, HashMap<String, Rc<TypeEnv>>);

type Bound<'a> = HashMap<&'a str, Ty>;

impl TypeEnv {
    pub fn child(parent: &Rc<TypeEnv>) -> Rc<TypeEnv> {
        Rc::new(TypeEnv { parent: Some(parent.clone()), ..Default::default() })
    }

    pub fn parent(&self) -> Option<Rc<TypeEnv>> {
        self.parent.clone()
    }

    pub fn declare(&self, name: &str, vars: &[String], body: &TypeExpr) {
        let decl = Decl { vars: vars.to_vec(), body: body.clone(), done: RefCell::new(None), busy: RefCell::default() };
        self.decls.borrow_mut().insert(name.into(), Rc::new(decl));
    }

    pub fn forget(&self, names: &[String]) {
        self.decls.borrow_mut().retain(|n, _| !names.contains(n));
        self.modules.borrow_mut().retain(|n, _| !names.contains(n));
    }

    pub fn snapshot(&self) -> Declared {
        Declared(self.decls.borrow().clone(), self.modules.borrow().clone())
    }

    pub fn go_back(&self, to: Declared) {
        self.decls.replace(to.0);
        self.modules.replace(to.1);
    }

    pub fn import(&self, alias: &str, types: &Rc<TypeEnv>) {
        self.modules.borrow_mut().insert(alias.into(), types.clone());
    }

    fn find(self: &Rc<Self>, name: &str) -> Option<(Rc<Decl>, Rc<TypeEnv>)> {
        if let Some((alias, rest)) = name.split_once('.') {
            if let Some(types) = self.modules.borrow().get(alias) {
                return types.find(rest);
            }
        } else if let Some(decl) = self.decls.borrow().get(name) {
            return Some((decl.clone(), self.clone()));
        }
        self.parent.as_ref()?.find(name)
    }

    pub fn resolve(self: &Rc<Self>, t: &TypeExpr) -> Result<Ty> {
        self.with(t, &Bound::new())
    }

    fn with(self: &Rc<Self>, t: &TypeExpr, bound: &Bound) -> Result<Ty> {
        let all = |ts: &[TypeExpr]| ts.iter().map(|t| self.with(t, bound)).collect::<Result<Vec<_>>>();
        Ok(Rc::new(match t {
            TypeExpr::Named(name, pos) => return self.named(name, bound).map_err(|e| e.at(pos.line)),
            TypeExpr::App(name, args, pos) => return self.apply(name, all(args)?).map_err(|e| e.at(pos.line)),
            TypeExpr::Quantity(_) => Type::Num,
            TypeExpr::List(t) => Type::List(self.with(t, bound)?),
            TypeExpr::Opt(t) => Type::Opt(self.with(t, bound)?),
            TypeExpr::Tuple(ts) => Type::Tuple(all(ts)?),
            TypeExpr::Fn(params, ret) => Type::Fn(FnType {
                params: all(params)?,
                ret: self.with(ret, bound)?,
                tyvars: vec![],
                ordered: vec![],
                written: vec![],
                nums: vec![],
                numeric: vec![],
                meta: FnMeta::default(),
                needs: vec![],
            }),
            TypeExpr::Record(fields) => {
                let field = |f: &monty_syntax::ast::TypeField| {
                    Ok(Field { name: f.name.as_str().into(), ty: self.with(&f.ty, bound)?, default: f.default.clone() })
                };
                Type::Record(RecordType { fields: fields.iter().map(field).collect::<Result<_>>()? })
            }
            TypeExpr::Lit(l) => Type::Lit(l.clone()),
            TypeExpr::Union(ls) => Type::Union(ls.clone()),
            TypeExpr::Refined(base, pred) => {
                Type::Refined(Rc::new(Refinement { base: self.with(base, bound)?, pred: Rc::new((**pred).clone()) }))
            }
            TypeExpr::And(a, b) => {
                let (a, b) = (self.with(a, bound)?, self.with(b, bound)?);
                let (Type::Record(a), Type::Record(b)) = (&*open(&a), &*open(&b)) else {
                    return Err(Error::new("& wants two record types", 0));
                };
                let mut fields = a.fields.clone();
                for f in &b.fields {
                    match fields.iter_mut().find(|g| g.name == f.name) {
                        Some(g) => *g = f.clone(),
                        None => fields.push(f.clone()),
                    }
                }
                Type::Record(RecordType { fields })
            }
        }))
    }

    fn named(self: &Rc<Self>, name: &str, bound: &Bound) -> Result<Ty> {
        if let Some(t) = bound.get(name) {
            return Ok(t.clone());
        }
        let Some((decl, env)) = self.find(name) else {
            return Ok(Rc::new(match name {
                "num" => Type::Num,
                "str" => Type::Str,
                "bool" => Type::Bool,
                "dur" => Type::Dur,
                "nil" => Type::Nil,
                "missing" => Type::Missing,
                "Json" => Type::Json,
                "View" => Type::View,
                "Image" | "Region" | "Colour" | "Audio" | "Video" | "Clip" | "Transcript" | "Socket" | "Cell"
                | "Ptr" => Type::Opaque(name.into()),
                _ => return Err(Error::new(format!("unknown type '{name}'"), 0)),
            }));
        };
        if !decl.vars.is_empty() {
            let n = decl.vars.len();
            let s = if n == 1 { "" } else { "s" };
            let nums = vec!["num"; n].join(", ");
            return Err(Error::new(format!("{name} wants {n} type argument{s}, as in {name}[{nums}]"), 0));
        }
        if let Some(t) = &*decl.done.borrow() {
            return Ok(t.clone());
        }
        let t = env.enter(name, &decl, vec![])?;
        *decl.done.borrow_mut() = Some(t.clone());
        Ok(t)
    }

    /// Resolves a declaration's body at some arguments. A mention of the same
    /// thing from the inside gives a knot, which is tied on the way out.
    fn enter(self: &Rc<Self>, name: &str, decl: &Decl, args: Vec<Ty>) -> Result<Ty> {
        if let Some((_, knot)) = decl.busy.borrow().iter().find(|(at, _)| *at == args) {
            return Ok(Rc::new(Type::Rec(knot.clone(), vec![])));
        }
        let knot = Knot::new(name.into(), vec![]);
        decl.busy.borrow_mut().push((args.clone(), knot.clone()));
        let t = self.with(&decl.body, &decl.vars.iter().map(String::as_str).zip(args).collect());
        decl.busy.borrow_mut().pop();
        let t = t?;
        if Rc::strong_count(&knot) > 1 {
            knot.tie(t.clone());
        }
        Ok(t)
    }

    fn apply(self: &Rc<Self>, name: &str, args: Vec<Ty>) -> Result<Ty> {
        if let Some((decl, env)) = self.find(name) {
            if decl.vars.is_empty() {
                return Err(Error::new(format!("{name} is not generic and takes no type arguments"), 0));
            }
            if decl.vars.len() != args.len() {
                let wants = format!("{name} wants {} type arguments, got {}", decl.vars.len(), args.len());
                return Err(Error::new(wants, 0));
            }
            return env.enter(name, &decl, args);
        }
        Ok(Rc::new(match (name, &args[..]) {
            ("Stream", [t]) => Type::Stream(t.clone()),
            ("Dist", [t]) => Type::Dist(t.clone()),
            ("Set", [t]) => Type::Set(t.clone()),
            ("Table", [t]) => Type::Table(t.clone()),
            ("Column", [t]) => Type::Col(t.clone()),
            ("Map", [k, v]) => Type::Map(k.clone(), v.clone()),
            _ => return Err(Error::new(format!("unknown type '{name}'"), 0)),
        }))
    }
}

/// A type as it was written.
pub fn show(t: &TypeExpr) -> String {
    let all = |ts: &[TypeExpr]| ts.iter().map(show).collect::<Vec<_>>().join(", ");
    let atom = |t: &TypeExpr| match t {
        TypeExpr::Fn(..) | TypeExpr::Union(_) | TypeExpr::Refined(..) => format!("({})", show(t)),
        _ => show(t),
    };
    match t {
        TypeExpr::Named(n, _) => n.clone(),
        TypeExpr::App(n, args, _) => format!("{n}[{}]", all(args)),
        TypeExpr::Quantity(_) => "num".into(),
        TypeExpr::List(t) => format!("{}[]", atom(t)),
        TypeExpr::Opt(t) => format!("{}?", atom(t)),
        TypeExpr::Tuple(ts) => format!("({})", all(ts)),
        TypeExpr::Fn(ps, r) => format!("fn({}) -> {}", all(ps), show(r)),
        TypeExpr::Record(fields) => {
            let field = |f: &monty_syntax::ast::TypeField| match &f.default {
                Some(d) => format!("{}: {} = {}", f.name, show(&f.ty), literal(d)),
                None => format!("{}: {}", f.name, show(&f.ty)),
            };
            format!("{{{}}}", fields.iter().map(field).collect::<Vec<_>>().join(", "))
        }
        TypeExpr::Lit(l) => literal(l),
        TypeExpr::Union(ls) => union(ls),
        TypeExpr::Refined(t, p) => format!("{} where {}", show(t), monty_check::print::expr(p)),
        TypeExpr::And(a, b) => format!("{} & {}", show(a), show(b)),
    }
}

pub fn literal(l: &Lit) -> String {
    match l {
        Lit::Num(n) => crate::text::number(*n),
        Lit::Str(s) => crate::text::string_source(s),
        Lit::Bool(b) => b.to_string(),
        Lit::Dur(s) => crate::text::duration(*s),
    }
}

pub fn union(ls: &[Lit]) -> String {
    ls.iter().map(literal).collect::<Vec<_>>().join(" or ")
}
