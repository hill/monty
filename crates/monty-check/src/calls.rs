//! Calls: of functions, of the methods in the table, and of package functions
//! written as methods.

use crate::algebra::{boolean, function, groupable, instance, list, num, numeric, opaque, open, opt, orderable, record, sortable, supertype, text, var, widen};
use crate::checker::{Checker, JSON_HINT};
use crate::expr::is_handle;
use crate::signatures::{by_name, reaches, table, Shape, Sig};
use crate::spelling;
use crate::types::*;
use crate::Callee;
use monty_syntax::ast::*;
use std::rc::Rc;

/// The methods that change their receiver in place.
pub(crate) const CHANGES: [(&str, &str); 5] =
    [("T[]", "push"), ("Map[K, V]", "remove"), ("Set[T]", "add"), ("Set[T]", "remove"), ("Table[T]", "push")];

/// Whether a method changes the contents of what it is called on.
pub fn changes(receiver: &Ty, method: &str) -> bool {
    receiver_key(&widen(receiver)).is_some_and(|key| CHANGES.contains(&(key, method)))
}

/// What a type variable of the table stands for in one call.
type Bound = Vec<(&'static str, Ty)>;

fn bound(binding: &mut Bound, name: &'static str) -> Ty {
    if let Some((_, t)) = binding.iter().find(|(n, _)| *n == name) {
        return t.clone();
    }
    let t = var();
    binding.push((name, t.clone()));
    t
}

/// The table's name for what a value is.
fn receiver_key(t: &Ty) -> Option<&str> {
    Some(match &**t {
        Type::List(_) => "T[]",
        Type::Str => "str",
        Type::Stream(_) => "Stream[T]",
        Type::Map(..) => "Map[K, V]",
        Type::Set(_) => "Set[T]",
        Type::Table(_) => "Table[T]",
        Type::Col(_) => "Column[T]",
        Type::Dist(_) => "Dist[T]",
        Type::Json => "Json",
        Type::Opaque(name) => name,
        _ => return None,
    })
}

fn named(name: &str) -> Ty {
    crate::annotate::builtin_type(name).unwrap_or_else(|| opaque(name))
}

/// A declared type as a real one. A variable the receiver did not bind is
/// fresh, and the same one wherever it recurs, which is how `map`'s U reaches
/// its return from its function.
fn to_type(shape: &Shape, b: &mut Bound) -> Ty {
    match shape {
        Shape::Var(n) => bound(b, n),
        Shape::Name(n) => named(n),
        Shape::List(x) => list(to_type(x, b)),
        Shape::Opt(x) => opt(to_type(x, b)),
        Shape::Fn(ps, r) => {
            let params = ps.iter().map(|p| to_type(p, b)).collect();
            function(params, to_type(r, b))
        }
        Shape::Tuple(ts) => Rc::new(Type::Tuple(ts.iter().map(|t| to_type(t, b)).collect())),
        Shape::Record(fields) => record(fields.iter().map(|(n, t)| ((*n).into(), to_type(t, b))).collect()),
        Shape::App(name, args) => {
            let first = to_type(&args[0], b);
            Rc::new(match *name {
                "Map" => Type::Map(first, to_type(&args[1], b)),
                "Set" => Type::Set(first),
                "Stream" => Type::Stream(first),
                "Dist" => Type::Dist(first),
                "Table" => Type::Table(first),
                _ => Type::Col(first),
            })
        }
    }
}

/// Matches the receiver a line declares against the real one. A part of it
/// nothing has pinned down matches anything, so `[].compact()` still types.
fn bind_receiver(shape: &Shape, t: &Ty, b: &mut Bound) -> bool {
    match (shape, &*open(t)) {
        (Shape::Var(n), _) => {
            b.push((n, t.clone()));
            true
        }
        (_, Type::Var(_)) => true,
        (Shape::List(s), Type::List(x)) | (Shape::Opt(s), Type::Opt(x)) => bind_receiver(s, x, b),
        (Shape::App(name, args), _) => match (*name, &**t) {
            ("Map", Type::Map(k, v)) => bind_receiver(&args[0], k, b) && bind_receiver(&args[1], v, b),
            ("Set", Type::Set(x)) | ("Stream", Type::Stream(x)) | ("Dist", Type::Dist(x)) | ("Table", Type::Table(x))
            | ("Column", Type::Col(x)) => bind_receiver(&args[0], x, b),
            _ => false,
        },
        (Shape::Name(n), Type::Opaque(o)) => **o == **n || supertype(o) == Some(n),
        (Shape::Name("num"), _) => numeric(t),
        (Shape::Name(n), _) => *t == named(n),
        _ => false,
    }
}

/// What to write for a part of a value that may not be there.
pub(crate) fn absent(of: &str, name: &str, call: &str) -> String {
    format!("{of}?.{name}{call}, or test {of} != missing first")
}

/// A worked call, for the methods whose shape a signature alone does not make
/// obvious.
fn worked(key: &str, name: &str) -> Option<&'static str> {
    Some(match (key, name) {
        ("T[]", "sort") => "xs.sort(by: fn(o) => o.total, desc: true)",
        ("Table[T]", "sort") => "t.sort(by: fn(r) => r.x, desc: true)",
        ("T[]", "reduce") => "xs.reduce(fn(total, x) => total + x, 0)",
        ("T[]", "unique") => "xs.unique(by: fn(o) => o.id)",
        ("T[]", "sum_by") => "xs.sum_by(fn(o) => o.total)",
        ("T[]", "min_by") => "xs.min_by(fn(o) => o.total)",
        ("T[]", "max_by") => "xs.max_by(fn(o) => o.total)",
        ("T[]", "chunk") => "xs.chunk(3) or xs.chunk(by: fn(o) => o.grade)",
        ("Socket", "lines") => "lines(idle: 5s)",
        _ => return None,
    })
}

/// A type parameter with no bound is one word away from working, so point at
/// the word before the escape hatch.
fn order_hint(t: &Ty, fallback: String) -> String {
    if let Type::Param(name, _) = &**t { format!("declare it [{name}: ord]") } else { fallback }
}

fn bare_lambda(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Fn(f) if f.params.iter().any(|p| p.ty.is_none()))
}

impl Checker {
    pub(crate) fn call(&mut self, node: &Expr, f: &Expr, args: &Args) -> Ty {
        let name = if let ExprKind::Name(n) = &f.kind { Some(n.as_str()) } else { None };
        let builtin = name.and_then(|n| crate::builtins::NAMES.iter().copied().find(|b| *b == n));
        if let Some(name) = name.filter(|n| self.lookup(n).is_none()) {
            if let Some(builtin) = builtin {
                self.reach_builtin(node, builtin);
                self.callee(node, Callee::Builtin(builtin));
                return self.builtin(node, builtin, args);
            }
            if args.piped != Pipe::None && by_name(name).next().is_some() {
                let subject = match args.positional.first().map(|a| &a.kind) {
                    Some(ExprKind::Name(n)) => n.as_str(),
                    _ => "x",
                };
                let hint = format!("{name} is a method, so write {subject}.{name}(...)");
                return self.error_try(node, format!("unknown name '{name}'"), hint);
            }
        }
        let ft = self.expr(f);
        let ft = self.resolve(&ft);
        if let (Some(b), false) = (builtin, matches!(*ft, Type::Fn(_) | Type::Var(_))) {
            if let Type::Module(m) = &*ft {
                let own = m.values.iter().any(|(n, _)| **n == *b);
                let hint = if own { format!("{b}.{b}(...)") } else { "use \"...\" as another name".to_string() };
                return self.error_try(node, format!("'{b}' is a module here, and hides the builtin '{b}'"), hint);
            }
            let message = format!("'{b}' is a {} here, shadowing the builtin '{b}'", self.pretty(&ft));
            return self.error_try(node, message, "rename the binding");
        }
        if let (Some("MemFs"), Type::Fn(want)) = (name, &*ft) {
            if self.memory_files(node, want, args) {
                return want.ret.clone();
            }
        }
        self.value_call(node, &ft, args)
    }

    /// Files in memory may be written as a record, whose keys are the paths.
    fn memory_files(&mut self, node: &Expr, want: &FnType, args: &Args) -> bool {
        let ([Expr { kind: ExprKind::Record(items), .. }], []) = (&args.positional[..], &args.named[..]) else {
            return false;
        };
        if !matches!(&*want.ret, Type::Layer(s) if self.is_host(&s.name)) {
            return false;
        }
        self.callee(node, Callee::Value);
        let files = self.expr(&args.positional[0]);
        if let Type::Record(r) = &*files {
            for f in &r.fields {
                if *widen(&f.ty) != Type::Str {
                    let at = items.iter().find_map(|i| match i {
                        RecordItem::Field(n, v) if **n == *f.name => Some(v),
                        _ => None,
                    });
                    let shown = self.pretty(&f.ty);
                    self.error(at.unwrap_or(node), format!("the file '{}' wants its text, got {shown}", f.name));
                }
            }
        }
        true
    }

    /// Checks a call against a type already known. `receiver` is the first
    /// argument of a package function called as a method.
    pub(crate) fn apply(&mut self, node: &Expr, ft: &Ty, args: &Args, receiver: Option<(&Expr, &Ty)>) -> Ty {
        let f = match &**ft {
            Type::Fn(f) => f,
            Type::Var(_) => {
                self.drop_args(args);
                return var();
            }
            _ => {
                let shown = self.pretty(ft);
                self.drop_args(args);
                return self.error(node, format!("{shown} is not callable"));
            }
        };
        self.w.applied.insert(node.id, ft.clone());
        if !args.named.is_empty() && f.meta.names.is_empty() {
            self.error(node, "this function's parameters have no names here");
        }
        let skip = usize::from(receiver.is_some());
        let total = f.params.len();
        if args.positional.len() + skip > total {
            self.drop_args(args);
            // A pipe puts one argument there that the author did not write.
            let counting = if args.piped == Pipe::None { "" } else { ", counting the piped value" };
            let (most, got) = (total - skip, args.positional.len());
            return self.error(node, format!("this function wants at most {most} arguments, got {got}{counting}"));
        }
        let mut given: Vec<Option<&Expr>> = vec![None; total];
        for (i, a) in args.positional.iter().enumerate() {
            given[i + skip] = Some(a);
        }
        for (name, value) in &args.named {
            let Some(i) = f.meta.names.iter().position(|n| **n == **name) else {
                self.error(node, format!("this function has no parameter '{name}'"));
                self.expr(value);
                continue;
            };
            if given[i].is_some() || i < skip {
                self.error(node, format!("parameter '{name}' is given twice"));
                self.expr(value);
                continue;
            }
            given[i] = Some(value);
        }
        for (i, g) in given.iter().enumerate().take(f.required()).skip(skip) {
            if g.is_none() {
                let name = f.meta.names.get(i).filter(|n| !n.is_empty());
                let name = name.map_or_else(|| (i + 1).to_string(), |n| n.to_string());
                self.error(node, format!("missing argument '{name}'"));
            }
        }
        if let Some((obj, t)) = receiver {
            self.expect_lent(obj, t, &f.params[0], "argument");
        }
        // A function that leaves its parameters open learns them from the
        // other arguments, so it goes last.
        let numeric = self.numeric_args(f, &mut given);
        for last in [false, true] {
            for (i, a) in given.iter().enumerate() {
                if let Some(a) = a.filter(|a| bare_lambda(a) == last) {
                    // A parameter bounded by lit takes the string as written,
                    // where any other would widen it to str.
                    let slot = self.resolve(&f.params[i]);
                    if let (Type::Var(id), ExprKind::Str(s)) = (&*slot, &a.kind) {
                        if self.w.written.contains_key(id) {
                            let t = Rc::new(Type::Lit(Lit::Str(s.clone())));
                            self.w.subst.bind(*id, t);
                            self.expr(a);
                            continue;
                        }
                    }
                    let have = self.expect_type(a, Some(&slot));
                    self.expect_lent(a, &have, &slot, "argument");
                }
            }
        }
        self.check_bounds(node, f);
        if numeric { self.resolve(&f.ret) } else { f.ret.clone() }
    }

    /// Settles the parameters bounded `numeric`, and takes their arguments off
    /// the list. A lone number pairs with a distribution or a column, as it
    /// does beside an operator, so they are judged together.
    fn numeric_args(&mut self, f: &FnType, given: &mut [Option<&Expr>]) -> bool {
        let mut met: Vec<(u32, Ty)> = vec![];
        for (slot, arg) in f.params.iter().zip(given) {
            let Type::Var(id) = **slot else { continue };
            if !self.w.numeric.contains(&id) {
                continue;
            }
            let Some(a) = arg.take() else { continue };
            let have = self.plain(a);
            let is_param = matches!(&*have, Type::Param(p, _) if self.w.tyvars.iter().any(|s| s.numeric.contains(p)));
            let plain = match &*have {
                Type::Dist(x) | Type::Col(x) => matches!(*widen(&self.resolve(x)), Type::Num | Type::Var(_)),
                Type::Num => true,
                _ => is_param,
            };
            let have = if plain {
                match &*have {
                    Type::Dist(_) => crate::algebra::dist(num()),
                    Type::Col(_) => Rc::new(Type::Col(num())),
                    _ => have,
                }
            } else {
                self.expect(a, &have, &num(), "argument");
                num()
            };
            match met.iter_mut().find(|(v, _)| *v == id) {
                None => met.push((id, have)),
                Some((_, so_far)) if **so_far == Type::Num => *so_far = have,
                Some((_, so_far)) if *have != Type::Num && have != *so_far => {
                    let want = so_far.clone();
                    self.expect(a, &have, &want, "argument");
                }
                _ => {}
            }
        }
        for (id, t) in &met {
            self.w.subst.bind(*id, t.clone());
        }
        !met.is_empty()
    }

    /// The table's line for a method of a core type.
    pub(crate) fn core_method(&self, t: &Ty, name: &str) -> Option<&'static Sig> {
        let key = receiver_key(t)?;
        table().get(key, name).or_else(|| table().get(supertype(key)?, name))
    }

    pub(crate) fn method(&mut self, node: &Expr, obj: &Expr, name: &str, args: &Args) -> Ty {
        // The type as it stands is what a parameter is judged against, since
        // widening a literal would refuse a call that a literal union accepts.
        let raw = self.expr(obj);
        let raw = self.resolve(&raw);
        let ot = widen(&raw);
        match &*ot {
            Type::Var(_) => {
                self.callee(node, Callee::Value);
                self.drop_args(args);
                return var();
            }
            Type::Record(r) => {
                if let Some(f) = r.get(name) {
                    self.field_occurs(node, name, &f.ty);
                    let t = self.resolve(&f.ty);
                    let t = self.instantiate(&t);
                    return self.value_call(node, &t, args);
                }
            }
            Type::Module(m) => {
                if let Some(t) = self.module_value(node, m, name) {
                    let t = self.instantiate(&t);
                    return self.value_call(node, &t, args);
                }
            }
            Type::Service(s) => {
                let Some((op, t)) = s.ops.iter().find(|(n, _)| **n == *name) else {
                    if let Some(Type::Module(m)) = self.derived_from(obj, s, name).as_deref() {
                        let t = self.module_value(node, m, name).unwrap_or_else(var);
                        let t = self.instantiate(&t);
                        return self.value_call(node, &t, args);
                    }
                    self.drop_args(args);
                    return self.no_op(node, s, name);
                };
                self.reach(&s.name, node.into());
                self.field_occurs(node, name, t);
                self.callee(node, Callee::Op { service: s.name.clone(), op: op.clone() });
                let t = self.instantiate(t);
                return self.apply(node, &t, args, None);
            }
            _ => {}
        }
        if let Some(sig) = self.core_method(&ot, name) {
            self.callee(node, Callee::Method(sig.name));
            for service in reaches(sig.key, sig.name) {
                self.reach(service, node.into());
            }
            if CHANGES.contains(&(sig.key, sig.name)) {
                let _ = self.unchanged(node.into(), name, obj, true) && self.apart_from(node.into(), obj, None);
            }
            let t = self.table_method(node, &ot, sig, args);
            let t = self.resolve(&t);
            return if name == "filter" { self.sifted(node, &t, args) } else { t };
        }
        // A test on a field narrows the record, which is still what it was
        // declared to be.
        let found = self.package_method(node, &raw, name).or_else(|| {
            let declared = self.declared(obj)?;
            self.package_method(node, &self.resolve(&declared), name)
        });
        if let Some((callee, t)) = found {
            self.callee(node, callee);
            return self.apply(node, &t, args, Some((obj, &raw)));
        }
        self.drop_args(args);
        if let Type::Module(_) = &*ot {
            let message = format!("{} has no '{name}'", self.pretty(&ot));
            let hint = match name {
                "min" | "max" => format!("{name}(a, b)"),
                "abs" | "floor" | "round" => format!("{name}(x)"),
                _ => match self.meant(&ot, name) {
                    Some(close) => close,
                    None => return self.error(node, message),
                },
            };
            return self.error_try(node, message, hint);
        }
        let message = format!("{} has no method '{name}'", self.pretty(&ot));
        let sized = matches!(
            &*ot,
            Type::List(_) | Type::Str | Type::Map(..) | Type::Set(_) | Type::Table(_) | Type::Col(_)
        );
        if sized && matches!(name, "len" | "length" | "size" | "count") {
            let of = if let ExprKind::Name(n) = &obj.kind { n } else { "xs" };
            return self.error_try(node, message, format!("len({of})"));
        }
        if *ot == Type::Json {
            return self.error_try(node, message, JSON_HINT);
        }
        if let Type::Col(x) = &*ot {
            let of = if let ExprKind::Name(n) = &obj.kind { n } else { "t.x" };
            if matches!(name, "median" | "quantile" | "variance") {
                return self.error_try(node, message, format!("use \"stats\", then stats.{name}({of})"));
            }
            if self.core_method(&list(x.clone()), name).is_some() {
                return self.error_try(node, message, format!("{of}.list().{name}(...)"));
            }
        }
        let of = if let ExprKind::Name(n) = &obj.kind { n } else { "x" };
        if let Type::Opt(inner) = &*ot {
            if self.core_method(&self.resolve(inner), name).is_some() {
                return self.error_try(node, message, absent(of, name, "(...)"));
            }
        }
        let key = if *ot == Type::Num { Some("num") } else { receiver_key(&ot) };
        let hint = key.and_then(|key| {
            spelling::method(key, name, of).or_else(|| {
                let have = table().all().iter().filter(|s| s.key == key).map(|s| s.name);
                spelling::slip(name, have).map(|close| format!("{of}.{close}(...)"))
            })
        });
        match hint {
            Some(hint) => self.error_try(node, message, hint),
            None => self.error(node, message),
        }
    }

    // ── package functions as methods ───────────────────────────────────

    /// The function `x.name(...)` calls when a package, or this file, declares
    /// both the type of `x` and a function of that name taking one first. A
    /// module has one function of each name, so where another type has `text`
    /// a native type `Rna` has `rna_text`, and `x.text()` finds that.
    pub(crate) fn package_method(&mut self, node: &Expr, raw: &Ty, name: &str) -> Option<(Callee, Ty)> {
        if name.starts_with('_') || !declarable(raw) {
            return None;
        }
        let mut modules: Vec<_> = self.modules.iter().map(|(_, m)| m.clone()).collect();
        // A value can come from a package the file never names.
        if let Type::Opaque(id) = &**raw {
            modules.extend(id.rsplit_once("::").and_then(|(key, _)| self.loader.module(key)));
        }
        let own = own_name(raw, name);
        for (m, name) in modules.iter().flat_map(|m| [Some(name), own.as_deref()].into_iter().flatten().map(move |n| (m, n))) {
            let Some((_, b)) = m.values.iter().find(|(n, _)| **n == *name) else { continue };
            let types: Vec<(&[Name], &Ty)> = m.types.iter().map(|(_, vars, t)| (&vars[..], t)).collect();
            let Some(t) = self.takes(&b.ty, raw, &types) else { continue };
            let shown = format!("{}.{name}", m.key.rsplit([':', '/']).next().unwrap_or(&m.key).trim_end_matches(".mt"));
            self.mention(&shown, &b.needs, None, node.into());
            self.may_run(b);
            return Some((Callee::Function { module: m.key.clone(), name: name.into() }, t));
        }
        let own_types = self.types.defs.iter().filter(|d| !d.name.contains('.'));
        let types: Vec<(Vec<Name>, Ty)> = own_types.map(|d| (d.tyvars.clone(), d.ty.clone())).collect();
        let types: Vec<(&[Name], &Ty)> = types.iter().map(|(vars, t)| (&vars[..], t)).collect();
        for name in [Some(name), own.as_deref()].into_iter().flatten() {
            let Some(b) = self.scopes[0].get(name).cloned() else { continue };
            let Some(t) = self.takes(&b.ty, raw, &types) else { continue };
            self.mention(name, &b.needs, b.def, node.into());
            self.may_run(&b);
            return Some((Callee::Function { module: "".into(), name: name.into() }, t));
        }
        None
    }

    /// The function's type for this call, when its first parameter is one of
    /// `types` and accepts the receiver.
    fn takes(&mut self, f: &Ty, raw: &Ty, types: &[(&[Name], &Ty)]) -> Option<Ty> {
        let f = self.resolve(f);
        let Type::Fn(declared) = &*f else { return None };
        let first = declared.params.first()?;
        // A generic type's own parameters are named afresh by each function
        // that takes one, so its shape is all there is to go by.
        let made = |(vars, t): &(&[Name], &Ty)| *t == first || !vars.is_empty() && instance(t, vars, first).is_some();
        if !(types.iter().any(made) || declarable(&open(first)) && crate::algebra::contains_param(first)) {
            return None;
        }
        let open = self.instantiate(&f);
        let Type::Fn(o) = &*open else { return None };
        let mark = self.w.subst.mark();
        let fits = self.w.subst.lends(raw, &o.params[0]);
        self.w.subst.rollback(mark);
        fits.then(|| open.clone())
    }

    // ── the methods in the table ───────────────────────────────────────

    fn table_method(&mut self, node: &Expr, ot: &Ty, sig: &'static Sig, args: &Args) -> Ty {
        let name = sig.name;
        match (sig.key, name) {
            ("Image" | "Audio" | "Video", "ask") => return self.ask(node, ot, args),
            ("Table[T]", "with") => return self.with_columns(node, ot, args),
            ("Table[T]", "join" | "left_join") => return self.join(node, ot, name == "left_join", args),
            _ => {}
        }
        let mut binding = Bound::new();
        if !bind_receiver(&sig.shape, ot, &mut binding) {
            self.drop_args(args);
            let shown = self.pretty(ot);
            let message = format!("{name} wants {}, got {shown}", sig.recv);
            if matches!(&**ot, Type::Col(x) if matches!(*self.resolve(x), Type::Opt(_))) {
                return self.error_try(node, message, "xs[xs != missing], or t[t.x != missing] to keep rows whole");
            }
            if matches!(&**ot, Type::List(x) if matches!(*self.resolve(x), Type::Opt(_))) {
                return self.error_try(node, message, format!("xs.compact().{name}(), which leaves out what is missing"));
            }
            return self.error(node, message);
        }
        let hint = worked(sig.key, name);
        let positional: Vec<_> = sig.params.iter().filter(|p| !p.named_only).collect();
        let refuse = |c: &mut Self, message: String, hint: Option<String>| {
            c.drop_args(args);
            match hint {
                Some(h) => c.error_try(node, message, h),
                None => c.error(node, message),
            }
        };
        if matches!((sig.key, name), ("T[]" | "str", "count")) && args.positional.is_empty() && args.named.is_empty() {
            return refuse(self, sig.wants(), Some("len(xs)".into()));
        }
        if args.positional.len() > positional.len() {
            return refuse(self, sig.wants(), hint.map(String::from));
        }
        let mut given: Vec<(&'static str, &Expr)> = positional.iter().map(|p| p.name).zip(&args.positional).collect();
        for (label, value) in &args.named {
            let Some(p) = sig.params.iter().find(|p| p.name == label) else {
                let hint = hint.map_or_else(|| sig.wants(), String::from);
                return refuse(self, format!("{name} has no argument '{label}'"), Some(hint));
            };
            if given.iter().any(|(n, _)| n == label) {
                return refuse(self, format!("{name}'s {label} is given twice"), None);
            }
            given.push((p.name, value));
        }
        let find = |n: &str| given.iter().find(|(g, _)| *g == n).map(|(_, e)| *e);
        if sig.params.iter().any(|p| !p.optional && find(p.name).is_none()) {
            return refuse(self, sig.wants(), hint.map(String::from));
        }
        for last in [false, true] {
            for p in &sig.params {
                let Some(arg) = find(p.name).filter(|a| bare_lambda(a) == last) else { continue };
                let want = to_type(&p.ty, &mut binding);
                let only = positional.len() == 1 && p.name == positional[0].name;
                let what = if only { name.to_string() } else { format!("{name}'s {}", p.name) };
                let have = self.expect_type(arg, Some(&want));
                if (sig.key, name) == ("Table[T]", "filter") && matches!(*self.resolve(&have), Type::Col(_)) {
                    let message = "filter wants a function of one row, and this is a column";
                    return self.error_try(node, message, "t[t.x > 1] keeps the rows where a column says so");
                }
                // A function is handed the elements, and may only read them.
                if matches!(*want, Type::Fn(_)) {
                    self.expect_lent(arg, &have, &want, &what);
                } else {
                    self.expect(arg, &have, &want, &what);
                }
            }
        }
        if (sig.key, name) == ("Dist[T]", "map") {
            let made = bound(&mut binding, "U");
            if matches!(*self.resolve(&made), Type::Dist(_)) {
                let message = "map wants one value for each sample, and this function gives a distribution";
                return self.error_try(node, message, "d + gauss(0, 1) adds noise of its own to every sample");
            }
        }
        if let Some(refused) = self.side_condition(node, ot, sig, &mut binding, &|n| find(n).is_some()) {
            return refused;
        }
        // A total, an average and a spread are in the unit of the values.
        if let (Type::Col(x) | Type::List(x), "sum" | "mean" | "sd" | "median") = (&**ot, name) {
            return x.clone();
        }
        if name == "cumsum" {
            return ot.clone();
        }
        match (&**ot, name) {
            (Type::Dist(x), "quantile" | "median" | "mean" | "sd") => return x.clone(),
            (Type::Dist(x), "interval") => return record(vec![("low".into(), x.clone()), ("high".into(), x.clone())]),
            _ => {}
        }
        to_type(&sig.ret, &mut binding)
    }

    /// What the notation cannot say. Gives back the error when the call is
    /// refused.
    fn side_condition(
        &mut self,
        node: &Expr,
        ot: &Ty,
        sig: &Sig,
        binding: &mut Bound,
        given: &dyn Fn(&str) -> bool,
    ) -> Option<Ty> {
        let name = sig.name;
        let elem = match &**ot {
            Type::List(x) | Type::Col(x) | Type::Table(x) | Type::Set(x) | Type::Map(x, _) => self.resolve(x),
            _ => return None,
        };
        let keyed = match (sig.key, name) {
            ("T[]", "sort") if !given("by") => {
                if orderable(&elem) {
                    return None;
                }
                let (all, one) = (self.pretty(ot), self.pretty(&elem));
                let hint = order_hint(&elem, "xs.sort(by: fn(o) => o.total)".into());
                return Some(self.error_try(node, format!("cannot sort {all}, {one} has no order"), hint));
            }
            ("T[]" | "Table[T]", "sort") => "sort's by returns".to_string(),
            ("Table[T]" | "T[]", "group_by") => {
                let key = self.resolve(&bound(binding, "K"));
                if groupable(&key) {
                    return None;
                }
                "group_by's key returns".into()
            }
            ("T[]", "min_by" | "max_by") => format!("{name}'s key returns"),
            ("T[]" | "Column[T]", "min" | "max") => {
                if orderable(&elem) {
                    return None;
                }
                let message = format!("cannot take the {name} of {}", self.pretty(ot));
                let hint = order_hint(&elem, format!("xs.{name}_by(fn(o) => o.total)"));
                return Some(self.error_try(node, message, hint));
            }
            // Records are the interesting exclusion. Grouping them by a key is
            // a different question.
            ("T[]", "tally") => {
                let plain = matches!(*elem, Type::Num | Type::Str | Type::Bool | Type::Dur | Type::Var(_));
                if plain || is_handle(&elem, &["Colour"]) {
                    return None;
                }
                let message = format!("tally wants values that compare by value, got {}", self.pretty(&elem));
                return Some(self.error_try(node, message, "num, str, bool, dur and Colour do"));
            }
            ("T[]", "chunk") => {
                if given("size") != given("by") {
                    return None;
                }
                let hint = "xs.chunk(3) or xs.chunk(by: fn(o) => o.grade)";
                return Some(self.error_try(node, "chunk wants a size or a by, and not both", hint));
            }
            ("Map[K, V]", "get" | "has" | "remove") => {
                self.keyable(node.into(), &elem, "map key");
                return None;
            }
            ("Set[T]", "add" | "has" | "remove") => {
                self.keyable(node.into(), &elem, "set element");
                return None;
            }
            _ => return None,
        };
        let key = self.resolve(&bound(binding, "K"));
        if if name == "sort" { sortable(&key) } else { orderable(&key) } {
            return None;
        }
        let shown = self.pretty(&key);
        Some(self.error(node, format!("{keyed} {shown}, which has no order")))
    }

    /// The new columns' names are the caller's own, so the row type that comes
    /// back is built from the call.
    fn with_columns(&mut self, node: &Expr, ot: &Ty, args: &Args) -> Ty {
        const HINT: &str = "t.with(speed: t.distance / t.time)";
        if !args.positional.is_empty() {
            self.drop_args(args);
            return self.error_try(node, "with takes each column by name", HINT);
        }
        let row = if let Type::Table(row) = &**ot { self.resolve(row) } else { var() };
        let Type::Record(r) = &*row else {
            self.drop_args(args);
            let shown = self.pretty(ot);
            return self.error(node, format!("with needs a known row type, got {shown}"));
        };
        let mut fields = r.fields.clone();
        for (name, value) in &args.named {
            let t = self.plain(value);
            match &*t {
                Type::Col(x) | Type::List(x) => match fields.iter_mut().find(|f| *f.name == **name) {
                    Some(f) => (f.ty, f.default) = (x.clone(), None),
                    None => fields.push(Field { name: name.as_str().into(), ty: x.clone(), default: None }),
                },
                Type::Var(_) => {}
                // One plain value stands for the whole column, as it does
                // beside one in arithmetic.
                Type::Num | Type::Quantity(_) | Type::Str | Type::Bool | Type::Dur => {
                    match fields.iter_mut().find(|f| *f.name == **name) {
                        Some(f) => (f.ty, f.default) = (t.clone(), None),
                        None => fields.push(Field { name: name.as_str().into(), ty: t.clone(), default: None }),
                    }
                }
                _ => {
                    let shown = self.pretty(&t);
                    self.error_try(value, format!("with's {name} wants a column, a list or one plain value, got {shown}"), HINT);
                }
            }
        }
        Rc::new(Type::Table(Rc::new(Type::Record(RecordType { fields }))))
    }

    /// The columns of both tables. The key's name decides the type of the
    /// row, so it has to be written out.
    fn join(&mut self, node: &Expr, ot: &Ty, left: bool, args: &Args) -> Ty {
        const HINT: &str = "samples.join(sites, on: \"site\")";
        let word = if left { "left_join" } else { "join" };
        let ([other], [(label, on)]) = (&args.positional[..], &args.named[..]) else {
            self.drop_args(args);
            return self.error_try(node, format!("{word} wants another table and the column they share"), HINT);
        };
        let theirs = self.plain(other);
        self.expr(on);
        let (Type::Table(a), Type::Table(b)) = (&**ot, &*theirs) else {
            let shown = self.pretty(&theirs);
            return self.error_try(other, format!("{word} wants a table, got {shown}"), HINT);
        };
        let (a, b) = (self.resolve(a), self.resolve(b));
        let (Type::Record(a), Type::Record(b)) = (&*a, &*b) else {
            return self.error(node, format!("{word} needs two tables of known row types"));
        };
        let ExprKind::Str(key) = &on.kind else {
            return self.error_try(on, format!("{word}'s on wants the name of a column, written out"), HINT);
        };
        if label != "on" {
            return self.error_try(node, format!("{word} has no argument '{label}'"), HINT);
        }
        let (Some(mine), Some(yours)) = (a.get(key), b.get(key)) else {
            let (first, second) = (self.pretty(ot), self.pretty(&theirs));
            return self.error(on, format!("{word} needs '{key}' in both tables, got {first} and {second}"));
        };
        let (x, y) = (widen(&self.resolve(&mine.ty)), widen(&self.resolve(&yours.ty)));
        if x != y || !groupable(&x) {
            let (x, y) = (self.pretty(&x), self.pretty(&y));
            return self.error(on, format!("{word}'s key '{key}' cannot match {x} with {y}"));
        }
        let mut fields = a.fields.clone();
        for f in b.fields.iter().filter(|f| *f.name != **key) {
            if a.get(&f.name).is_some() {
                let hint = format!("Table({{{key}: u.{key}, other_{0}: u.{0}}}) renames one", f.name);
                return self.error_try(node, format!("both tables have a column '{}'", f.name), hint);
            }
            let gap = left && !matches!(*self.resolve(&f.ty), Type::Opt(_));
            let ty = if gap { opt(f.ty.clone()) } else { f.ty.clone() };
            fields.push(Field { name: f.name.clone(), ty, default: None });
        }
        Rc::new(Type::Table(Rc::new(Type::Record(RecordType { fields }))))
    }

    /// `ask` answers a question with text, and a record type or a record of
    /// type names with that record, so its return depends on how the argument
    /// is written.
    fn ask(&mut self, node: &Expr, ot: &Ty, args: &Args) -> Ty {
        let ([arg], []) = (&args.positional[..], &args.named[..]) else {
            self.drop_args(args);
            return self.error(node, "ask wants one question or one schema record");
        };
        let picture = is_handle(ot, &["Image", "Region"]);
        if let Some(t) = self.type_argument(arg) {
            if !picture {
                return self.error(node, "schema extraction works on images only");
            }
            if !matches!(*t, Type::Record(_)) {
                let ExprKind::Name(name) = &arg.kind else { return var() };
                let shown = self.pretty(&t);
                return self.error(arg, format!("ask wants a record type, {name} is {shown}"));
            }
            self.w.out.targets.insert(node.id, t.clone());
            return t;
        }
        if let ExprKind::Record(items) = &arg.kind {
            if !picture {
                return self.error(node, "schema extraction works on images only");
            }
            let mut fields = Vec::new();
            for item in items {
                let kind = match item {
                    RecordItem::Field(name, Expr { kind: ExprKind::Str(kind), .. }) => match kind.as_str() {
                        "num" => Ok((name, num())),
                        "str" => Ok((name, text())),
                        "bool" => Ok((name, boolean())),
                        _ => Err(name.as_str()),
                    },
                    RecordItem::Field(name, _) => Err(name.as_str()),
                    RecordItem::Spread(_) => Err("..."),
                };
                match kind {
                    Ok((name, t)) => fields.push((Name::from(name.as_str()), opt(t))),
                    Err(name) => {
                        return self.error_try(
                            arg,
                            format!("ask schema field '{name}' must be \"num\", \"str\" or \"bool\""),
                            "img.ask({total: \"num\", vendor: \"str\"})",
                        );
                    }
                }
            }
            let t = record(fields);
            self.w.out.targets.insert(node.id, t.clone());
            return t;
        }
        let t = self.expr(arg);
        let t = self.resolve(&t);
        if matches!(*t, Type::Record(_)) {
            return self.error(arg, "ask schemas must be record literals");
        }
        self.expect(arg, &t, &text(), "ask");
        text()
    }
}

/// What a function for this native type alone is called, `rna_text` for an
/// `Rna` and `text`, and `count_table_text` for a `CountTable`.
pub fn own_name(t: &Ty, name: &str) -> Option<String> {
    let Type::Opaque(id) = &**t else { return None };
    let title = id.rsplit("::").next()?;
    let mut out = String::new();
    for c in title.split('[').next()?.chars() {
        if c.is_uppercase() && !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    Some(format!("{out}_{name}"))
}

/// Whether a type is one a package can declare and hand out. Core types are
/// left alone, or every function over a `str` would become a method of it.
fn declarable(t: &Ty) -> bool {
    matches!(**t, Type::Opaque(_) | Type::Record(_) | Type::Refined(_))
}
