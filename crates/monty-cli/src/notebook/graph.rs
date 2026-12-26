//! What each cell defines, what it reads and what it changes.

use monty_check::{changes, Ty, Type};
use monty_syntax::ast::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What the cells above have settled, by name.
#[derive(Default)]
pub struct Known {
    /// Functions that change something handed to them or outside them.
    pub changers: HashMap<String, Changer>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Changer {
    /// The parameters whose contents it changes, by place.
    params: BTreeSet<usize>,
    /// The outside names it changes.
    names: BTreeSet<String>,
}

#[derive(Default, Debug)]
pub struct Reading {
    pub definitions: BTreeSet<String>,
    /// Names it uses and does not define.
    pub references: BTreeSet<String>,
    /// Outside names it changes, with the first line that does, counted
    /// inside the cell.
    pub changes: BTreeMap<String, u32>,
    /// Sliders it binds at its top level.
    pub sliders: Vec<String>,
    pub changers: HashMap<String, Changer>,
}

/// Reads a cell. `types` is what the checker made of its expressions, and
/// without it only an assignment counts as a change.
pub fn read(tree: &[Stmt], known: &Known, types: &dyn Fn(NodeId) -> Option<Ty>) -> Reading {
    let mut out = Reading { definitions: tree.iter().flat_map(definitions).collect(), ..Reading::default() };
    out.sliders = tree.iter().filter_map(slider).map(|(name, _)| name.to_string()).collect();
    // A function may call one below it, so what each changes is settled first.
    let mut changers = known.changers.clone();
    changers.retain(|name, _| !out.definitions.contains(name));
    loop {
        let mut grew = false;
        for s in tree {
            if let StmtKind::Fn(f) = &s.kind {
                let found = changer(f, &changers, types);
                if found != Changer::default() && changers.get(&f.sig.name) != Some(&found) {
                    changers.insert(f.sig.name.clone(), found);
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    let mut walk = Walk::new(&changers, types);
    walk.block(tree);
    out.references = std::mem::take(&mut walk.uses).into_iter().filter(|n| !out.definitions.contains(n)).collect();
    out.changes = std::mem::take(&mut walk.changes);
    out.changes.retain(|n, _| !out.definitions.contains(n));
    drop(walk);
    changers.retain(|name, _| out.definitions.contains(name));
    out.changers = changers;
    out
}

/// A `let` that binds a slider by name, with the slider's arguments.
pub fn slider(s: &Stmt) -> Option<(&str, &Args)> {
    let StmtKind::Let { name, value, .. } = &s.kind else { return None };
    match &value.kind {
        ExprKind::Call(callee, args) if matches!(&callee.kind, ExprKind::Name(n) if n == "slider") => Some((name, args)),
        _ => None,
    }
}

pub fn definitions(s: &Stmt) -> Vec<String> {
    match &s.kind {
        StmtKind::Let { name, .. } | StmtKind::Type { name, .. } | StmtKind::NativeType { name } => vec![name.clone()],
        StmtKind::Use { alias, .. } => vec![alias.clone()],
        StmtKind::Fn(f) => vec![f.sig.name.clone()],
        StmtKind::NativeFn(sig) => vec![sig.name.clone()],
        StmtKind::Service(s) => vec![s.name.clone()],
        StmtKind::Layer(l) => vec![l.name.clone()],
        StmtKind::LetPair { first, second, .. } => vec![first.clone(), second.clone()],
        StmtKind::LetPattern { pattern, .. } => pattern.names().into_iter().map(str::to_string).collect(),
        StmtKind::Foreign { decls, .. } => decls
            .iter()
            .map(|d| match d {
                ForeignDecl::Struct { name, .. } | ForeignDecl::Fn { name, .. } => name.clone(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn changer(f: &FnDef, known: &HashMap<String, Changer>, types: &dyn Fn(NodeId) -> Option<Ty>) -> Changer {
    let mut walk = Walk::new(known, types);
    walk.scopes.push(HashMap::new());
    for (i, p) in f.sig.params.iter().enumerate() {
        walk.bind(&p.name, Bound::Param(i));
        p.pattern.iter().flat_map(|p| p.names()).for_each(|n| walk.bind(n, Bound::Param(i)));
    }
    walk.block(&f.body);
    Changer { params: walk.params, names: walk.changes.into_keys().collect() }
}

/// What a name in scope stands for.
#[derive(Clone)]
enum Bound {
    Own,
    Param(usize),
    /// Another way to reach what an outside name holds.
    Alias(String),
}

struct Walk<'a> {
    known: &'a HashMap<String, Changer>,
    types: &'a dyn Fn(NodeId) -> Option<Ty>,
    /// Innermost last. A cell's top level has none, so its names and those
    /// from other cells both read as outside.
    scopes: Vec<HashMap<String, Bound>>,
    /// The cell's own names that reach what another cell's hold.
    aliases: HashMap<String, String>,
    uses: BTreeSet<String>,
    changes: BTreeMap<String, u32>,
    params: BTreeSet<usize>,
}

impl<'a> Walk<'a> {
    fn new(known: &'a HashMap<String, Changer>, types: &'a dyn Fn(NodeId) -> Option<Ty>) -> Self {
        let aliases = HashMap::new();
        Walk { known, types, scopes: vec![], aliases, uses: BTreeSet::new(), changes: BTreeMap::new(), params: BTreeSet::new() }
    }

    fn bind(&mut self, name: &str, to: Bound) {
        match self.scopes.last_mut() {
            Some(scope) => {
                scope.insert(name.to_string(), to);
            }
            None => {
                if let Bound::Alias(root) = to {
                    self.aliases.insert(name.to_string(), root);
                }
            }
        }
    }

    fn found(&self, name: &str) -> Option<&Bound> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn uses(&mut self, name: &str) {
        // `stats.Model` is reached through `stats`.
        let name = name.split('.').next().unwrap_or(name);
        if self.found(name).is_none() {
            self.uses.insert(name.to_string());
        }
    }

    fn inner(&mut self, f: impl FnOnce(&mut Self)) {
        self.scopes.push(HashMap::new());
        f(self);
        self.scopes.pop();
    }

    fn own(&mut self, pattern: &Pattern) {
        pattern.names().into_iter().for_each(|n| self.bind(n, Bound::Own));
    }

    /// The name at the root of `a.b[c]`, when what it leads to is shared.
    fn root<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        match &e.kind {
            ExprKind::Name(n) => Some(n),
            ExprKind::Attr(x, _) | ExprKind::Maybe(x) => self.root(x),
            ExprKind::Index(x, _) => {
                // A row taken from a table is a copy of it.
                let copied = (self.types)(x.id).is_some_and(|t| matches!(*t, Type::Table(_) | Type::Col(_)));
                if copied { None } else { self.root(x) }
            }
            _ => None,
        }
    }

    fn changed(&mut self, name: &str, line: u32) {
        match self.found(name) {
            Some(Bound::Own) => {}
            Some(Bound::Param(i)) => {
                self.params.insert(*i);
            }
            Some(Bound::Alias(root)) => {
                let root = root.clone();
                self.changes.entry(root).or_insert(line);
            }
            None => {
                let name = self.aliases.get(name).cloned().unwrap_or_else(|| name.to_string());
                self.changes.entry(name).or_insert(line);
            }
        }
    }

    /// Whatever `e` leads to had its contents changed.
    fn altered(&mut self, e: &Expr) {
        if let Some(name) = self.root(e) {
            self.changed(&name.to_string(), e.pos.line);
        }
    }

    /// What a name bound to this value reaches.
    fn reach(&self, value: &Expr) -> Bound {
        let Some(name) = self.root(value) else { return Bound::Own };
        match self.found(name) {
            Some(b) => b.clone(),
            None => Bound::Alias(self.aliases.get(name).cloned().unwrap_or_else(|| name.to_string())),
        }
    }

    fn block(&mut self, body: &[Stmt]) {
        body.iter().for_each(|s| self.stmt(s));
    }

    fn stmt(&mut self, s: &Stmt) {
        self.attrs(&s.attrs);
        match &s.kind {
            StmtKind::Let { name, ty, value } => {
                ty.iter().for_each(|t| self.ty(t));
                self.expr(value);
                let to = self.reach(value);
                self.bind(name, to);
            }
            StmtKind::LetPattern { pattern, value } => {
                self.expr(value);
                let to = self.reach(value);
                pattern.names().into_iter().for_each(|n| self.bind(n, to.clone()));
            }
            StmtKind::LetPair { first, second, value, .. } => {
                self.expr(value);
                self.bind(first, Bound::Own);
                self.bind(second, Bound::Own);
            }
            StmtKind::Assign { target, value } => {
                self.expr(value);
                self.expr(target);
                match &target.kind {
                    // Giving a local name a new value changes nothing outside.
                    ExprKind::Name(n) if self.found(n).is_some() => {
                        let to = self.reach(value);
                        if let Some(scope) = self.scopes.iter_mut().rev().find(|s| s.contains_key(n)) {
                            scope.insert(n.clone(), to);
                        }
                    }
                    ExprKind::Name(n) => {
                        self.changes.entry(n.clone()).or_insert(target.pos.line);
                    }
                    ExprKind::Attr(x, _) | ExprKind::Index(x, _) | ExprKind::Slice(x, ..) | ExprKind::Pick(x, ..) => self.altered(x),
                    _ => {}
                }
            }
            StmtKind::Fn(f) => {
                self.bind(&f.sig.name, Bound::Own);
                self.function(f);
            }
            StmtKind::Type { tyvars, ty, .. } => self.generic(tyvars, |w| w.ty(ty)),
            StmtKind::Service(def) => {
                def.default.iter().for_each(|d| self.uses(d));
                def.ops.iter().for_each(|sig| self.signature(sig));
            }
            StmtKind::Layer(def) => {
                self.uses(&def.service);
                self.inner(|w| {
                    w.params(&def.params);
                    w.block(&def.state);
                    def.ops.iter().for_each(|f| w.function(f));
                });
            }
            StmtKind::If { cond, then, other } => {
                self.expr(cond);
                self.inner(|w| w.block(then));
                other.iter().for_each(|b| self.inner(|w| w.block(b)));
            }
            StmtKind::For { target, iter, body } => {
                self.expr(iter);
                let to = self.reach(iter);
                self.inner(|w| {
                    target.names().into_iter().for_each(|n| w.bind(n, to.clone()));
                    w.block(body);
                });
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.inner(|w| w.block(body));
            }
            StmtKind::Return(e) => e.iter().for_each(|e| self.expr(e)),
            StmtKind::Yield(e) | StmtKind::Assert(e) | StmtKind::Expr(e) => self.expr(e),
            StmtKind::Test { cases, body, .. } => {
                cases.iter().for_each(|(_, e)| self.expr(e));
                self.inner(|w| {
                    cases.iter().for_each(|(p, _)| w.own(p));
                    w.block(body);
                });
            }
            StmtKind::Before(b) | StmtKind::After(b) | StmtKind::AssertFails(b) => self.inner(|w| w.block(b)),
            StmtKind::Module { body, .. } => self.inner(|w| {
                body.iter().flat_map(definitions).for_each(|n| w.bind(&n, Bound::Own));
                w.block(body);
            }),
            StmtKind::NativeFn(sig) => self.signature(sig),
            StmtKind::Use { alias, .. } => self.bind(alias, Bound::Own),
            StmtKind::NativeType { .. } | StmtKind::Foreign { .. } | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn attrs(&mut self, attrs: &[Attribute]) {
        for a in attrs {
            if a.name.contains('.') {
                self.uses(&a.name);
            }
            // A derive's arguments name what writes the code.
            let args = a.args.iter().filter(|e| a.name != "derive" || !matches!(e.kind, ExprKind::Name(_)));
            args.chain(a.named.iter().map(|(_, e)| e)).for_each(|e| self.expr(e));
        }
    }

    fn generic(&mut self, names: &[String], f: impl FnOnce(&mut Self)) {
        self.inner(|w| {
            names.iter().for_each(|n| w.bind(n, Bound::Own));
            f(w);
        });
    }

    fn signature(&mut self, sig: &Signature) {
        self.attrs(&sig.attrs);
        sig.needs.iter().flatten().for_each(|(n, _)| self.uses(n));
        self.generic(&sig.tyvars.names, |w| {
            w.params(&sig.params);
            sig.ret.iter().for_each(|t| w.ty(t));
        });
    }

    fn function(&mut self, f: &FnDef) {
        self.signature(&f.sig);
        self.generic(&f.sig.tyvars.names, |w| {
            w.params(&f.sig.params);
            w.block(&f.body);
        });
    }

    /// Declares parameters in the scope at hand, their defaults read outside.
    fn params(&mut self, params: &[Param]) {
        for p in params {
            p.ty.iter().for_each(|t| self.ty(t));
            p.default.iter().for_each(|e| self.expr(e));
        }
        for p in params {
            if !p.name.is_empty() {
                self.bind(&p.name, Bound::Own);
            }
            p.pattern.iter().for_each(|p| self.own(p));
        }
    }

    fn args(&mut self, args: &Args) {
        args.positional.iter().chain(args.named.iter().map(|(_, e)| e)).for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Num(_) | ExprKind::Dur(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Missing | ExprKind::Hole => {}
            ExprKind::FString(parts) => parts.iter().for_each(|p| {
                if let FPart::Expr(e) = p {
                    self.expr(e);
                }
            }),
            ExprKind::Fn(f) => self.inner(|w| {
                w.params(&f.params);
                f.ret.iter().for_each(|t| w.ty(t));
                w.block(&f.body);
            }),
            ExprKind::Name(n) => self.uses(n),
            ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().for_each(|e| self.expr(e)),
            ExprKind::Record(items) => items.iter().for_each(|i| match i {
                RecordItem::Field(_, e) | RecordItem::Spread(e) => self.expr(e),
            }),
            ExprKind::Unary(_, x) | ExprKind::Attr(x, _) | ExprKind::Maybe(x) => self.expr(x),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Near { left, right, within } => {
                self.expr(left);
                self.expr(right);
                within.iter().for_each(|e| self.expr(e));
            }
            ExprKind::Call(callee, args) => {
                self.expr(callee);
                self.args(args);
                let ExprKind::Name(name) = &callee.kind else { return };
                if self.found(name).is_some_and(|b| !matches!(b, Bound::Own)) {
                    return;
                }
                let Some(known) = self.known.get(name) else { return };
                for i in &known.params {
                    if let Some(arg) = args.positional.get(*i) {
                        self.altered(arg);
                    }
                }
                // What it changes is outside every scope here.
                for n in &known.names {
                    self.changes.entry(n.clone()).or_insert(e.pos.line);
                }
            }
            ExprKind::Method(x, name, args) => {
                self.expr(x);
                self.args(args);
                if (self.types)(x.id).is_some_and(|t| changes(&t, name)) {
                    self.altered(x);
                }
            }
            ExprKind::Slice(x, a, b) => {
                self.expr(x);
                a.iter().chain(b).for_each(|e| self.expr(e));
            }
            ExprKind::Pick(x, a, b) => {
                self.expr(x);
                for axis in [a, b] {
                    match &**axis {
                        Axis::At(e) => self.expr(e),
                        Axis::Span(a, b) => a.iter().chain(b).for_each(|e| self.expr(e)),
                    }
                }
            }
            ExprKind::As { expr, ty, .. } => {
                self.expr(expr);
                self.ty(ty);
            }
            ExprKind::If { cond, then, other } => [cond, then, other].into_iter().for_each(|e| self.expr(e)),
            ExprKind::Match(x, arms) => {
                self.expr(x);
                for arm in arms {
                    self.inner(|w| {
                        w.own(&arm.pattern);
                        arm.guard.iter().for_each(|e| w.expr(e));
                        match &arm.body {
                            ArmBody::Expr(e) => w.expr(e),
                            ArmBody::Block(b) => w.block(b),
                        }
                    });
                }
            }
            ExprKind::Provide(layers, body) => {
                layers.iter().for_each(|e| self.expr(e));
                self.inner(|w| w.block(body));
            }
        }
    }

    fn ty(&mut self, t: &TypeExpr) {
        match t {
            TypeExpr::Named(n, _) => self.uses(n),
            TypeExpr::App(n, args, _) => {
                self.uses(n);
                args.iter().for_each(|t| self.ty(t));
            }
            TypeExpr::Quantity(units) => units.iter().for_each(|(n, _)| self.uses(n)),
            TypeExpr::List(t) | TypeExpr::Opt(t) => self.ty(t),
            TypeExpr::Tuple(ts) => ts.iter().for_each(|t| self.ty(t)),
            TypeExpr::Fn(params, ret) => {
                params.iter().for_each(|t| self.ty(t));
                self.ty(ret);
            }
            TypeExpr::Record(fields) => {
                // A constraint may read the fields beside its own.
                let names: Vec<String> = fields.iter().map(|f| f.name.clone()).chain(["it".into()]).collect();
                for f in fields {
                    match &f.ty {
                        TypeExpr::Refined(t, pred) => {
                            self.ty(t);
                            self.generic(&names, |w| w.expr(pred));
                        }
                        t => self.ty(t),
                    }
                }
            }
            TypeExpr::Lit(_) | TypeExpr::Union(_) => {}
            TypeExpr::Refined(t, pred) => {
                self.ty(t);
                self.generic(&["it".to_string()], |w| w.expr(pred));
            }
            TypeExpr::And(a, b) => {
                self.ty(a);
                self.ty(b);
            }
        }
    }
}
