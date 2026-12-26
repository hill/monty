//! Syntax tree to instructions.
//!
//! A program is compiled twice. The first pass finds which variables a
//! closure captures and which are assigned after that, and its code is thrown
//! away. The second uses the answer, so a variable is boxed only when it is
//! both. Both passes walk the tree the same way, which is what lets a
//! variable be known by the order it was declared in.

use crate::builtins;
use crate::code::*;
use crate::code::Param;
use crate::media::Wanted;
use crate::module::Module;
use crate::native::NativeFn;
use crate::types::{show, TypeEnv};
use crate::value::Shape;
use crate::{sym, Error, Result, Value};
use monty_check::algebra::{open, widen};
use monty_check::types::Name;
use monty_check::{Built, Callee, Checked, Ty, Type};
use monty_syntax::ast::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What the compiler asks of the machine it compiles for.
pub trait Linker {
    fn module(&mut self, path: &str, from: &Globals) -> Result<Rc<Module>>;
    fn loaded(&self, key: &str) -> Option<Rc<Globals>>;
    /// A package's function, and whether it reaches services through
    /// `Host::op`.
    fn native(&self, module: &str, name: &str) -> Option<(NativeFn, bool)>;
}

pub struct TestCode {
    pub name: String,
    pub line: u32,
    /// Gives the cases, or None for a test that runs once.
    pub cases: Option<Rc<Proto>>,
    /// Takes one case and runs the test on it.
    pub run: Rc<Proto>,
}

pub struct Unit {
    pub main: Rc<Proto>,
    pub tests: Vec<TestCode>,
}

#[derive(Default, Clone, Copy)]
struct Flags {
    captured: bool,
    assigned: bool,
}

struct Var {
    name: Rc<str>,
    id: usize,
    reg: Reg,
}

#[derive(Default)]
struct Scope {
    vars: Vec<Var>,
    start: Reg,
}

struct Loop {
    breaks: Vec<usize>,
    continues: Vec<usize>,
    provides: u16,
    tries: u16,
}

struct FnState {
    name: Rc<str>,
    code: Vec<Op>,
    far: rustc_hash::FxHashMap<u32, u32>,
    lines: Vec<u32>,
    consts: Vec<Value>,
    numbers: HashMap<u64, u32>,
    strings: HashMap<Rc<str>, u32>,
    params: Vec<Param>,
    scopes: Vec<Scope>,
    next: Reg,
    most: Reg,
    captures: Vec<Capture>,
    /// The variable behind each capture, in the function that declares it.
    captured: Vec<usize>,
    loops: Vec<Loop>,
    provides: u16,
    tries: u16,
    /// The variable this function is bound to, for a named nested function.
    me: Option<usize>,
    /// The instruction the last label sits at. Nothing may be merged across
    /// it.
    label: usize,
    protos: Vec<Rc<Proto>>,
    fields: Vec<FieldSite>,
    shapes: Vec<Rc<Shape>>,
    spreads: Vec<Vec<Item>>,
    calls: Vec<CallSite>,
    casts: Vec<CastSite>,
    texts: Vec<[String; 3]>,
    uses: Vec<(Rc<Module>, u32)>,
    natives: Vec<NativeFn>,
    guards: Vec<(String, Vec<Rc<str>>)>,
    services: Vec<ServiceCode>,
    layers: Vec<LayerCode>,
    foreign: Vec<ForeignCode>,
    module_fns: Vec<(Rc<Globals>, u32)>,
}

impl FnState {
    fn new(name: Rc<str>) -> FnState {
        FnState {
            name,
            code: vec![],
            far: Default::default(),
            lines: vec![],
            consts: vec![],
            numbers: HashMap::new(),
            strings: HashMap::new(),
            params: vec![],
            scopes: vec![Scope::default()],
            next: 0,
            most: 0,
            captures: vec![],
            captured: vec![],
            loops: vec![],
            provides: 0,
            tries: 0,
            me: None,
            label: 0,
            protos: vec![],
            fields: vec![],
            shapes: vec![],
            spreads: vec![],
            calls: vec![],
            casts: vec![],
            texts: vec![],
            uses: vec![],
            natives: vec![],
            guards: vec![],
            services: vec![],
            layers: vec![],
            foreign: vec![],
            module_fns: vec![],
        }
    }
}

/// Where a name was found.
#[derive(Clone, Copy)]
enum Place {
    Local { reg: Reg, id: usize },
    Captured { at: u16, id: usize },
    Me,
    Global(u32),
    /// A global of the file, seen from what a derive wrote.
    Outer(u32),
}

/// Where a new binding goes.
#[derive(Clone, Copy)]
enum Slot {
    Global(u32),
    Reg { reg: Reg, boxed: bool },
}

pub struct Compiler<'a> {
    checked: &'a Checked,
    globals: Rc<Globals>,
    types: Rc<TypeEnv>,
    linker: &'a mut dyn Linker,
    fns: Vec<FnState>,
    vars: Vec<Flags>,
    known: Vec<Flags>,
    line: u32,
    declared: HashSet<String>,
    /// The file's own names, while compiling what a derive wrote.
    outer: Option<(Rc<Globals>, HashSet<String>)>,
    /// The `ask` whose answer the `as` around it judges.
    judged: Option<NodeId>,
    /// The line every instruction carries there, since the text it came from
    /// is nowhere a reader can look.
    pinned: Option<u32>,
    /// The jumps of the `x?` receivers whose field or call is not finished.
    chain: Vec<usize>,
    /// How many functions lie outside the module being compiled.
    floor: usize,
    before: Vec<&'a Block>,
    after: Vec<&'a Block>,
    tests: Vec<TestCode>,
}

/// Compiles statements against a module's globals. Top-level types land in
/// `types`, where the next entry of a session finds them.
pub fn compile<'a>(
    stmts: &'a [Stmt],
    checked: &'a Checked,
    globals: &Rc<Globals>,
    types: &Rc<TypeEnv>,
    tests: bool,
    linker: &'a mut dyn Linker,
) -> Result<Unit> {
    let mut c = Compiler {
        checked,
        globals: globals.clone(),
        types: types.clone(),
        linker,
        fns: vec![],
        vars: vec![],
        known: vec![],
        line: 0,
        declared: globals.own_names().iter().map(|n| n.to_string()).collect(),
        outer: None,
        judged: None,
        pinned: None,
        chain: Vec::new(),
        floor: 0,
        before: vec![],
        after: vec![],
        tests: vec![],
    };
    c.program(stmts, tests)?;
    c.known = std::mem::take(&mut c.vars);
    c.tests.clear();
    let main = c.program(stmts, tests)?;
    Ok(Unit { main, tests: c.tests })
}

/// A predicate as a function of the names it may read.
pub fn predicate(expr: &Expr, names: &[Rc<str>], globals: &Rc<Globals>, linker: &mut dyn Linker) -> Result<Rc<Proto>> {
    let checked = Checked::default();
    let mut c = Compiler {
        checked: &checked,
        globals: globals.clone(),
        types: Rc::default(),
        linker,
        fns: vec![],
        vars: vec![],
        known: vec![],
        line: 0,
        declared: HashSet::new(),
        outer: None,
        judged: None,
        pinned: None,
        chain: Vec::new(),
        floor: 0,
        before: vec![],
        after: vec![],
        tests: vec![],
    };
    let mut proto = None;
    for _ in 0..2 {
        c.known = std::mem::take(&mut c.vars);
        c.fns.push(FnState::new("where".into()));
        for name in names {
            c.f().params.push(Param { name: name.clone(), optional: false });
            let reg = c.alloc(1)?;
            c.declare(name, reg);
        }
        let s = c.operand(expr, None)?;
        c.emit(Op::Return { s });
        proto = Some(c.finish(false, false));
    }
    proto.ok_or_else(|| Error::new("the predicate is empty", 0))
}

impl<'a> Compiler<'a> {
    fn f(&mut self) -> &mut FnState {
        self.fns.last_mut().expect("a function is being compiled")
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T> {
        Err(Error::new(message, self.pinned.unwrap_or(self.line)))
    }

    fn emit(&mut self, op: Op) -> usize {
        let line = self.pinned.unwrap_or(self.line);
        let f = self.f();
        f.code.push(op);
        f.lines.push(line);
        f.code.len() - 1
    }

    fn here(&mut self) -> usize {
        let f = self.f();
        f.label = f.code.len();
        f.label
    }

    fn alloc(&mut self, n: u16) -> Result<Reg> {
        let line = self.line;
        let f = self.f();
        let at = f.next;
        match f.next.checked_add(n).filter(|next| *next < u16::MAX - 8) {
            Some(next) => {
                f.next = next;
                f.most = f.most.max(next);
                Ok(at)
            }
            None => Err(Error::new("this function holds too many values", line)),
        }
    }

    /// Registers for as many values as the program wrote.
    fn row(&mut self, n: usize) -> Result<Reg> {
        match u16::try_from(n) {
            Ok(n) => self.alloc(n),
            Err(_) => self.fail("this function holds too many values"),
        }
    }

    fn patch(&mut self, jumps: Vec<usize>, target: usize) -> Result<()> {
        let short = u16::try_from(target).ok().filter(|t| *t != FAR);
        let f = self.f();
        for at in jumps {
            match &mut f.code[at] {
                Op::Jump { to }
                | Op::JFalse { to, .. }
                | Op::JTrue { to, .. }
                | Op::JMissing { to, .. }
                | Op::JPresent { to, .. }
                | Op::JSet { to, .. }
                | Op::JUnset { to, .. }
                | Op::JSettled { to, .. }
                | Op::JSettledOr { to, .. }
                | Op::Try { to } => *to = target as u32,
                Op::JLt { to, .. }
                | Op::JLe { to, .. }
                | Op::JGt { to, .. }
                | Op::JGe { to, .. }
                | Op::JEq { to, .. }
                | Op::JNe { to, .. }
                | Op::JLtK { to, .. }
                | Op::JLeK { to, .. }
                | Op::JGtK { to, .. }
                | Op::JGeK { to, .. }
                | Op::JEqK { to, .. }
                | Op::JNeK { to, .. }
                | Op::Next { to, .. }
                | Op::RangeNext { to, .. } => {
                    *to = short.unwrap_or(FAR);
                    if short.is_none() {
                        f.far.insert(at as u32, target as u32);
                    }
                }
                other => unreachable!("{other:?} does not jump"),
            }
        }
        Ok(())
    }

    fn patch_here(&mut self, jumps: Vec<usize>) -> Result<()> {
        if jumps.is_empty() {
            return Ok(());
        }
        let here = self.here();
        self.patch(jumps, here)
    }

    // ---- names -------------------------------------------------------

    fn open(&mut self) {
        let f = self.f();
        let start = f.next;
        f.scopes.push(Scope { vars: vec![], start });
        self.types = TypeEnv::child(&self.types);
    }

    fn close(&mut self) {
        let f = self.f();
        if let Some(scope) = f.scopes.pop() {
            f.next = scope.start;
        }
        if let Some(parent) = self.types.parent() {
            self.types = parent;
        }
    }

    fn boxed(&self, id: usize) -> bool {
        self.known.get(id).is_some_and(|v| v.captured && v.assigned)
    }

    fn declare(&mut self, name: &str, reg: Reg) -> usize {
        let id = self.vars.len();
        self.vars.push(Flags::default());
        let scope = self.f().scopes.last_mut().expect("a scope is open");
        scope.vars.push(Var { name: name.into(), id, reg });
        id
    }

    fn at_top(&self) -> bool {
        self.fns.len() == self.floor + 1 && self.fns[0].scopes.len() == 1
    }

    /// Makes room for a new binding. The second `let` of a name in one scope
    /// writes to the first, so a closure over it sees the change.
    fn slot(&mut self, name: &str) -> Result<Slot> {
        if self.at_top() {
            return Ok(Slot::Global(self.globals.declare(name)));
        }
        let found = self.f().scopes.last().and_then(|s| s.vars.iter().find(|v| &*v.name == name));
        if let Some((id, reg)) = found.map(|v| (v.id, v.reg)) {
            self.vars[id].assigned = true;
            return Ok(Slot::Reg { reg, boxed: self.boxed(id) });
        }
        let reg = self.alloc(1)?;
        let id = self.declare(name, reg);
        let boxed = self.boxed(id);
        if boxed {
            self.emit(Op::EmptyCell { d: reg });
        }
        Ok(Slot::Reg { reg, boxed })
    }

    fn store(&mut self, slot: Slot, s: Reg) {
        match slot {
            Slot::Global(g) => self.emit(Op::SetGlobal { s, g }),
            Slot::Reg { reg, boxed: true } => self.emit(Op::SetCell { c: reg, s }),
            Slot::Reg { reg, boxed: false } if reg != s => self.emit(Op::Move { d: reg, s }),
            Slot::Reg { .. } => 0,
        };
    }

    fn find(&mut self, at: usize, name: &str) -> Result<Option<Place>> {
        for scope in self.fns[at].scopes.iter().rev() {
            if let Some(v) = scope.vars.iter().rev().find(|v| &*v.name == name) {
                return Ok(Some(Place::Local { reg: v.reg, id: v.id }));
            }
        }
        if at == 0 {
            return Ok(None);
        }
        let Some(outer) = self.find(at - 1, name)? else { return Ok(None) };
        let (id, capture) = match outer {
            Place::Local { reg, id } => {
                self.vars[id].captured = true;
                if self.fns[at].me == Some(id) && !self.known.get(id).is_some_and(|v| v.assigned) {
                    return Ok(Some(Place::Me));
                }
                (id, Capture::Reg(reg))
            }
            Place::Captured { at, id } => (id, Capture::Outer(at)),
            Place::Me => (self.fns[at - 1].me.unwrap_or(usize::MAX), Capture::Me),
            Place::Global(_) | Place::Outer(_) => return Ok(Some(outer)),
        };
        let f = &mut self.fns[at];
        if let Some(i) = f.captured.iter().position(|c| *c == id) {
            return Ok(Some(Place::Captured { at: i as u16, id }));
        }
        let Ok(i) = u16::try_from(f.captures.len()) else {
            return self.fail("this function captures too many names");
        };
        f.captures.push(capture);
        f.captured.push(id);
        Ok(Some(Place::Captured { at: i, id }))
    }

    fn place(&mut self, name: &str) -> Result<Place> {
        if let Some(place) = self.find(self.fns.len() - 1, name)? {
            return Ok(place);
        }
        if let Some((globals, declared)) = &self.outer {
            if !self.declared.contains(name) && declared.contains(name) {
                return Ok(Place::Outer(globals.declare(name)));
            }
        }
        if self.declared.contains(name) || builtins::value(name).is_some() || self.globals.slot(name).is_some() {
            return Ok(Place::Global(self.globals.declare(name)));
        }
        self.fail(format!("unknown name '{name}'"))
    }

    /// Whether a name still means the builtin of that name.
    fn is_builtin(&mut self, name: &str) -> bool {
        !self.declared.contains(name)
            && !self.outer.as_ref().is_some_and(|(_, d)| d.contains(name))
            && builtins::find(name).is_some()
            && matches!(self.place(name), Ok(Place::Global(_)))
    }

    // ---- functions ---------------------------------------------------

    fn finish(&mut self, generator: bool, native: bool) -> Rc<Proto> {
        let f = self.fns.pop().expect("a function is being compiled");
        let proto = Proto {
            name: f.name,
            code: f.code,
            far: f.far,
            lines: f.lines,
            consts: f.consts,
            params: f.params,
            regs: f.most.max(1),
            captures: f.captures,
            generator,
            native,
            module: self.globals.clone(),
            protos: f.protos,
            fields: f.fields,
            shapes: f.shapes,
            spreads: f.spreads,
            calls: f.calls,
            casts: f.casts,
            texts: f.texts,
            uses: f.uses,
            natives: f.natives,
            guards: f.guards,
            services: f.services,
            layers: f.layers,
            foreign: f.foreign,
            module_fns: f.module_fns,
        };
        #[cfg(debug_assertions)]
        crate::verify::verify(&proto);
        Rc::new(proto)
    }

    /// Opens a function and binds its parameters. A default is evaluated
    /// where the function was written, so none of them can see a parameter.
    fn params(&mut self, params: &[Param_]) -> Result<()> {
        let base = self.row(params.len())?;
        for (i, p) in params.iter().enumerate() {
            let named = Param { name: p.name.as_str().into(), optional: p.default.is_some() };
            self.f().params.push(named);
            if let Some(default) = &p.default {
                let reg = base + i as u16;
                let skip = self.emit(Op::JSet { s: reg, to: 0 });
                self.to(default, reg)?;
                self.patch_here(vec![skip])?;
            }
        }
        for (i, p) in params.iter().enumerate() {
            let reg = base + i as u16;
            match &p.pattern {
                Some(pattern) => self.destructure(pattern, reg)?,
                None => {
                    let id = self.declare(&p.name, reg);
                    if self.boxed(id) {
                        self.emit(Op::NewCell { d: reg, s: reg });
                    }
                }
            }
        }
        Ok(())
    }

    fn function(&mut self, name: &str, params: &[Param_], body: &[Stmt], me: Option<usize>) -> Result<Rc<Proto>> {
        let line = self.line;
        let mut state = FnState::new(name.into());
        state.me = me;
        self.fns.push(state);
        self.params(params)?;
        self.open();
        self.block(body)?;
        self.close();
        self.emit(Op::ReturnNil);
        self.line = line;
        Ok(self.finish(has_yield(body), false))
    }

    fn close_over(&mut self, proto: Rc<Proto>, d: Reg) -> Result<()> {
        let f = self.f();
        f.protos.push(proto);
        let i = index(f.protos.len(), self.line)?;
        self.emit(Op::Closure { d, i });
        Ok(())
    }

    /// Runs compiling code as a function of its own, with no parameters.
    fn thunk(&mut self, name: &str, body: impl FnOnce(&mut Self) -> Result<()>) -> Result<Rc<Proto>> {
        self.fns.push(FnState::new(name.into()));
        body(self)?;
        self.emit(Op::ReturnNil);
        Ok(self.finish(false, false))
    }

    // ---- statements --------------------------------------------------

    fn program(&mut self, stmts: &'a [Stmt], tests: bool) -> Result<Rc<Proto>> {
        self.fns.push(FnState::new("main".into()));
        self.before.clear();
        self.after.clear();
        for s in stmts {
            match &s.kind {
                StmtKind::Type { name, tyvars, ty } => self.types.declare(name, tyvars, ty),
                StmtKind::Fn(f) => self.declare_global(&f.sig.name),
                StmtKind::NativeFn(sig) => self.declare_global(&sig.name),
                StmtKind::Let { name, .. } => self.declare_global(name),
                StmtKind::LetPattern { pattern, .. } => pattern.names().iter().for_each(|n| self.declare_global(n)),
                StmtKind::LetPair { first, second, .. } => {
                    self.declare_global(first);
                    self.declare_global(second);
                }
                StmtKind::Use { alias, .. } => self.declare_global(alias),
                StmtKind::Service(d) => self.declare_global(&d.name),
                StmtKind::Layer(d) => self.declare_global(&d.name),
                StmtKind::Module { name, .. } => self.declare_global(name),
                StmtKind::Foreign { decls, .. } => {
                    for d in decls {
                        if let ForeignDecl::Fn { name, .. } = d {
                            self.declare_global(name);
                        }
                    }
                }
                StmtKind::Before(b) => self.before.push(b),
                StmtKind::After(b) => self.after.push(b),
                _ => {}
            }
        }
        // Declarations run first, so a call may stand above the function it
        // names. A layer reads its service, so services go before layers.
        for s in stmts.iter().filter(|s| matches!(s.kind, StmtKind::Use { .. })) {
            self.stmt(s)?;
        }
        for s in stmts.iter().filter(|s| is_declaration(&s.kind) && !matches!(s.kind, StmtKind::Layer(_) | StmtKind::Module { .. })) {
            self.stmt(s)?;
        }
        for s in stmts.iter().filter(|s| matches!(s.kind, StmtKind::Layer(_))) {
            self.stmt(s)?;
        }
        for s in stmts {
            if let StmtKind::Module { name, body } = &s.kind {
                self.line = s.pos.line;
                self.derived(name, body)?;
            }
        }
        let d = self.alloc(1)?;
        let rest: Vec<&Stmt> = stmts
            .iter()
            .filter(|s| !is_declaration(&s.kind) && !matches!(s.kind, StmtKind::Use { .. } | StmtKind::Type { .. }))
            .collect();
        for (i, s) in rest.iter().enumerate() {
            match &s.kind {
                StmtKind::Expr(e) if i + 1 == rest.len() && stmts.last().is_some_and(|l| std::ptr::eq(l, *s)) => {
                    self.to(e, d)?;
                    self.emit(Op::Return { s: d });
                }
                StmtKind::Test { name, cases, body } if tests => self.test(name, cases.as_ref(), body, s.pos.line)?,
                _ => self.stmt(s)?,
            }
        }
        self.emit(Op::ReturnNil);
        Ok(self.finish(false, false))
    }

    fn declare_global(&mut self, name: &str) {
        self.declared.insert(name.into());
        self.globals.declare(name);
    }

    fn test(&mut self, name: &str, cases: Option<&(Pattern, Expr)>, body: &'a [Stmt], line: u32) -> Result<()> {
        self.line = line;
        let table = match cases {
            None => None,
            Some((_, e)) => Some(self.thunk("cases", |c| {
                let s = c.operand(e, None)?;
                c.emit(Op::Return { s });
                Ok(())
            })?),
        };
        let (before, after) = (self.before.clone(), self.after.clone());
        let run = self.thunk("test", |c| {
            c.f().params.push(Param { name: "case".into(), optional: false });
            let case = c.alloc(1)?;
            c.open();
            if let Some((pattern, _)) = cases {
                c.destructure(pattern, case)?;
            }
            for block in &before {
                c.block(block)?;
            }
            // Teardown runs even when the body failed, so a handle a
            // `before` opened is still released.
            let failed = c.emit(Op::Try { to: 0 });
            c.f().tries += 1;
            c.open();
            c.block(body)?;
            c.close();
            c.emit(Op::Untry);
            c.f().tries -= 1;
            for block in &after {
                c.scoped(block)?;
            }
            c.emit(Op::ReturnNil);
            c.patch_here(vec![failed])?;
            for block in &after {
                c.scoped(block)?;
            }
            c.emit(Op::Rethrow);
            c.close();
            Ok(())
        })?;
        self.tests.push(TestCode { name: name.into(), line, cases: table, run });
        Ok(())
    }

    fn scoped(&mut self, body: &[Stmt]) -> Result<()> {
        self.open();
        self.block(body)?;
        self.close();
        Ok(())
    }

    fn block(&mut self, body: &[Stmt]) -> Result<()> {
        self.hoist(body)?;
        body.iter().try_for_each(|s| self.stmt(s))
    }

    /// A nested function may call one written below it, so all their names
    /// exist from the top of the block.
    fn hoist(&mut self, body: &[Stmt]) -> Result<()> {
        for s in body {
            match &s.kind {
                StmtKind::Type { name, tyvars, ty } => self.types.declare(name, tyvars, ty),
                StmtKind::Fn(f) if !self.at_top() => {
                    let fresh = !self.f().scopes.last().is_some_and(|sc| sc.vars.iter().any(|v| *v.name == f.sig.name));
                    if fresh {
                        self.slot(&f.sig.name)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// A block whose last statement gives it a value.
    fn valued(&mut self, body: &[Stmt], d: Reg) -> Result<()> {
        self.hoist(body)?;
        for (i, s) in body.iter().enumerate() {
            match &s.kind {
                StmtKind::Expr(e) if i + 1 == body.len() => return self.to(e, d),
                _ => self.stmt(s)?,
            }
        }
        let k = self.constant(Value::Nil);
        self.emit(Op::Const { d, k });
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Result<()> {
        self.line = s.pos.line;
        let mark = self.f().next;
        match &s.kind {
            StmtKind::Let { name, ty, value } => return self.let_(name, ty.as_ref(), value),
            StmtKind::LetPattern { pattern, value } => {
                // The names are not in scope while the value is read. The value
                // has a register of its own, since the pattern may write to
                // the variable it came from.
                let s = self.alloc(1)?;
                self.to(value, s)?;
                self.destructure(pattern, s)?;
                if self.at_top() {
                    self.f().next = s;
                }
                return Ok(());
            }
            StmtKind::LetPair { first, second, value, .. } => {
                let ExprKind::As { expr, ty, .. } = &value.kind else {
                    return self.fail("a pair wants a conversion, as in `let good, bad = raw as T[]`");
                };
                // The names are not in scope while the value is read.
                let pair = self.alloc(2)?;
                self.judged = self.asks_for(value, expr);
                self.to(expr, pair)?;
                let i = self.cast_site(value, ty, expr, false)?;
                self.emit(Op::CastPair { d: pair, s: pair, i });
                for (name, reg) in [(first, pair), (second, pair + 1)] {
                    let slot = self.slot(name)?;
                    self.store(slot, reg);
                }
                return Ok(());
            }
            StmtKind::Fn(f) => {
                if self.at_top() {
                    let proto = self.function(&f.sig.name, &f.sig.params, &f.body, None)?;
                    let d = self.alloc(1)?;
                    self.close_over(proto, d)?;
                    let g = self.globals.declare(&f.sig.name);
                    self.emit(Op::SetGlobal { s: d, g });
                } else {
                    let place = self.find(self.fns.len() - 1, &f.sig.name)?;
                    let Some(Place::Local { reg, id }) = place else {
                        return self.fail(format!("unknown name '{}'", f.sig.name));
                    };
                    let captured = self.vars[id].captured;
                    let proto = self.function(&f.sig.name, &f.sig.params, &f.body, Some(id))?;
                    // Something above took this name before there was a
                    // function in it, so it has to see the write.
                    self.vars[id].assigned |= captured;
                    if self.boxed(id) {
                        let d = self.alloc(1)?;
                        self.close_over(proto, d)?;
                        self.emit(Op::SetCell { c: reg, s: d });
                    } else {
                        self.close_over(proto, reg)?;
                    }
                }
            }
            StmtKind::Assign { target, value } => self.assign(target, value)?,
            StmtKind::Type { .. } | StmtKind::NativeType { .. } => {}
            StmtKind::If { cond, then, other } => {
                let skip = self.jump_unless(cond)?;
                self.f().next = mark;
                self.scoped(then)?;
                match other {
                    None => self.patch_here(skip)?,
                    Some(other) => {
                        let end = self.emit(Op::Jump { to: 0 });
                        self.patch_here(skip)?;
                        self.scoped(other)?;
                        self.patch_here(vec![end])?;
                    }
                }
            }
            StmtKind::While { cond, body } => {
                let top = self.here();
                let out = self.jump_unless(cond)?;
                self.f().next = mark;
                self.enter_loop();
                self.scoped(body)?;
                self.leave_loop(top, out)?;
            }
            StmtKind::For { target, iter, body } => self.for_(target, iter, body)?,
            StmtKind::Break | StmtKind::Continue => {
                let f = self.f();
                let (provides, tries) = (f.provides, f.tries);
                let Some(l) = f.loops.last() else { return self.fail("this is not inside a loop") };
                let (outer, handlers) = (l.provides, l.tries);
                self.unwind(provides - outer, tries - handlers);
                let jump = self.emit(Op::Jump { to: 0 });
                let last = self.f().loops.last_mut().expect("the loop was just seen");
                match s.kind {
                    StmtKind::Break => last.breaks.push(jump),
                    _ => last.continues.push(jump),
                }
            }
            StmtKind::Return(value) => {
                let f = self.f();
                let (provides, tries) = (f.provides, f.tries);
                match value {
                    Some(e) => {
                        let s = self.operand(e, None)?;
                        self.unwind(provides, tries);
                        self.line = e.pos.line;
                        self.emit(Op::Return { s });
                    }
                    None => {
                        self.unwind(provides, tries);
                        self.emit(Op::ReturnNil);
                    }
                }
            }
            StmtKind::Yield(e) => {
                let s = self.operand(e, None)?;
                self.emit(Op::Yield { s });
            }
            StmtKind::Assert(e) => self.assert(e, e)?,
            StmtKind::AssertFails(body) => {
                let failed = self.emit(Op::Try { to: 0 });
                self.f().tries += 1;
                self.scoped(body)?;
                self.f().tries -= 1;
                self.line = s.pos.line;
                self.emit(Op::Untry);
                self.emit(Op::DidNotFail);
                self.patch_here(vec![failed])?;
                self.emit(Op::Forget);
            }
            StmtKind::Expr(e) => {
                let d = self.alloc(1)?;
                self.to(e, d)?;
            }
            StmtKind::Use { path, alias } => {
                let module = self.linker.module(path, &self.globals.clone()).map_err(|e| e.at(s.pos.line))?;
                self.types.import(alias, &module.types);
                let g = self.globals.declare(alias);
                self.f().uses.push((module, g));
                let i = index(self.f().uses.len(), self.line)?;
                self.emit(Op::Use { i });
            }
            StmtKind::NativeFn(sig) => self.native(sig)?,
            StmtKind::Foreign { lib, decls } => {
                let globals = decls
                    .iter()
                    .map(|d| match d {
                        ForeignDecl::Fn { name, .. } => Some(self.globals.declare(name)),
                        ForeignDecl::Struct { .. } => None,
                    })
                    .collect();
                self.f().foreign.push(ForeignCode { lib: lib.clone(), decls: decls.clone(), globals });
                let i = index(self.f().foreign.len(), self.line)?;
                self.emit(Op::Foreign { i });
            }
            // Only a derive makes one, and only at the top of a file.
            StmtKind::Module { .. } => {}
            StmtKind::Service(def) => self.service(def)?,
            StmtKind::Layer(def) => self.layer(def)?,
            StmtKind::Test { .. } | StmtKind::Before(_) | StmtKind::After(_) => {}
        }
        self.f().next = mark;
        Ok(())
    }

    fn let_(&mut self, name: &str, ty: Option<&TypeExpr>, value: &Expr) -> Result<()> {
        let again = !self.at_top() && self.f().scopes.last().is_some_and(|s| s.vars.iter().any(|v| &*v.name == name));
        // The value is built where the variable will live. The name is
        // declared after, because the value may read an outer one of the
        // same name.
        let reg = self.alloc(1)?;
        self.to(value, reg)?;
        self.line = value.pos.line;
        if let Some(ty) = ty {
            let known = match self.checked.coercions.get(&value.id) {
                Some(t) => Some(t.clone()),
                // A type naming a parameter of the enclosing function has no
                // answer here, and Json never arrives under one.
                None => self.types.resolve(ty).ok(),
            };
            let plain = known.as_ref().is_none_or(|t| matches!(**t, Type::Fn(_) | Type::Json | Type::Nil | Type::Param(..)));
            if !plain && !matches!(value.kind, ExprKind::Num(_) | ExprKind::Str(_) | ExprKind::Bool(_)) {
                let ty = CastSite {
                    ty: known.expect("a known type"),
                    shown: show(ty),
                    source: shorten(value),
                    optional: false,
                };
                self.f().casts.push(ty);
                let i = index(self.f().casts.len(), self.line)?;
                self.emit(Op::Annotate { s: reg, i });
            }
        }
        if self.at_top() {
            let g = self.globals.declare(name);
            self.emit(Op::SetGlobal { s: reg, g });
            self.f().next = reg;
        } else if again {
            let slot = self.slot(name)?;
            self.store(slot, reg);
            self.f().next = reg;
        } else {
            let id = self.declare(name, reg);
            if self.boxed(id) {
                self.emit(Op::NewCell { d: reg, s: reg });
            }
        }
        Ok(())
    }

    fn unwind(&mut self, provides: u16, tries: u16) {
        if provides > 0 {
            self.emit(Op::Unprovide { n: provides });
        }
        for _ in 0..tries {
            self.emit(Op::Untry);
        }
    }

    fn enter_loop(&mut self) {
        let f = self.f();
        f.loops.push(Loop { breaks: vec![], continues: vec![], provides: f.provides, tries: f.tries });
    }

    fn leave_loop(&mut self, top: usize, mut out: Vec<usize>) -> Result<()> {
        let l = self.f().loops.pop().expect("a loop is open");
        self.patch(l.continues, top)?;
        self.emit(Op::Jump { to: top as u32 });
        out.extend(l.breaks);
        self.patch_here(out)
    }

    fn for_(&mut self, target: &Pattern, iter: &Expr, body: &[Stmt]) -> Result<()> {
        let line = self.line;
        let s = self.alloc(3)?;
        let range = match &iter.kind {
            ExprKind::Call(callee, args) if args.named.is_empty() && (1..=3).contains(&args.positional.len()) => {
                matches!(&callee.kind, ExprKind::Name(n) if n == "range" && self.is_builtin("range"))
                    .then_some(&args.positional)
            }
            _ => None,
        };
        match range {
            Some(args) => {
                for (i, a) in args.iter().enumerate() {
                    self.to(a, s + i as u16)?;
                }
                self.line = iter.pos.line;
                self.emit(Op::RangeIter { s, n: args.len() as u8 });
            }
            None => {
                self.to(iter, s)?;
                self.line = line;
                self.emit(Op::Iter { s });
            }
        }
        let top = self.here();
        self.open();
        let d = self.alloc(1)?;
        let next = match range {
            Some(_) => self.emit(Op::RangeNext { s, d, to: 0 }),
            None => self.emit(Op::Next { s, d, to: 0 }),
        };
        match &target.kind {
            PatternKind::Bind(name) => {
                let id = self.declare(name, d);
                if self.boxed(id) {
                    self.emit(Op::NewCell { d, s: d });
                }
            }
            _ => self.destructure(target, d)?,
        }
        self.enter_loop();
        self.scoped(body)?;
        self.close();
        self.line = line;
        self.leave_loop(top, vec![next])
    }

    fn assign(&mut self, target: &Expr, value: &Expr) -> Result<()> {
        match &target.kind {
            ExprKind::Name(name) => {
                let place = self.place(name)?;
                let s = self.alloc(1)?;
                self.to(value, s)?;
                self.line = target.pos.line;
                match place {
                    Place::Local { reg, id } => {
                        self.vars[id].assigned = true;
                        if self.boxed(id) {
                            self.emit(Op::SetCell { c: reg, s });
                        } else if !self.retarget(s, reg) {
                            self.emit(Op::Take { d: reg, s });
                        }
                    }
                    Place::Captured { at, id } => {
                        self.vars[id].assigned = true;
                        self.emit(Op::SetCapCell { i: at, s });
                    }
                    Place::Me => {
                        let me = self.fns.last().and_then(|f| f.me);
                        if let Some(id) = me {
                            self.vars[id].assigned = true;
                        }
                    }
                    Place::Outer(_) => return self.fail(format!("'{name}' belongs to the file")),
                    Place::Global(g) => {
                        self.emit(Op::SetGlobal { s, g });
                    }
                }
                Ok(())
            }
            // A write through a row or a column has to reach the table, so
            // these three spell out both steps and the machine decides.
            ExprKind::Attr(obj, name) => {
                if let ExprKind::Index(owner, key) = &obj.kind {
                    let o = self.operands(&[owner, key], value)?;
                    let i = self.field_site(name)?;
                    self.line = target.pos.line;
                    self.emit(Op::SetAtField { o, i });
                    return Ok(());
                }
                let s = self.operand(value, None)?;
                let o = self.operand(obj, None)?;
                let i = self.field_site(name)?;
                self.line = target.pos.line;
                self.emit(Op::SetField { o, i, s });
                Ok(())
            }
            ExprKind::Index(obj, key) => {
                match &obj.kind {
                    ExprKind::Attr(owner, name) => {
                        let o = self.operands(&[owner, key], value)?;
                        let i = self.field_site(name)?;
                        self.line = target.pos.line;
                        self.emit(Op::SetFieldAt { o, i });
                    }
                    ExprKind::Index(owner, first) => {
                        let o = self.operands(&[owner, first, key], value)?;
                        self.line = target.pos.line;
                        self.emit(Op::SetAtAt { o });
                    }
                    _ => {
                        let s = self.operand(value, None)?;
                        let o = self.operand(obj, None)?;
                        let k = self.operand(key, None)?;
                        self.line = target.pos.line;
                        self.emit(Op::SetIndex { o, k, s });
                    }
                }
                Ok(())
            }
            _ => self.fail("this cannot be assigned to"),
        }
    }

    /// `parts` in a row of registers with the value after them. The value is
    /// worked out first.
    fn operands(&mut self, parts: &[&Expr], value: &Expr) -> Result<Reg> {
        let o = self.alloc(parts.len() as u16 + 1)?;
        self.to(value, o + parts.len() as u16)?;
        for (i, e) in parts.iter().enumerate() {
            self.to(e, o + i as u16)?;
        }
        Ok(o)
    }

    /// Has the last instruction write to `to` when it wrote to `from`, which
    /// saves a move.
    fn retarget(&mut self, from: Reg, to: Reg) -> bool {
        let f = self.f();
        if f.label == f.code.len() {
            return false;
        }
        match f.code.last_mut() {
            Some(
                Op::Add { d, .. }
                | Op::Sub { d, .. }
                | Op::Mul { d, .. }
                | Op::Div { d, .. }
                | Op::Rem { d, .. }
                | Op::AddK { d, .. }
                | Op::SubK { d, .. }
                | Op::MulK { d, .. }
                | Op::DivK { d, .. }
                | Op::RemK { d, .. }
                | Op::Const { d, .. }
                | Op::Move { d, .. }
                | Op::Take { d, .. }
                | Op::Index { d, .. }
                | Op::Field { d, .. }
                | Op::GetGlobal { d, .. }
                | Op::Bin { d, .. },
            ) if *d == from => {
                *d = to;
                true
            }
            _ => false,
        }
    }

    fn outer_global(&mut self, g: u32, d: Reg) -> Result<Op> {
        let globals = self.outer.as_ref().map_or(&self.globals, |(g, _)| g).clone();
        self.f().module_fns.push((globals, g));
        let i = index(self.f().module_fns.len(), self.line)?;
        Ok(Op::ModuleFn { d, i })
    }

    /// What a derive wrote is a module of its own, which can also see the
    /// names of the file it sits in.
    fn derived(&mut self, name: &str, body: &'a [Stmt]) -> Result<()> {
        let g = self.globals.declare(name);
        let line = self.line;
        let globals = Globals::new(&self.globals.key, self.globals.path.clone());
        let types = TypeEnv::child(&self.types);
        let module = Rc::new(Module { globals: globals.clone(), types: types.clone() });
        let file = std::mem::replace(&mut self.globals, globals);
        let file_types = std::mem::replace(&mut self.types, types);
        let declared = std::mem::take(&mut self.declared);
        let blocks = (std::mem::take(&mut self.before), std::mem::take(&mut self.after));
        self.outer = Some((file, declared));
        self.pinned = Some(line);
        self.floor = self.fns.len();
        let proto = self.program(body, false);
        self.pinned = None;
        self.floor = 0;
        if let Some((file, declared)) = self.outer.take() {
            self.globals = file;
            self.declared = declared;
        }
        self.types = file_types;
        (self.before, self.after) = blocks;
        let s = self.alloc(1)?;
        self.close_over(proto?, s)?;
        self.emit(Op::Call { s, n: 0 });
        self.f().uses.push((module, g));
        let i = index(self.f().uses.len(), self.line)?;
        self.emit(Op::Use { i });
        Ok(())
    }

    fn native(&mut self, sig: &Signature) -> Result<()> {
        let key = self.globals.key.clone();
        let Some((call, through)) = self.linker.native(&key, &sig.name) else {
            return Err(Error::new(format!("native fn '{}' has no implementation", sig.name), sig.pos.line)
                .hint("a native function belongs to a package in the binary"));
        };
        self.fns.push(FnState::new(sig.name.as_str().into()));
        self.params(&sig.params)?;
        self.f().natives.push(call);
        let d = self.alloc(1)?;
        let needs: Vec<Rc<str>> = sig.needs.iter().flatten().map(|(n, _)| n.as_str().into()).collect();
        if !needs.is_empty() && !through {
            let own = format!("{}.{}", key.trim_start_matches("std:"), sig.name);
            self.f().guards.push((own, needs));
            self.emit(Op::Guard);
        }
        self.emit(Op::CallNative { d, i: 0 });
        self.emit(Op::Return { s: d });
        let proto = self.finish(false, true);
        let d = self.alloc(1)?;
        self.close_over(proto, d)?;
        let g = self.globals.declare(&sig.name);
        self.emit(Op::SetGlobal { s: d, g });
        Ok(())
    }

    fn service(&mut self, def: &ServiceDef) -> Result<()> {
        let key = self.globals.key.clone();
        let id = if key.is_empty() { def.name.clone() } else { format!("{key}::{}", def.name) };
        let default = def.default.as_ref().map(|n| self.globals.declare(n));
        let ops = def.ops.iter().map(|o| Ok((o.name.as_str().into(), self.lined_up(o)?))).collect::<Result<_>>()?;
        self.f().services.push(ServiceCode {
            id: id.into(),
            name: def.name.as_str().into(),
            ops,
            default,
        });
        let i = index(self.f().services.len(), self.line)?;
        let d = self.alloc(1)?;
        self.emit(Op::Service { d, i });
        let g = self.globals.declare(&def.name);
        self.emit(Op::SetGlobal { s: d, g });
        Ok(())
    }

    /// A function that takes an operation's arguments and gives all of them
    /// back, with the defaults the service wrote. Those belong to its own
    /// module, which a layer elsewhere cannot see into.
    fn lined_up(&mut self, sig: &Signature) -> Result<Rc<Proto>> {
        self.fns.push(FnState::new(sig.name.as_str().into()));
        self.params(&sig.params)?;
        let d = self.alloc(1)?;
        self.emit(Op::Tuple { d, s: 0, n: sig.params.len() as u16 });
        self.emit(Op::Return { s: d });
        Ok(self.finish(false, false))
    }

    fn layer(&mut self, def: &LayerDef) -> Result<()> {
        let d = self.alloc(1)?;
        self.dotted(&def.service, d)?;
        self.fns.push(FnState::new(def.name.as_str().into()));
        self.params(&def.params)?;
        self.open();
        self.block(&def.state)?;
        let s = self.row(def.ops.len())?;
        for (i, op) in def.ops.iter().enumerate() {
            self.line = op.sig.pos.line;
            let proto = self.function(&op.sig.name, &op.sig.params, &op.body, None)?;
            self.close_over(proto, s + i as u16)?;
        }
        let names: Vec<&str> = def.ops.iter().map(|o| o.sig.name.as_str()).collect();
        self.f().shapes.push(Shape::new(&names));
        let i = index(self.f().shapes.len(), self.line)?;
        self.emit(Op::Record { d: s, s, i });
        self.emit(Op::Return { s });
        self.close();
        let build = self.finish(false, false);
        self.f().layers.push(LayerCode { name: def.name.as_str().into(), build });
        let i = index(self.f().layers.len(), self.line)?;
        self.emit(Op::Layer { d, i });
        let g = self.globals.declare(&def.name);
        self.emit(Op::SetGlobal { s: d, g });
        Ok(())
    }

    /// A name that may reach into a module, as in `bank.Rates`.
    fn dotted(&mut self, name: &str, d: Reg) -> Result<()> {
        let mut parts = name.split('.');
        let first = parts.next().unwrap_or_default().to_string();
        self.name(&first, d)?;
        for part in parts {
            let i = self.field_site(part)?;
            self.emit(Op::Field { d, s: d, i });
        }
        Ok(())
    }

    // ---- assertions --------------------------------------------------

    fn assert(&mut self, e: &Expr, root: &Expr) -> Result<()> {
        let mark = self.f().next;
        let whole = format!("assert {}", source(root));
        let line = self.line;
        match &e.kind {
            ExprKind::Binary(BinOp::And, a, b) => {
                self.assert(a, root)?;
                self.line = line;
                return self.assert(b, root);
            }
            ExprKind::Binary(op, a, b) if op.is_comparison() => {
                let s = self.alloc(2)?;
                self.to(a, s)?;
                self.to(b, s + 1)?;
                let i = self.text_site([whole, String::new(), String::new()])?;
                self.line = line;
                self.emit(Op::AssertCompare { op: *op, s, i });
            }
            ExprKind::Near { left, right, within } => {
                let s = self.near(left, right, within.as_deref())?;
                let i = self.text_site([whole, String::new(), String::new()])?;
                self.line = line;
                self.emit(Op::AssertNear { s, i });
            }
            ExprKind::Unary(UnOp::Not, a) => {
                let s = self.operand(a, None)?;
                let i = self.text_site([whole, source(a), String::new()])?;
                self.line = line;
                self.emit(Op::AssertNot { s, i });
            }
            _ => {
                let s = self.operand(e, None)?;
                let part = if std::ptr::eq(e, root) { String::new() } else { source(e) };
                let i = self.text_site([whole, part, String::new()])?;
                self.line = line;
                self.emit(Op::Assert { s, i });
            }
        }
        self.f().next = mark;
        Ok(())
    }

    fn text_site(&mut self, texts: [String; 3]) -> Result<u16> {
        self.f().texts.push(texts);
        index(self.f().texts.len(), self.line)
    }

    // ---- patterns ----------------------------------------------------

    fn slots(&mut self, p: &Pattern) -> Result<Vec<(String, Slot)>> {
        p.names().into_iter().map(|n| Ok((n.to_string(), self.slot(n)?))).collect()
    }

    fn destructure(&mut self, p: &Pattern, s: Reg) -> Result<()> {
        let slots = self.slots(p)?;
        let mark = self.f().next;
        self.take_apart(p, s, &slots)?;
        self.f().next = mark;
        Ok(())
    }

    fn bind(&mut self, name: &str, s: Reg, slots: &[(String, Slot)]) {
        if let Some((_, slot)) = slots.iter().find(|(n, _)| n == name) {
            self.store(*slot, s);
        }
    }

    /// Binds a pattern that always fits, or stops the program.
    fn take_apart(&mut self, p: &Pattern, s: Reg, slots: &[(String, Slot)]) -> Result<()> {
        match &p.kind {
            PatternKind::Bind(name) => self.bind(name, s, slots),
            PatternKind::Record(fields, rest) => {
                self.emit(Op::WantRecord { s });
                for (name, sub) in fields {
                    let d = self.alloc(1)?;
                    let i = self.field_site(name)?;
                    self.emit(Op::Field { d, s, i });
                    self.take_apart(sub, d, slots)?;
                }
                if let Some(rest) = rest {
                    self.rest_of_record(fields, rest, s, slots)?;
                }
            }
            PatternKind::List(items, rest) => {
                self.emit(Op::WantList { s, n: items.len() as u16, rest: rest.is_some() });
                for (n, sub) in items.iter().enumerate() {
                    let d = self.alloc(1)?;
                    self.emit(Op::Element { d, s, n: n as u16 });
                    self.take_apart(sub, d, slots)?;
                }
                if let Some(rest) = rest {
                    let d = self.alloc(1)?;
                    self.emit(Op::RestOfList { d, s, n: items.len() as u16 });
                    self.bind(&rest.name, d, slots);
                }
            }
            PatternKind::Tuple(items) => {
                self.emit(Op::WantTuple { s, n: items.len() as u16 });
                for (n, sub) in items.iter().enumerate() {
                    let d = self.alloc(1)?;
                    self.emit(Op::Element { d, s, n: n as u16 });
                    self.take_apart(sub, d, slots)?;
                }
            }
            PatternKind::Wild | PatternKind::Lit(_) | PatternKind::Missing | PatternKind::Or(_) => {}
        }
        Ok(())
    }

    fn rest_of_record(&mut self, fields: &[(String, Pattern)], rest: &Rest, s: Reg, slots: &[(String, Slot)]) -> Result<()> {
        let names = fields.iter().map(|(n, _)| Item::Field(n.as_str().into())).collect();
        self.f().spreads.push(names);
        let i = index(self.f().spreads.len(), self.line)?;
        let d = self.alloc(1)?;
        self.emit(Op::RestOfRecord { d, s, i });
        self.bind(&rest.name, d, slots);
        Ok(())
    }

    /// Tests a pattern, adding the jumps taken when it does not fit.
    fn fits(&mut self, p: &Pattern, s: Reg, slots: &[(String, Slot)], miss: &mut Vec<usize>) -> Result<()> {
        match &p.kind {
            PatternKind::Wild => {}
            PatternKind::Bind(name) => self.bind(name, s, slots),
            PatternKind::Missing => {
                let j = self.emit(Op::JPresent { s, to: 0 });
                miss.push(j);
            }
            PatternKind::Lit(l) => {
                let k = self.constant(lit(l));
                let j = match u16::try_from(k) {
                    Ok(k) => self.emit(Op::JEqK { a: s, k, to: 0 }),
                    Err(_) => {
                        let b = self.alloc(1)?;
                        self.emit(Op::Const { d: b, k });
                        self.emit(Op::JEq { a: s, b, to: 0 })
                    }
                };
                miss.push(j);
            }
            PatternKind::Or(options) => {
                let mut hits = vec![];
                for (i, option) in options.iter().enumerate() {
                    let mut out = vec![];
                    self.fits(option, s, slots, &mut out)?;
                    if i + 1 == options.len() {
                        miss.extend(out);
                    } else {
                        let hit = self.emit(Op::Jump { to: 0 });
                        hits.push(hit);
                        self.patch_here(out)?;
                    }
                }
                self.patch_here(hits)?;
            }
            PatternKind::Record(fields, rest) => {
                for (name, sub) in fields {
                    let d = self.alloc(1)?;
                    let i = self.field_site(name)?;
                    self.emit(Op::TryField { d, s, i });
                    let j = self.emit(Op::JUnset { s: d, to: 0 });
                    miss.push(j);
                    self.fits(sub, d, slots, miss)?;
                }
                if let Some(rest) = rest {
                    self.rest_of_record(fields, rest, s, slots)?;
                }
            }
            PatternKind::List(items, rest) => {
                let d = self.alloc(1)?;
                let n = items.len() as u16;
                self.emit(if rest.is_some() { Op::ListAtLeast { d, s, n } } else { Op::ListFits { d, s, n } });
                let j = self.emit(Op::JFalse { c: d, to: 0 });
                miss.push(j);
                for (n, sub) in items.iter().enumerate() {
                    let d = self.alloc(1)?;
                    self.emit(Op::Element { d, s, n: n as u16 });
                    self.fits(sub, d, slots, miss)?;
                }
                if let Some(rest) = rest {
                    let d = self.alloc(1)?;
                    self.emit(Op::RestOfList { d, s, n });
                    self.bind(&rest.name, d, slots);
                }
            }
            PatternKind::Tuple(items) => {
                let d = self.alloc(1)?;
                self.emit(Op::TupleFits { d, s, n: items.len() as u16 });
                let j = self.emit(Op::JFalse { c: d, to: 0 });
                miss.push(j);
                for (n, sub) in items.iter().enumerate() {
                    let d = self.alloc(1)?;
                    self.emit(Op::Element { d, s, n: n as u16 });
                    self.fits(sub, d, slots, miss)?;
                }
            }
        }
        Ok(())
    }

    // ---- conditions --------------------------------------------------

    /// Jumps to be taken when the condition is false.
    fn jump_unless(&mut self, e: &Expr) -> Result<Vec<usize>> {
        let mark = self.f().next;
        let jumps = match &e.kind {
            ExprKind::Binary(BinOp::And, a, b) => {
                let mut jumps = self.jump_unless(a)?;
                jumps.extend(self.jump_unless(b)?);
                jumps
            }
            ExprKind::Binary(BinOp::Or, a, b) => {
                let hit = self.jump_if(a)?;
                let jumps = self.jump_unless(b)?;
                self.patch_here(hit)?;
                jumps
            }
            ExprKind::Unary(UnOp::Not, a) => self.jump_if(a)?,
            ExprKind::Binary(op, a, b) if op.is_comparison() => {
                let op = *op;
                if let (BinOp::Eq | BinOp::Ne, ExprKind::Missing) = (op, &b.kind) {
                    let s = self.operand(a, None)?;
                    self.line = e.pos.line;
                    vec![self.emit(if op == BinOp::Eq { Op::JPresent { s, to: 0 } } else { Op::JMissing { s, to: 0 } })]
                } else {
                    let a = self.operand(a, None)?;
                    let k = konst(b).map(|v| self.constant(v)).and_then(|k| u16::try_from(k).ok());
                    if let Some(k) = k {
                        self.line = e.pos.line;
                        vec![self.emit(match op {
                            BinOp::Lt => Op::JLtK { a, k, to: 0 },
                            BinOp::Le => Op::JLeK { a, k, to: 0 },
                            BinOp::Gt => Op::JGtK { a, k, to: 0 },
                            BinOp::Ge => Op::JGeK { a, k, to: 0 },
                            BinOp::Eq => Op::JEqK { a, k, to: 0 },
                            _ => Op::JNeK { a, k, to: 0 },
                        })]
                    } else {
                        let b = self.operand(b, None)?;
                        self.line = e.pos.line;
                        vec![self.emit(match op {
                            BinOp::Lt => Op::JLt { a, b, to: 0 },
                            BinOp::Le => Op::JLe { a, b, to: 0 },
                            BinOp::Gt => Op::JGt { a, b, to: 0 },
                            BinOp::Ge => Op::JGe { a, b, to: 0 },
                            BinOp::Eq => Op::JEq { a, b, to: 0 },
                            _ => Op::JNe { a, b, to: 0 },
                        })]
                    }
                }
            }
            _ => {
                let c = self.operand(e, None)?;
                self.line = e.pos.line;
                vec![self.emit(Op::JFalse { c, to: 0 })]
            }
        };
        self.f().next = mark;
        Ok(jumps)
    }

    /// Jumps to be taken when the condition is true.
    fn jump_if(&mut self, e: &Expr) -> Result<Vec<usize>> {
        match &e.kind {
            ExprKind::Binary(BinOp::Or, a, b) => {
                let mut jumps = self.jump_if(a)?;
                jumps.extend(self.jump_if(b)?);
                Ok(jumps)
            }
            ExprKind::Unary(UnOp::Not, a) => self.jump_unless(a),
            ExprKind::Binary(op, ..) if *op == BinOp::And || op.is_comparison() => {
                let skip = self.jump_unless(e)?;
                let hit = self.emit(Op::Jump { to: 0 });
                self.patch_here(skip)?;
                Ok(vec![hit])
            }
            _ => {
                let mark = self.f().next;
                let c = self.operand(e, None)?;
                self.line = e.pos.line;
                self.f().next = mark;
                Ok(vec![self.emit(Op::JTrue { c, to: 0 })])
            }
        }
    }

    // ---- expressions -------------------------------------------------

    fn constant(&mut self, v: Value) -> u32 {
        let f = self.f();
        let next = f.consts.len() as u32;
        let found = match &v {
            Value::Num(n) => *f.numbers.entry(n.to_bits()).or_insert(next),
            Value::Str(s) => *f.strings.entry(s.as_str().into()).or_insert(next),
            _ => next,
        };
        if found == next {
            f.consts.push(v);
        }
        found
    }

    fn field_site(&mut self, name: &str) -> Result<u16> {
        self.f().fields.push(FieldSite { name: name.into(), seen: Default::default(), slot: Default::default() });
        index(self.f().fields.len(), self.line)
    }

    /// Lands the jump of an `x?` receiver, with missing as the answer.
    fn or_missing(&mut self, receiver: &Expr, d: Reg) -> Result<()> {
        if !matches!(receiver.kind, ExprKind::Maybe(_)) {
            return Ok(());
        }
        let missed = self.chain.pop().expect("an x? leaves a jump behind");
        let done = self.emit(Op::Jump { to: 0 });
        self.patch_here(vec![missed])?;
        let k = self.constant(Value::Missing);
        self.emit(Op::Const { d, k });
        self.patch_here(vec![done])
    }

    /// The register an expression's value is in: the variable's own when it
    /// is a plain local, and otherwise `scratch` or a new temporary.
    fn operand(&mut self, e: &Expr, scratch: Option<Reg>) -> Result<Reg> {
        if let ExprKind::Name(name) = &e.kind {
            if let Some(Place::Local { reg, id }) = self.find(self.fns.len() - 1, name)? {
                if !self.boxed(id) {
                    return Ok(reg);
                }
            }
        }
        let d = match scratch {
            Some(d) => d,
            None => self.alloc(1)?,
        };
        self.to(e, d)?;
        Ok(d)
    }

    fn name(&mut self, name: &str, d: Reg) -> Result<()> {
        let op = match self.place(name)? {
            Place::Local { reg, id } if self.boxed(id) => Op::GetCell { d, c: reg },
            Place::Local { reg, .. } => Op::Move { d, s: reg },
            Place::Captured { at, id } if self.boxed(id) => Op::GetCapCell { d, i: at },
            Place::Captured { at, .. } => Op::GetCap { d, i: at },
            Place::Me => Op::Me { d },
            Place::Global(g) => Op::GetGlobal { d, g },
            Place::Outer(g) => self.outer_global(g, d)?,
        };
        self.emit(op);
        Ok(())
    }

    /// Compiles an expression into `d`, which nothing else reads until this
    /// is done.
    fn to(&mut self, e: &Expr, d: Reg) -> Result<()> {
        let mark = self.f().next;
        self.line = e.pos.line;
        self.expr(e, d)?;
        self.f().next = mark;
        Ok(())
    }

    fn expr(&mut self, e: &Expr, d: Reg) -> Result<()> {
        let line = e.pos.line;
        match &e.kind {
            ExprKind::Num(_) | ExprKind::Dur(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Missing => {
                let v = konst(e).unwrap_or(Value::Missing);
                let k = self.constant(v);
                self.emit(Op::Const { d, k });
            }
            ExprKind::Hole => {
                self.emit(Op::Hole);
            }
            ExprKind::Name(name) => self.name(name, d)?,
            ExprKind::FString(parts) => {
                let s = self.window(d, parts.len())?;
                for (i, part) in parts.iter().enumerate() {
                    let at = s + i as u16;
                    match part {
                        FPart::Text(t) => {
                            let k = self.constant(Value::str(t.as_str()));
                            self.emit(Op::Const { d: at, k });
                        }
                        FPart::Expr(e) => self.to(e, at)?,
                    }
                }
                self.line = line;
                self.emit(Op::Text { d, s, n: parts.len() as u16 });
            }
            ExprKind::Fn(f) => {
                let proto = self.function("fn", &f.params, &f.body, None)?;
                self.close_over(proto, d)?;
            }
            ExprKind::List(items) => {
                let (s, n) = self.run(items, d)?;
                self.line = line;
                self.emit(Op::List { d, s, n });
            }
            ExprKind::Tuple(items) => {
                let (s, n) = self.run(items, d)?;
                self.line = line;
                self.emit(Op::Tuple { d, s, n });
            }
            ExprKind::Record(items) => match self.checked.built.get(&e.id) {
                None => self.record(items, &[], d, line)?,
                Some(Built::Filled(fields)) => self.record(items, fields, d, line)?,
                Some(made @ (Built::Map | Built::Joint)) => {
                    let s = self.window(d, 2)?;
                    let maker = match made {
                        Built::Joint => Value::Builtin(&builtins::JOINT),
                        _ => builtins::value("Map").expect("Map is a builtin"),
                    };
                    let k = self.constant(maker);
                    self.emit(Op::Const { d: s, k });
                    self.record(items, &[], s + 1, line)?;
                    self.emit(Op::Call { s, n: 1 });
                    if s != d {
                        self.emit(Op::Take { d, s });
                    }
                }
            },
            ExprKind::Unary(op, a) => {
                if let Some(v) = konst(e) {
                    let k = self.constant(v);
                    self.emit(Op::Const { d, k });
                    return Ok(());
                }
                let a = self.operand(a, Some(d))?;
                self.line = line;
                self.emit(match op {
                    UnOp::Neg => Op::Neg { d, a },
                    UnOp::Not => Op::Not { d, a },
                    UnOp::BitNot => Op::BitNot { d, a },
                });
            }
            ExprKind::Binary(op, a, b) => self.binary(*op, a, b, d, line)?,
            ExprKind::Near { left, right, within } => {
                let s = self.near(left, right, within.as_deref())?;
                self.line = line;
                self.emit(Op::Near { d, s });
            }
            ExprKind::Call(callee, args) => self.call(e, callee, args, d)?,
            ExprKind::Method(obj, name, args) => {
                self.method(e, obj, name, args, d)?;
                self.or_missing(obj, d)?;
            }
            ExprKind::Maybe(x) => {
                self.to(x, d)?;
                let jump = self.emit(Op::JMissing { s: d, to: 0 });
                self.chain.push(jump);
            }
            ExprKind::Attr(obj, name) => {
                let s = self.operand(obj, Some(d))?;
                let i = self.field_site(name)?;
                self.line = line;
                self.emit(Op::Field { d, s, i });
                self.or_missing(obj, d)?;
            }
            ExprKind::Index(obj, key) => {
                if let ExprKind::Attr(owner, name) = &obj.kind {
                    let a = self.window(d, 2)?;
                    self.to(owner, a)?;
                    self.to(key, a + 1)?;
                    let i = self.field_site(name)?;
                    self.line = line;
                    self.emit(Op::FieldAt { d, a, i });
                    return Ok(());
                }
                let a = self.operand(obj, Some(d))?;
                let b = self.operand(key, None)?;
                self.line = line;
                self.emit(Op::Index { d, a, b });
            }
            ExprKind::Slice(obj, start, stop) => {
                let s = self.window(d, 3)?;
                self.to(obj, s)?;
                self.bound(start.as_deref(), s + 1)?;
                self.bound(stop.as_deref(), s + 2)?;
                self.line = line;
                self.emit(Op::Slice { d, s });
            }
            ExprKind::Pick(obj, x, y) => {
                let s = self.window(d, 5)?;
                self.to(obj, s)?;
                let mut spans = 0;
                for (bit, axis, at) in [(1, x, s + 1), (2, y, s + 3)] {
                    match &**axis {
                        Axis::At(e) => self.to(e, at)?,
                        Axis::Span(a, b) => {
                            spans |= bit;
                            self.bound(a.as_ref(), at)?;
                            self.bound(b.as_ref(), at + 1)?;
                        }
                    }
                }
                self.line = line;
                self.emit(Op::Pick { d, s, spans });
            }
            ExprKind::As { expr, ty, optional } => {
                if *optional {
                    self.judged = self.asks_for(e, expr);
                }
                let s = self.operand(expr, Some(d))?;
                self.line = line;
                let i = self.cast_site(e, ty, expr, *optional)?;
                self.emit(Op::Cast { d, s, i });
            }
            ExprKind::If { cond, then, other } => {
                let skip = self.jump_unless(cond)?;
                self.to(then, d)?;
                let end = self.emit(Op::Jump { to: 0 });
                self.patch_here(skip)?;
                self.to(other, d)?;
                self.patch_here(vec![end])?;
            }
            ExprKind::Match(subject, arms) => self.match_(subject, arms, d, line)?,
            ExprKind::Provide(layers, body) => {
                for layer in layers {
                    let s = self.alloc(1)?;
                    self.to(layer, s)?;
                    self.line = layer.pos.line;
                    self.emit(Op::Provide { s });
                    self.f().provides += 1;
                }
                self.open();
                self.valued(body, d)?;
                self.close();
                let n = layers.len() as u16;
                self.f().provides -= n;
                self.emit(Op::Unprovide { n });
            }
        }
        Ok(())
    }

    /// A run of `n` registers that starts at `d` when `d` is the last one in
    /// use, which saves moving the result there.
    fn window(&mut self, d: Reg, n: usize) -> Result<Reg> {
        let Ok(n) = u16::try_from(n) else { return self.fail("there are too many values here") };
        if d + 1 == self.f().next && n > 0 {
            self.alloc(n - 1)?;
            return Ok(d);
        }
        self.alloc(n)
    }

    fn run(&mut self, items: &[Expr], d: Reg) -> Result<(Reg, u16)> {
        let s = self.window(d, items.len())?;
        for (i, item) in items.iter().enumerate() {
            self.to(item, s + i as u16)?;
        }
        Ok((s, items.len() as u16))
    }

    fn bound(&mut self, e: Option<&Expr>, d: Reg) -> Result<()> {
        match e {
            Some(e) => self.to(e, d),
            None => {
                let k = self.constant(Value::Nil);
                self.emit(Op::Const { d, k });
                Ok(())
            }
        }
    }

    fn near(&mut self, left: &Expr, right: &Expr, within: Option<&Expr>) -> Result<Reg> {
        let s = self.alloc(3)?;
        self.to(left, s)?;
        self.to(right, s + 1)?;
        self.bound(within, s + 2)?;
        Ok(s)
    }

    fn record(&mut self, items: &[RecordItem], filled: &[(Name, Lit)], d: Reg, line: u32) -> Result<()> {
        let s = self.window(d, items.len() + filled.len())?;
        let mut names: Vec<Item> = vec![];
        for (i, item) in items.iter().enumerate() {
            let (name, value) = match item {
                RecordItem::Field(name, value) => (Item::Field(name.as_str().into()), value),
                RecordItem::Spread(value) => (Item::Spread(self.fields_of(self.checked.types.get(&value.id))), value),
            };
            self.to(value, s + i as u16)?;
            names.push(name);
        }
        for (i, (name, value)) in filled.iter().enumerate() {
            let k = self.constant(lit(value));
            self.emit(Op::Const { d: s + (items.len() + i) as u16, k });
            names.push(Item::Field(name.clone()));
        }
        self.line = line;
        let name = |item: &Item| if let Item::Field(name) = item { Some(name.clone()) } else { None };
        let plain: Option<Vec<Rc<str>>> = names.iter().map(name).collect();
        match plain.filter(|p| p.iter().collect::<HashSet<_>>().len() == p.len()) {
            Some(plain) => {
                self.f().shapes.push(Shape::new(&plain));
                let i = index(self.f().shapes.len(), line)?;
                self.emit(Op::Record { d, s, i });
            }
            None => {
                self.f().spreads.push(names);
                let i = index(self.f().spreads.len(), line)?;
                self.emit(Op::Spread { d, s, i });
            }
        }
        Ok(())
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, d: Reg, line: u32) -> Result<()> {
        match op {
            BinOp::Coalesce => {
                self.to(l, d)?;
                let have = self.emit(Op::JPresent { s: d, to: 0 });
                self.to(r, d)?;
                return self.patch_here(vec![have]);
            }
            BinOp::And | BinOp::Or => {
                let and = op == BinOp::And;
                self.to(l, d)?;
                self.line = line;
                let end = self.emit(if and { Op::JSettled { d, to: 0 } } else { Op::JSettledOr { d, to: 0 } });
                let b = self.alloc(1)?;
                self.to(r, b)?;
                self.line = line;
                self.emit(Op::Both { and, d, a: d, b });
                return self.patch_here(vec![end]);
            }
            _ => {}
        }
        let a = self.operand(l, Some(d))?;
        if let Some(k) = konst(r)
            .filter(|v| matches!(v, Value::Num(_)))
            .filter(|_| matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem))
            .map(|v| self.constant(v))
            .and_then(|k| u16::try_from(k).ok())
        {
            self.line = line;
            self.emit(match op {
                BinOp::Add => Op::AddK { d, a, k },
                BinOp::Sub => Op::SubK { d, a, k },
                BinOp::Mul => Op::MulK { d, a, k },
                BinOp::Div => Op::DivK { d, a, k },
                _ => Op::RemK { d, a, k },
            });
            return Ok(());
        }
        let b = self.operand(r, if a == d { None } else { Some(d) })?;
        self.line = line;
        self.emit(match op {
            BinOp::Add => Op::Add { d, a, b },
            BinOp::Sub => Op::Sub { d, a, b },
            BinOp::Mul => Op::Mul { d, a, b },
            BinOp::Div => Op::Div { d, a, b },
            BinOp::Rem => Op::Rem { d, a, b },
            op => Op::Bin { op, d, a, b },
        });
        Ok(())
    }

    /// The `ask` for a type directly under an `as` to the same type. Its
    /// answer has to arrive as it was given, or the issues would stop the
    /// program before anybody could bind them.
    fn asks_for(&self, cast: &Expr, inner: &Expr) -> Option<NodeId> {
        let ExprKind::Method(_, name, _) = &inner.kind else { return None };
        let targets = &self.checked.targets;
        (name == "ask" && targets.get(&inner.id)? == targets.get(&cast.id)?).then_some(inner.id)
    }

    fn cast_site(&mut self, e: &Expr, ty: &TypeExpr, expr: &Expr, optional: bool) -> Result<u16> {
        let ty: (Ty, String) = match self.checked.targets.get(&e.id) {
            Some(t) => (t.clone(), show(ty)),
            None => (self.types.resolve(ty).map_err(|err| err.at(e.pos.line))?, show(ty)),
        };
        self.f().casts.push(CastSite { ty: ty.0, shown: ty.1, source: shorten(expr), optional });
        index(self.f().casts.len(), self.line)
    }

    fn arguments(&mut self, args: &[Expr], at: Reg) -> Result<()> {
        args.iter().enumerate().try_for_each(|(i, a)| self.to(a, at + i as u16))
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &Args, d: Reg) -> Result<()> {
        let count = args.positional.len() + args.named.len();
        let Ok(n) = u8::try_from(count) else { return self.fail("a call takes at most 255 arguments") };
        let row = self.row_wanted(e, args);
        let s = self.window(d, count + 1 + usize::from(row.is_some()))?;
        let global = match &callee.kind {
            _ if row.is_some() => None,
            ExprKind::Name(name) if args.named.is_empty() && args.piped == Pipe::None => match self.place(name)? {
                Place::Global(g) => Some(g),
                _ => None,
            },
            _ => None,
        };
        if global.is_none() {
            self.to(callee, s)?;
        }
        self.arguments(&args.positional, s + 1)?;
        self.line = e.pos.line;
        if let Some(row) = row {
            let k = self.constant(row);
            self.emit(Op::Const { d: s + 2, k });
            self.emit(Op::Call { s, n: 2 });
            if s != d {
                self.emit(Op::Take { d, s });
            }
            return Ok(());
        }
        match global {
            Some(g) => {
                self.emit(Op::CallGlobal { n, s, g });
            }
            None if args.named.is_empty() && args.piped == Pipe::None => {
                self.emit(Op::Call { s, n });
            }
            None => {
                let i = self.named(args, s + 1, 0)?;
                self.line = e.pos.line;
                self.emit(Op::CallNamed { s, i });
            }
        }
        if s != d {
            self.emit(Op::Take { d, s });
        }
        Ok(())
    }

    /// A row with the fields that `Table(rows)` is to keep. The rows may have
    /// more than their type says, and not all of them the same.
    fn row_wanted(&self, e: &Expr, args: &Args) -> Option<Value> {
        let table = matches!(self.checked.calls.get(&e.id), Some(Callee::Builtin("Table")));
        let ([_], true) = (&args.positional[..], table && args.named.is_empty()) else { return None };
        let Type::Table(row) = &*open(self.checked.types.get(&e.id)?) else { return None };
        let shape = self.fields_of(Some(row))?;
        Some(Value::record(&shape, vec![Value::Nil; shape.names.len()]))
    }

    /// The fields a record type lists, or None for a type that is not known to
    /// be one.
    fn fields_of(&self, t: Option<&Ty>) -> Option<Rc<Shape>> {
        let Type::Record(r) = &*widen(t?) else { return None };
        Some(Shape::new(&r.fields.iter().map(|f| &*f.name).collect::<Vec<&str>>()))
    }

    /// The named arguments, in the registers after the positional ones.
    fn named(&mut self, args: &Args, at: Reg, method: u16) -> Result<u16> {
        let positional = args.positional.len();
        for (i, (_, value)) in args.named.iter().enumerate() {
            self.to(value, at + (positional + i) as u16)?;
        }
        self.f().calls.push(CallSite {
            positional,
            names: args.named.iter().map(|(n, _)| n.as_str().into()).collect(),
            name: method,
            piped: args.piped != Pipe::None,
        });
        index(self.f().calls.len(), self.line)
    }

    fn method(&mut self, e: &Expr, obj: &Expr, name: &str, args: &Args, d: Reg) -> Result<()> {
        if let Some(Callee::Function { module, name }) = self.checked.calls.get(&e.id) {
            let own = || self.outer.as_ref().map_or(&self.globals, |(g, _)| g).clone();
            let globals = if module.is_empty() { Some(own()) } else { self.linker.loaded(module) };
            let Some(globals) = globals else { return self.fail(format!("the module behind '{name}' is not loaded")) };
            let slot = globals.declare(name);
            self.f().module_fns.push((globals, slot));
            let i = index(self.f().module_fns.len(), self.line)?;
            let s = self.window(d, args.positional.len() + args.named.len() + 2)?;
            self.emit(Op::ModuleFn { d: s, i });
            self.to(obj, s + 1)?;
            self.arguments(&args.positional, s + 2)?;
            // The receiver counts as the first argument.
            let i = self.named(args, s + 2, 0)?;
            self.f().calls[i as usize].positional += 1;
            self.line = e.pos.line;
            self.emit(Op::CallNamed { s, i });
            if s != d {
                self.emit(Op::Take { d, s });
            }
            return Ok(());
        }
        let count = args.positional.len() + args.named.len();
        let Ok(n) = u8::try_from(count) else { return self.fail("a call takes at most 255 arguments") };
        let Some(id) = sym::id(name) else { return self.fail("this program uses too many method names") };
        let s = self.window(d, count + 1)?;
        self.to(obj, s)?;
        if name == "ask" && self.checked.targets.contains_key(&e.id) {
            // The argument names a type, which is not a value.
            let ty = self.checked.targets[&e.id].clone();
            let loose = matches!(args.positional.first(), Some(Expr { kind: ExprKind::Record(_), .. }));
            let k = self.constant(Value::object(Wanted { ty, loose, raw: self.judged == Some(e.id) }));
            self.emit(Op::Const { d: s + 1, k });
        } else {
            self.arguments(&args.positional, s + 1)?;
        }
        if args.named.is_empty() && args.piped == Pipe::None {
            self.line = e.pos.line;
            self.emit(Op::Method { s, name: id, n });
        } else {
            let i = self.named(args, s + 1, id)?;
            self.line = e.pos.line;
            self.emit(Op::MethodNamed { s, i });
        }
        if s != d {
            self.emit(Op::Take { d, s });
        }
        Ok(())
    }

    fn match_(&mut self, subject: &Expr, arms: &[Arm], d: Reg, line: u32) -> Result<()> {
        let s = self.operand(subject, None)?;
        let mut ends = vec![];
        for arm in arms {
            self.line = arm.pos.line;
            self.open();
            let slots = self.slots(&arm.pattern)?;
            let mut miss = vec![];
            self.fits(&arm.pattern, s, &slots, &mut miss)?;
            if let Some(guard) = &arm.guard {
                miss.extend(self.jump_unless(guard)?);
            }
            match &arm.body {
                ArmBody::Expr(e) => self.to(e, d)?,
                ArmBody::Block(b) => self.valued(b, d)?,
            }
            self.close();
            let end = self.emit(Op::Jump { to: 0 });
            ends.push(end);
            self.patch_here(miss)?;
        }
        self.line = line;
        self.emit(Op::NoArm { s });
        self.patch_here(ends)
    }
}

type Param_ = monty_syntax::ast::Param;

/// The place of the item just added to a side table.
fn index(len: usize, line: u32) -> Result<u16> {
    u16::try_from(len - 1).map_err(|_| Error::new("this function is too long", line))
}

fn is_declaration(kind: &StmtKind) -> bool {
    matches!(
        kind,
        StmtKind::Fn(_)
            | StmtKind::NativeFn(_)
            | StmtKind::NativeType { .. }
            | StmtKind::Foreign { .. }
            | StmtKind::Service(_)
            | StmtKind::Layer(_)
            | StmtKind::Module { .. }
    )
}

pub fn lit(l: &Lit) -> Value {
    match l {
        Lit::Num(n) => Value::Num(*n),
        Lit::Str(s) => Value::str(s.as_str()),
        Lit::Bool(b) => Value::Bool(*b),
        Lit::Dur(s) => Value::Dur(*s),
    }
}

/// The value of a literal, including a number with a minus in front.
fn konst(e: &Expr) -> Option<Value> {
    Some(match &e.kind {
        ExprKind::Num(n) => Value::Num(*n),
        ExprKind::Dur(s) => Value::Dur(*s),
        ExprKind::Str(s) => Value::str(s.as_str()),
        ExprKind::Bool(b) => Value::Bool(*b),
        ExprKind::Missing => Value::Missing,
        ExprKind::Unary(UnOp::Neg, a) => match a.kind {
            ExprKind::Num(n) => Value::Num(-n),
            _ => return None,
        },
        _ => return None,
    })
}

fn source(e: &Expr) -> String {
    monty_check::print::expr(e)
}

fn shorten(e: &Expr) -> String {
    let text = source(e);
    if text.chars().count() > 40 {
        return text.chars().take(37).collect::<String>() + "...";
    }
    text
}
