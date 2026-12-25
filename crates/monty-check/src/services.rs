//! Services, the layers that answer them, and the C a program declares.

use crate::algebra::{fresh_id, function, nil, num, opaque, opt, record, short, text};
use crate::checker::{span_of, Binding, Checker, Head, Scope};
use crate::effects::Span;
use crate::loader::Loader;
use crate::types::*;
use monty_syntax::ast::*;
use rustc_hash::FxHashMap;
use std::rc::Rc;

/// The names every program starts with. The host answers each service, so
/// needing one is never a mistake at the top level.
pub struct Prelude {
    pub(crate) values: FxHashMap<Name, Binding>,
    pub(crate) host: Vec<Name>,
}

thread_local! {
    static PRELUDE: Rc<Prelude> = Rc::new(build_prelude());
}

/// The declarations of the host services, for the compiler and for docs.
pub const PRELUDE_SOURCE: &str = include_str!("prelude.mt");

pub fn prelude() -> Rc<Prelude> {
    PRELUDE.with(Rc::clone)
}

fn build_prelude() -> Prelude {
    let tree = monty_syntax::parse(PRELUDE_SOURCE).expect("the prelude parses");
    let mut c = Checker::build(None, "".into(), Loader::new([]), None);
    let out = c.check(&tree);
    assert!(out.diags.is_empty(), "the prelude checks: {:?}", out.diags);
    let mut values: FxHashMap<Name, Binding> = c.names().map(|(n, b)| (n.clone(), b.clone())).collect();
    let host = values.keys().cloned().collect();
    // Files in memory, by path. A path is seldom a field name, so the files
    // come as a map, or as a record when the names allow it.
    if let Some(Type::Service(fs)) = values.get("Fs").map(|b| &*b.ty) {
        let layer = Rc::new(Type::Layer(fs.clone()));
        let files = Rc::new(Type::Map(text(), text()));
        let mut ty = function(vec![files], layer);
        if let Some(Type::Fn(f)) = Rc::get_mut(&mut ty) {
            f.meta.names = vec!["files".into()];
        }
        let at = Span { line: 0, col: 0, end: 0 };
        values.insert("MemFs".into(), Binding::new(ty, at));
    }
    Prelude { values, host }
}

impl Checker {
    pub(crate) fn is_host(&self, service: &str) -> bool {
        self.prelude.as_ref().is_some_and(|p| p.host.iter().any(|h| **h == *service))
    }

    /// The type a dotted value name has, without mentioning it.
    fn value_at(&self, path: &str) -> Option<Ty> {
        let mut parts = path.split('.');
        let mut t = self.lookup(parts.next()?)?.ty.clone();
        for part in parts {
            let Type::Module(m) = &*t else { return None };
            t = m.values.iter().find(|(n, _)| **n == *part)?.1.clone();
        }
        Some(self.resolve(&t))
    }

    fn service_at(&mut self, path: &str, at: Span) -> Option<Rc<ServiceType>> {
        match self.value_at(path).as_deref() {
            Some(Type::Service(s)) => Some(s.clone()),
            Some(_) => {
                self.error(at, format!("{path} is not a service"));
                None
            }
            None => {
                self.error_try(at, format!("unknown service '{path}'"), format!("service {path} {{ ... }}"));
                None
            }
        }
    }

    /// The services a written `needs` lists.
    pub(crate) fn needs_list(&mut self, list: &[(String, Pos)]) -> Vec<Name> {
        let mut out: Vec<Name> = Vec::new();
        for (name, pos) in list {
            if let Some(s) = self.service_at(name, span_of(pos.line, pos.col, name)) {
                out.push(s.name.clone());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    pub(crate) fn service_def(&mut self, def: &ServiceDef, pos: Pos) {
        let mut ops: Vec<(Name, Ty)> = Vec::new();
        for sig in &def.ops {
            if ops.iter().any(|(n, _)| **n == *sig.name) {
                self.error(sig.pos, format!("{} declares '{}' twice", def.name, sig.name));
            }
            if sig.needs.is_some() {
                self.error_try(
                    sig.pos,
                    format!("an operation says what it gives, and '{}' cannot say what it needs", sig.name),
                    "put needs on the layer's fn",
                );
            }
            self.route(sig);
            let ty = self.signature(sig, "parameter");
            ops.push((sig.name.as_str().into(), ty));
        }
        // The host's names are bare, and so are a program's. Its own Model has
        // to stay apart from the host's.
        let mut id = self.identity(&def.name);
        if self.is_host(&id) {
            id = format!("main::{id}").into();
        }
        let ty = Rc::new(Type::Service(Rc::new(ServiceType { name: id.clone(), ops })));
        self.bind(&def.name, &ty, pos.line, pos.col);
        let Some(layer) = &def.default else { return };
        let mut needs = Vec::new();
        match self.value_at(layer).as_deref() {
            Some(Type::Layer(s)) if s.name == id => {
                if let Some(b) = self.lookup(layer) {
                    needs = b.needs.clone();
                    self.w.default_defs.extend(b.def.map(|d| (id.clone(), d)));
                }
            }
            Some(Type::Fn(f)) if matches!(&*f.ret, Type::Layer(s) if s.name == id) => {
                self.error_try(
                    pos,
                    format!("the default for {} takes arguments, and nothing would give them", def.name),
                    format!("layer Live: {} {{ ... }}", def.name),
                );
            }
            Some(_) => {
                self.error(pos, format!("the default for {} is not a layer of it", def.name));
            }
            None => {
                self.error(pos, format!("unknown layer '{layer}'"));
            }
        }
        self.defaults.retain(|(n, _)| *n != id);
        self.defaults.push((id, needs));
    }

    /// Declares a layer and gives back its service and its parameters' types.
    pub(crate) fn layer_type(&mut self, def: &LayerDef, pos: Pos) -> Option<(Rc<ServiceType>, Vec<Ty>)> {
        let service = self.service_at(&def.service, pos.into())?;
        let mut params = Vec::new();
        for p in &def.params {
            params.push(match &p.ty {
                Some(t) => self.annotation(t, pos.into()),
                None => self.error_try(
                    p.pos,
                    format!("parameter '{}' of '{}' needs a type annotation", p.name, def.name),
                    format!("layer {}({}: num): {} {{ ... }}", def.name, p.name, def.service),
                ),
            });
        }
        let layer = Rc::new(Type::Layer(service.clone()));
        let ty = if def.params.is_empty() {
            layer
        } else {
            let meta = self.param_meta(&def.params, &params);
            Rc::new(Type::Fn(FnType {
                params: params.clone(),
                ret: layer,
                tyvars: vec![],
                ordered: vec![],
                written: vec![],
                meta,
                needs: vec![],
            }))
        };
        let id = self.w.effects.enter(&def.name, pos.line, pos.col);
        self.bind(&def.name, &ty, pos.line, pos.col);
        let scope = self.scopes.last_mut().expect("the top level never closes");
        scope.get_mut(def.name.as_str()).into_iter().for_each(|b| b.def = Some(id));
        Some((service, params))
    }

    pub(crate) fn layer_def(&mut self, def: &LayerDef, pos: Pos) {
        let Some((service, params)) = self.layer_type(def, pos) else { return };
        let own = self.w.effects.def_at(pos.line, pos.col);
        let frame = crate::checker::Frame { ret: None, yields: None, def: own, provided: vec![], blocked: vec![] };
        self.w.frames.push(frame);
        self.in_scope(Scope::default(), |c| {
            c.bind_params(&def.params, &params);
            c.stmts(&def.state);
            for op in &def.ops {
                c.layer_op(def, &service, op, own);
            }
        });
        self.w.frames.pop();
        let missing: Vec<_> =
            service.ops.iter().map(|(n, _)| n).filter(|n| !def.ops.iter().any(|o| *o.sig.name == ***n)).collect();
        if missing.is_empty() {
            return;
        }
        if self.is_host(&service.name) {
            // A test rarely answers all of `Fs`. What it leaves out goes to the
            // provider outside, and that is something the layer reaches.
            self.w.effects.reach_service(own, service.name.clone(), None, &[], pos.into());
            return;
        }
        let names: Vec<_> = missing.iter().map(|n| format!("'{n}'")).collect();
        let message = format!("layer {} does not answer {} of {}", def.name, names.join(", "), def.service);
        let first = missing[0];
        let want = service.ops.iter().find(|(n, _)| n == first).map(|(_, t)| self.pretty(t)).unwrap_or_default();
        self.error_try(pos, message, want.replacen("fn", &format!("fn {first}"), 1));
    }

    fn layer_op(&mut self, def: &LayerDef, service: &ServiceType, op: &FnDef, own: usize) {
        let sig = &op.sig;
        let wanted = service.ops.iter().find(|(n, _)| **n == *sig.name).map(|(_, t)| t.clone());
        if wanted.is_none() {
            let have: Vec<_> = service.ops.iter().map(|(n, _)| n.to_string()).collect();
            let message = format!("{} has no operation '{}'", def.service, sig.name);
            self.error_try(sig.pos, message, format!("it has {}", have.join(", ")));
        }
        let id = self.w.effects.enter(&format!("{}.{}", def.name, sig.name), sig.pos.line, sig.pos.col);
        if let Some(list) = &sig.needs {
            let needs = self.needs_list(list);
            self.w.effects.declare(id, needs, span_of(sig.pos.line, sig.pos.col, &sig.name));
        }
        self.w.effects.reach_def(own, id, &[], sig.pos.into());
        let expected = wanted.as_ref().and_then(|t| if let Type::Fn(f) = &**t { Some(f.clone()) } else { None });
        let head = Head {
            at: sig.pos.into(),
            name: Some(&sig.name),
            what: format!("'{}'", sig.name),
            tyvars: Some(&sig.tyvars),
            params: &sig.params,
            ret: sig.ret.as_ref(),
            expected,
            def: id,
        };
        // An operation is no name of its own inside the layer, so it does not
        // hide a function the layer calls.
        let have = self.in_scope(Scope::default(), |c| c.fn_body(head, &op.body, true));
        let Some(want) = wanted else { return };
        let mark = self.w.subst.mark();
        if !self.w.subst.assignable(&have, &want) {
            self.w.subst.rollback(mark);
            let (want, have) = (self.pretty(&want), self.pretty(&have));
            self.error(sig.pos, format!("{}'s {} wants {want}, got {have}", def.name, sig.name));
        }
    }

    pub(crate) fn provide(&mut self, layers: &[Expr], body: &[Stmt], expected: Option<&Ty>) -> Ty {
        let before = self.frame().provided.len();
        for layer in layers {
            let t = self.expr(layer);
            let t = self.resolve(&t);
            let shown = self.pretty(&t);
            match &*t {
                // From here on, the later layers included, this one answers.
                Type::Layer(s) => self.frame().provided.push(s.name.clone()),
                Type::Var(_) => {}
                Type::Fn(f) if matches!(*f.ret, Type::Layer(_)) => {
                    self.error(layer, format!("provide wants a layer, and this one still wants its arguments, {shown}"));
                }
                Type::Service(s) => {
                    let name = short(&s.name);
                    self.error_try(
                        layer,
                        format!("{name} is a service, and provide wants a layer that answers it"),
                        format!("layer Fixed: {name} {{ ... }}"),
                    );
                }
                _ => {
                    self.error(layer, format!("provide wants a layer, got {shown}"));
                }
            }
        }
        self.frame().blocked.push("a provide block");
        let t = self.in_scope(Scope::default(), |c| c.block_value(body, expected));
        self.frame().blocked.pop();
        self.frame().provided.truncate(before);
        self.resolve(&t)
    }

    /// Reports every service nothing answers, and every `needs` that says too
    /// little.
    pub(crate) fn report_effects(&mut self) {
        for (span, message, hint) in self.w.effects.undeclared() {
            self.error_try(span, message, hint);
        }
        // A default layer can need a service of its own.
        for (service, def) in std::mem::take(&mut self.w.default_defs) {
            let needs = self.w.effects.needs(def);
            self.defaults.iter_mut().filter(|(n, _)| *n == service).for_each(|d| d.1 = needs.clone());
        }
        for unmet in self.w.effects.unmet() {
            // A default layer runs where its service was called, so it finds
            // whatever is provided there.
            let answer = self.unanswered(&unmet.service, &mut unmet.provided.clone());
            let Some(beyond) = answer else { continue };
            let mut path = unmet.path;
            let service = beyond.last().map_or_else(|| short(&unmet.service).to_string(), |s| s.clone());
            if let Some((_, through)) = beyond.split_last() {
                path.push(format!("the default for {}", short(&unmet.service)));
                path.extend(through.iter().map(|s| format!("the default for {s}")));
            }
            let reached = if path.is_empty() { String::new() } else { format!(", reached through {}", path.join(" -> ")) };
            self.error_try(
                unmet.span,
                format!("nothing provides {service}{reached}"),
                format!("provide a layer around it, or declare service {service} default SomeLayer"),
            );
        }
    }

    /// None when a service has an answer among `seen`, from the host or by
    /// default. Otherwise the services between it and the one that has none,
    /// that one last.
    fn unanswered(&self, service: &Name, seen: &mut Vec<Name>) -> Option<Vec<String>> {
        if self.is_host(service) || seen.contains(service) {
            return None;
        }
        seen.push(service.clone());
        let Some((_, needs)) = self.defaults.iter().find(|(n, _)| n == service) else { return Some(vec![]) };
        needs.iter().filter(|n| *n != service).find_map(|n| {
            let beyond = self.unanswered(n, seen)?;
            Some(if beyond.is_empty() {
                vec![short(n).to_string()]
            } else {
                std::iter::once(short(n).to_string()).chain(beyond).collect()
            })
        })
    }

    // ── attributes ─────────────────────────────────────────────────────

    pub(crate) fn unknown_attrs(&mut self, attrs: &[Attribute], on: &str) {
        for a in attrs {
            self.error(a.pos, format!("@{} means nothing above {on}", a.name));
        }
    }

    pub(crate) fn derives(&mut self, attrs: &[Attribute], on: &str, known: &[&str]) {
        for a in attrs {
            if a.name != "derive" {
                self.unknown_attrs(std::slice::from_ref(a), on);
                continue;
            }
            if a.args.is_empty() || !a.named.is_empty() {
                self.error_try(a.pos, "derive wants the names of what to derive", format!("@derive({})", known[0]));
            }
            for arg in &a.args {
                // `Row(table: "orders")` gives a derive its options, which are
                // judged by whatever writes the source.
                let name = match &arg.kind {
                    ExprKind::Call(f, options) if options.positional.is_empty() => &f.kind,
                    other => other,
                };
                match name {
                    ExprKind::Name(n) if known.contains(&n.as_str()) => {}
                    ExprKind::Name(n) => {
                        let hint = format!("{on} derives {}", known.join(", "));
                        self.error_try(arg, format!("cannot derive {n} for {on}"), hint);
                    }
                    _ => {
                        self.error(arg, "derive wants names");
                    }
                }
            }
        }
    }

    /// Checks `@get("/users/{id}")` above an operation. Every name in the path
    /// has to be a parameter, or nothing would receive it.
    fn route(&mut self, sig: &Signature) {
        for a in &sig.attrs {
            if !matches!(a.name.as_str(), "get" | "post" | "put" | "delete") {
                self.unknown_attrs(std::slice::from_ref(a), "an operation");
                continue;
            }
            let path = match a.args.as_slice() {
                [Expr { kind: ExprKind::Str(p), .. }] if p.starts_with('/') && a.named.is_empty() => p,
                _ => {
                    let hint = format!("@{}(\"/users/{{id}}\")", a.name);
                    self.error_try(a.pos, format!("@{} wants one path that starts with /", a.name), hint);
                    continue;
                }
            };
            for piece in path.split('{').skip(1) {
                let name = piece.split('}').next().unwrap_or(piece);
                if !sig.params.iter().any(|p| p.name == name) {
                    self.error(a.pos, format!("{} has no parameter '{name}' for the path to fill", sig.name));
                }
            }
        }
    }

    // ── C ──────────────────────────────────────────────────────────────

    pub(crate) fn foreign(&mut self, decl: &ForeignDecl) {
        match decl {
            ForeignDecl::Struct { pos, name, fields } => {
                let t = self.c_param(name, &CType::Struct(name.clone(), fields.clone()), *pos);
                self.bind_type(name, vec![], t, *pos);
            }
            ForeignDecl::Fn { pos, name, params, ret } => {
                let before = self.w.out.diags.len();
                let types: Vec<Ty> = params.iter().map(|(_, t)| self.c_param(name, t, *pos)).collect();
                let ret = self.c_return(name, ret, *pos);
                if self.w.out.diags.len() > before {
                    return;
                }
                let mut ty = function(types, ret);
                if let (Some(Type::Fn(f)), true) = (Rc::get_mut(&mut ty), params.iter().any(|(n, _)| !n.is_empty())) {
                    f.meta.names = params.iter().map(|(n, _)| n.as_str().into()).collect();
                }
                self.bind(name, &ty, pos.line, pos.col);
            }
        }
    }

    fn c_param(&mut self, whose: &str, t: &CType, pos: Pos) -> Ty {
        match t {
            CType::Scalar(s) => match s.as_str() {
                "i32" | "i64" | "f64" => num(),
                "cstr" => text(),
                "ptr" => opaque("ptr"),
                // C writes through it, so it is a result and not a pointer.
                "out" => opaque("cell"),
                _ => {
                    let hint = "one of cstr, f64, i32, i64, out, ptr";
                    self.error_try(pos, format!("{whose}: '{s}' is not a C type"), hint)
                }
            },
            CType::Struct(_, fields) => {
                record(fields.iter().map(|(n, t)| (n.as_str().into(), self.c_param(whose, t, pos))).collect())
            }
            CType::Callback(params, ret) => {
                let plain = |t: &CType| matches!(t, CType::Scalar(s) if s != "out");
                if !params.iter().all(plain) {
                    return self.error_try(
                        pos,
                        format!("{whose}: a callback takes plain C values"),
                        "pass a pointer and unpack it on the other side",
                    );
                }
                let params = params.iter().map(|p| self.c_param(whose, p, pos)).collect();
                match &**ret {
                    CType::Scalar(s) if matches!(s.as_str(), "i32" | "i64" | "f64" | "ptr" | "nil") => {
                        let ret = self.c_return(whose, ret, pos);
                        function(params, ret)
                    }
                    other => {
                        let shown = if let CType::Scalar(s) = other { s.as_str() } else { "a struct" };
                        self.error_try(
                            pos,
                            format!("{whose}: a callback cannot return '{shown}'"),
                            "one of i32, i64, f64, ptr, nil; a returned string has no owner",
                        )
                    }
                }
            }
        }
    }

    fn c_return(&mut self, whose: &str, t: &CType, pos: Pos) -> Ty {
        match t {
            CType::Scalar(s) => match s.as_str() {
                "i32" | "i64" | "f64" => num(),
                // A C string may be null.
                "cstr" => opt(text()),
                "ptr" => opaque("ptr"),
                "nil" => nil(),
                _ => {
                    let hint = "one of cstr, f64, i32, i64, nil, ptr";
                    self.error_try(pos, format!("{whose}: '{s}' is not a C return type"), hint)
                }
            },
            CType::Struct(..) => self.c_param(whose, t, pos),
            CType::Callback(..) => self.error(pos, format!("{whose}: a C function cannot return a callback")),
        }
    }

    /// A copy of a function's type with its parameters open, as every mention
    /// of a generic gets.
    pub(crate) fn instantiate(&mut self, t: &Ty) -> Ty {
        let Type::Fn(f) = &**t else { return t.clone() };
        if f.tyvars.is_empty() {
            return t.clone();
        }
        let mut mapping = FxHashMap::default();
        for v in &f.tyvars {
            let id = fresh_id();
            if f.ordered.contains(v) {
                self.w.ordered.insert(id, v.clone());
            }
            if f.written.contains(v) {
                self.w.written.insert(id, v.clone());
            }
            mapping.insert(v.clone(), Rc::new(Type::Var(id)));
        }
        let open = Rc::new(Type::Fn(FnType { tyvars: vec![], ordered: vec![], written: vec![], ..f.clone() }));
        crate::algebra::substitute(&open, &mapping)
    }
}

/// The host service behind a builtin that touches the outside.
pub(crate) fn builtin_need(name: &str) -> Option<&'static str> {
    match name {
        "read" | "json" | "files" | "tail" | "watch" | "image" | "audio" | "video" => Some("Fs"),
        "connect" | "serve" => Some("Net"),
        "stdin" => Some("Proc"),
        "sample" | "seed" => Some("Random"),
        _ => None,
    }
}
