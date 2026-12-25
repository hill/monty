//! Random programs, run by the machine and by a small interpreter written
//! here, which has to agree about every value the program logs.
//!
//! Each program is spelled four ways: with its names as globals, as registers
//! of a function, as cells a closure shares, and with its numbers read from
//! variables. `MONTY_FUZZ=100000 cargo test -p monty-vm --test fuzz` runs
//! longer, and `MONTY_FUZZ_SEED` starts somewhere else.

use monty_vm::{Program, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

// ── the language ───────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ty {
    Num,
    Bool,
    List,
    Opt,
    Rec,
    Fun,
}

#[derive(Debug)]
enum E {
    Num(f64),
    Bool(bool),
    Var(String),
    Missing,
    Bin(&'static str, Box<E>, Box<E>),
    Neg(Box<E>),
    Not(Box<E>),
    If(Box<E>, Box<E>, Box<E>),
    /// `match e { k => a  n if n > g => b(n)  _ => c }`
    Match(Box<E>, f64, Box<E>, String, f64, Box<E>, Box<E>),
    /// `match o { missing => a  v => b }`
    Opened(Box<E>, Box<E>, String, Box<E>),
    /// `match e { _ => { body value } }`
    Do(Vec<S>, Box<E>),
    List(Vec<E>),
    Index(Box<E>, Box<E>),
    Slice(Box<E>, i32, i32),
    First(Box<E>),
    Len(Box<E>),
    Has(Box<E>, Box<E>),
    Map(Box<E>, String, Box<E>),
    Filter(Box<E>, String, Box<E>),
    Rec(Box<E>, Box<E>),
    With(Box<E>, Box<E>),
    A(Box<E>),
    Xs(Box<E>),
    MaybeA(String),
    Call(String, Vec<E>),
    Lambda(String, Vec<S>, Box<E>),
    Serve(Option<Box<E>>),
    /// `provide L(e) { body value }`
    Provide(Box<E>, Vec<S>, Box<E>),
}

#[derive(Debug)]
enum S {
    Let(String, Ty, E),
    /// `let [a, ...b] = xs` or `let {a, xs: b} = r`
    Unpack(bool, String, String, E),
    Set(String, E),
    SetIndex(String, E, E),
    SetA(String, E),
    SetXs(String, E),
    SetInner(String, E, E),
    Push(E, E),
    Log(E),
    If(E, Vec<S>, Vec<S>),
    Range(String, Vec<E>, Vec<S>),
    Each(String, E, Vec<S>),
    Gen(String, String, E, Vec<S>),
    While(String, i32, Vec<S>),
    Provide(E, Vec<S>),
    Break,
    Continue,
    Return(E),
    Fails(Vec<S>),
}

struct Func {
    name: String,
    params: Vec<(String, Ty)>,
    body: Vec<S>,
    value: E,
}

struct Prog {
    funcs: Vec<Func>,
    body: Vec<S>,
}

// ── the generator ──────────────────────────────────────────────────────

struct Gen {
    state: u64,
    scopes: Vec<Vec<(String, Ty)>>,
    funcs: Vec<(String, Vec<Ty>)>,
    loops: u32,
    /// Whether a return is allowed here, and gives a number.
    returns: bool,
    names: u32,
    /// How many more expressions this program may hold.
    budget: u32,
}

const NAMES: &[&str] = &["a", "b", "c", "d", "n", "to", "layer"];

impl Gen {
    fn below(&mut self, n: usize) -> usize {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    /// A name to bind: often one an outer scope has, so that it shadows.
    fn fresh(&mut self) -> String {
        let name = NAMES[self.below(NAMES.len())];
        let taken = self.scopes.last().is_some_and(|s| s.iter().any(|(n, _)| n == name));
        if taken || self.one_in(3) {
            self.names += 1;
            return format!("v{}", self.names);
        }
        name.into()
    }

    fn bind(&mut self, name: &str, ty: Ty) {
        self.scopes.last_mut().unwrap().push((name.into(), ty));
    }

    fn var(&mut self, ty: Ty) -> Option<String> {
        let mut seen: Vec<&str> = Vec::new();
        let mut found = Vec::new();
        for (name, t) in self.scopes.iter().rev().flat_map(|s| s.iter().rev()) {
            if !seen.contains(&name.as_str()) {
                seen.push(name);
                if *t == ty {
                    found.push(name.clone());
                }
            }
        }
        (!found.is_empty()).then(|| found[self.below(found.len())].clone())
    }

    fn scoped<T>(&mut self, bound: &[(&str, Ty)], inner: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(bound.iter().map(|(n, t)| (n.to_string(), *t)).collect());
        let out = inner(self);
        self.scopes.pop();
        out
    }

    fn sub(&mut self, ty: Ty, f: u32) -> Box<E> {
        Box::new(self.expr(ty, f))
    }

    fn body(&mut self, f: u32, most: usize) -> Vec<S> {
        let n = self.below(most + 1);
        (0..n).filter_map(|_| self.stmt(f)).collect()
    }

    fn block(&mut self, bound: &[(&str, Ty)], f: u32) -> Vec<S> {
        self.scoped(bound, |g| g.body(f, 4))
    }

    /// Statements and then a value, sharing one scope.
    fn valued(&mut self, bound: &[(&str, Ty)], ty: Ty, f: u32) -> (Vec<S>, Box<E>) {
        self.scoped(bound, |g| (g.body(f, 2), g.sub(ty, f)))
    }

    /// Inside a closure, where the loop and the function outside are out of
    /// reach.
    fn apart<T>(&mut self, returns: bool, inner: impl FnOnce(&mut Self) -> T) -> T {
        let held = (std::mem::take(&mut self.loops), std::mem::replace(&mut self.returns, returns));
        let out = inner(self);
        (self.loops, self.returns) = held;
        out
    }

    fn expr(&mut self, ty: Ty, fuel: u32) -> E {
        self.budget = self.budget.saturating_sub(1);
        let f = if self.budget == 0 { 0 } else { fuel.saturating_sub(1) };
        if self.one_in(3) || f == 0 {
            if let Some(v) = self.var(ty) {
                return E::Var(v);
            }
        }
        if fuel == 0 || self.budget == 0 {
            return match ty {
                Ty::Num => E::Num(self.below(7) as f64),
                Ty::Bool => E::Bool(self.one_in(2)),
                Ty::List => E::List(vec![E::Num(1.0), E::Num(self.below(5) as f64)]),
                Ty::Opt => E::Missing,
                Ty::Rec => E::Rec(Box::new(E::Num(2.0)), Box::new(E::List(vec![E::Num(3.0)]))),
                Ty::Fun => E::Lambda("p".into(), vec![], Box::new(E::Var("p".into()))),
            };
        }
        if ty != Ty::Fun && ty != Ty::Opt && self.one_in(6) {
            return match self.below(4) {
                0 => E::If(self.sub(Ty::Bool, f), self.sub(ty, f), self.sub(ty, f)),
                1 => {
                    let n = self.fresh();
                    let (at, over) = (self.below(4) as f64, self.below(5) as f64);
                    let subject = self.sub(Ty::Num, f);
                    let first = self.sub(ty, f);
                    let second = self.scoped(&[(&n, Ty::Num)], |g| g.sub(ty, f));
                    E::Match(subject, at, first, n, over, second, self.sub(ty, f))
                }
                2 => {
                    let (body, value) = self.valued(&[], ty, f);
                    E::Do(body, value)
                }
                _ => {
                    let with = self.sub(Ty::Num, f);
                    let (body, value) = self.valued(&[], ty, f);
                    E::Provide(with, body, value)
                }
            };
        }
        match ty {
            Ty::Num => match self.below(22) {
                0..=6 => {
                    let op = ["+", "-", "*", "/", "%", "+", "-"][self.below(7)];
                    let left = self.sub(ty, f);
                    let whole = matches!(op, "/" | "%") && !self.one_in(4);
                    E::Bin(op, left, if whole { Box::new(E::Num(2.0)) } else { self.sub(ty, f) })
                }
                7 => E::Neg(self.sub(ty, f)),
                8 => E::Bin("??", self.sub(Ty::Opt, f), self.sub(ty, f)),
                9 => {
                    let n = self.fresh();
                    let o = self.sub(Ty::Opt, f);
                    let none = self.sub(ty, f);
                    let some = self.scoped(&[(&n, Ty::Num)], |g| g.sub(ty, f));
                    E::Opened(o, none, n, some)
                }
                10 | 11 => E::Index(self.sub(Ty::List, f), Box::new(self.place())),
                12 => E::Len(self.sub(Ty::List, f)),
                13 => E::A(self.sub(Ty::Rec, f)),
                14 | 15 if !self.funcs.is_empty() => {
                    let i = self.below(self.funcs.len());
                    let (name, params) = self.funcs[i].clone();
                    E::Call(name, params.iter().map(|t| self.expr(*t, f)).collect())
                }
                16 | 17 => match self.var(Ty::Fun) {
                    Some(name) => E::Call(name, vec![self.expr(Ty::Num, f)]),
                    None => E::Num(9.0),
                },
                18 => E::Serve(None),
                19 => E::Serve(Some(self.sub(ty, f))),
                _ => E::Num([0.0, 1.0, 2.0, 3.0, 0.5, 100.0][self.below(6)]),
            },
            Ty::Bool => match self.below(8) {
                0..=3 => {
                    let op = ["<", "<=", ">", ">=", "==", "!="][self.below(6)];
                    E::Bin(op, self.sub(Ty::Num, f), self.sub(Ty::Num, f))
                }
                4 => E::Not(self.sub(ty, f)),
                5 => E::Bin(if self.one_in(2) { "and" } else { "or" }, self.sub(ty, f), self.sub(ty, f)),
                6 => E::Has(self.sub(Ty::List, f), self.sub(Ty::Num, f)),
                _ => E::Bin("==", self.sub(Ty::List, f), self.sub(Ty::List, f)),
            },
            Ty::List => match self.below(8) {
                0 | 1 => E::List((0..=self.below(3)).map(|_| self.expr(Ty::Num, f)).collect()),
                2 => E::Bin("+", self.sub(ty, f), self.sub(ty, f)),
                3 => E::Slice(self.sub(ty, f), self.below(5) as i32 - 2, self.below(6) as i32 - 2),
                4 | 5 => {
                    let n = self.fresh();
                    let from = self.sub(ty, f);
                    let map = self.one_in(2);
                    let each = self.apart(false, |g| {
                        g.scoped(&[(&n, Ty::Num)], |g| g.sub(if map { Ty::Num } else { Ty::Bool }, f))
                    });
                    if map { E::Map(from, n, each) } else { E::Filter(from, n, each) }
                }
                _ => E::Xs(self.sub(Ty::Rec, f)),
            },
            Ty::Opt => match self.below(4) {
                0 => E::Missing,
                1 => self.var(Ty::Rec).map_or(E::Missing, E::MaybeA),
                _ => E::First(self.sub(Ty::List, f)),
            },
            Ty::Rec => match self.below(3) {
                0 => E::With(self.sub(ty, f), self.sub(Ty::Num, f)),
                _ => E::Rec(self.sub(Ty::Num, f), self.sub(Ty::List, f)),
            },
            // One that outlives the layer it was made under, and asks for it.
            Ty::Fun if self.one_in(2) => {
                let with = self.sub(Ty::Num, f);
                let p = self.fresh();
                let (body, value) = self.apart(true, |g| g.valued(&[(&p, Ty::Num)], Ty::Num, f));
                let asks = E::Bin("+", value, Box::new(E::Serve(Some(Box::new(E::Num(1.0))))));
                E::Provide(with, vec![], Box::new(E::Lambda(p, body, Box::new(asks))))
            }
            Ty::Fun => {
                let p = self.fresh();
                let (body, value) = self.apart(true, |g| g.valued(&[(&p, Ty::Num)], Ty::Num, f));
                E::Lambda(p, body, value)
            }
        }
    }

    /// An index, usually one that every list with anything in it has.
    fn place(&mut self) -> E {
        match self.below(6) {
            0 => self.expr(Ty::Num, 1),
            1 | 2 => E::Neg(Box::new(E::Num(1.0))),
            _ => E::Num(0.0),
        }
    }

    fn any(&mut self) -> Ty {
        [Ty::Num, Ty::Num, Ty::Bool, Ty::List, Ty::List, Ty::Opt, Ty::Rec, Ty::Fun][self.below(8)]
    }

    fn stmt(&mut self, fuel: u32) -> Option<S> {
        let f = fuel.saturating_sub(1);
        if fuel == 0 || self.budget == 0 {
            return Some(S::Log(self.expr(Ty::Num, 0)));
        }
        Some(match self.below(27) {
            0..=4 => {
                let ty = self.any();
                let value = self.expr(ty, f);
                let name = self.fresh();
                self.bind(&name, ty);
                S::Let(name, ty, value)
            }
            5 => {
                let list = self.one_in(2);
                let value = self.expr(if list { Ty::List } else { Ty::Rec }, f);
                let first = self.fresh();
                self.bind(&first, Ty::Num);
                let second = self.fresh();
                self.bind(&second, Ty::List);
                S::Unpack(list, first, second, value)
            }
            6..=8 => {
                let ty = [Ty::Num, Ty::Num, Ty::Bool, Ty::List, Ty::Opt, Ty::Rec][self.below(6)];
                let name = self.var(ty)?;
                S::Set(name, self.expr(ty, f))
            }
            9 | 10 => {
                let name = self.var(Ty::List)?;
                S::SetIndex(name, self.place(), self.expr(Ty::Num, f))
            }
            11 => {
                let name = self.var(Ty::Rec)?;
                match self.below(3) {
                    0 => S::SetA(name, self.expr(Ty::Num, f)),
                    1 => S::SetXs(name, self.expr(Ty::List, f)),
                    _ => S::SetInner(name, self.place(), self.expr(Ty::Num, f)),
                }
            }
            12 => S::Push(self.expr(Ty::List, 1), self.expr(Ty::Num, f)),
            13..=16 => {
                let ty = [Ty::Num, Ty::List, Ty::Bool][self.below(3)];
                S::Log(self.expr(ty, f))
            }
            17 | 18 => S::If(self.expr(Ty::Bool, f), self.block(&[], f), self.block(&[], f)),
            19 | 20 => {
                let kind = self.below(3);
                let over = match kind {
                    0 => (0..=self.below(2)).map(|_| E::Num(self.below(5) as f64)).collect(),
                    1 => vec![self.expr(Ty::List, f)],
                    _ => vec![E::Num(self.below(5) as f64)],
                };
                let name = self.fresh();
                self.loops += 1;
                let body = self.block(&[(&name, Ty::Num)], f);
                self.loops -= 1;
                let mut over = over;
                match kind {
                    0 => S::Range(name, over, body),
                    1 => S::Each(name, over.remove(0), body),
                    _ => S::Gen("steps".into(), name, over.remove(0), body),
                }
            }
            21 => {
                self.names += 1;
                let count = format!("w{}", self.names);
                self.loops += 1;
                let body = self.block(&[], f);
                self.loops -= 1;
                S::While(count, self.below(4) as i32, body)
            }
            22 => S::Provide(self.expr(Ty::Num, f), self.block(&[], f)),
            23 if self.loops > 0 => S::If(self.expr(Ty::Bool, f), vec![S::Break], vec![]),
            24 if self.loops > 0 => S::If(self.expr(Ty::Bool, f), vec![S::Continue], vec![]),
            25 if self.returns => S::If(self.expr(Ty::Bool, f), vec![S::Return(self.expr(Ty::Num, f))], vec![]),
            26 => {
                let held = std::mem::take(&mut self.loops);
                let returns = std::mem::take(&mut self.returns);
                let body = self.block(&[], f);
                self.loops = held;
                self.returns = returns;
                S::Fails(body)
            }
            _ => S::Log(self.expr(Ty::Num, f)),
        })
    }

    fn program(seed: u64) -> Prog {
        let mut g = Gen {
            state: seed,
            scopes: vec![vec![]],
            funcs: vec![],
            loops: 0,
            returns: true,
            names: 0,
            budget: 60,
        };
        let mut funcs = Vec::new();
        for i in 0..2 {
            let params: Vec<(String, Ty)> =
                vec![("a".into(), Ty::Num), ("b".into(), [Ty::List, Ty::Rec, Ty::Fun][g.below(3)])];
            g.scopes = vec![params.clone()];
            g.budget = 60;
            let body = g.body(4, 4);
            let value = g.expr(Ty::Num, 2);
            let name = format!("f{i}");
            g.funcs.push((name.clone(), params.iter().map(|p| p.1).collect()));
            funcs.push(Func { name, params, body, value });
        }
        g.scopes = vec![vec![]];
        g.returns = false;
        g.budget = 200;
        let body = (0..8).filter_map(|_| g.stmt(4)).collect();
        Prog { funcs, body }
    }
}

// ── the spelling ───────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    Globals,
    Registers,
    /// Every name is assigned in a closure, so it lives in a cell.
    Cells,
    /// Every number is read from a variable, so nothing folds.
    Unfolded,
}

struct Writer {
    style: Style,
    out: String,
}

fn ty(t: Ty) -> &'static str {
    match t {
        Ty::Num => "num",
        Ty::Bool => "bool",
        Ty::List => "num[]",
        Ty::Opt => "num?",
        Ty::Rec => "R",
        Ty::Fun => "fn(num) -> num",
    }
}

impl Writer {
    fn e(&self, e: &E) -> String {
        let list = |xs: &[E]| xs.iter().map(|x| self.e(x)).collect::<Vec<_>>().join(", ");
        match e {
            E::Num(n) if self.style == Style::Unfolded => format!("k{}", (n * 2.0) as i64),
            E::Num(n) => n.to_string(),
            E::Bool(b) => b.to_string(),
            E::Var(v) => v.clone(),
            E::Missing => "none()".into(),
            E::Bin(op, a, b) => format!("({} {op} {})", self.e(a), self.e(b)),
            E::Neg(a) => format!("(-{})", self.e(a)),
            E::Not(a) => format!("(not {})", self.e(a)),
            E::If(c, a, b) => format!("(if {} {{ {} }} else {{ {} }})", self.e(c), self.e(a), self.e(b)),
            E::Match(s, k, a, n, over, b, c) => format!(
                "(match {} {{\n {k} => {}\n {n} if {n} > {over} => {}\n _ => {}\n }})",
                self.e(s), self.arm(a), self.arm(b), self.arm(c)
            ),
            E::Opened(o, a, n, b) => {
                format!("(match {} {{\n missing => {}\n {n} => {}\n }})", self.e(o), self.arm(a), self.arm(b))
            }
            E::Do(body, v) => format!("(match 0 {{\n _ => {{\n{}({})\n }}\n }})", self.block(body), self.e(v)),
            E::List(xs) => format!("[{}]", list(xs)),
            E::Index(a, i) => format!("{}[{}]", self.e(a), self.e(i)),
            E::Slice(a, i, j) => format!("{}[{i}:{j}]", self.e(a)),
            E::First(a) => format!("{}.first()", self.e(a)),
            E::Len(a) => format!("len({})", self.e(a)),
            E::Has(a, b) => format!("{}.contains({})", self.e(a), self.e(b)),
            E::Map(a, n, b) => format!("{}.map(fn({n}: num) -> num => {})", self.e(a), self.e(b)),
            E::Filter(a, n, b) => format!("{}.filter(fn({n}: num) -> bool => {})", self.e(a), self.e(b)),
            E::Rec(a, b) => format!("rec({}, {})", self.e(a), self.e(b)),
            E::With(r, a) => format!("({{...{}, a: {}}})", self.e(r), self.e(a)),
            E::A(r) => format!("{}.a", self.e(r)),
            E::Xs(r) => format!("{}.xs", self.e(r)),
            E::MaybeA(r) => format!("some({r})?.a"),
            E::Call(f, args) => format!("{f}({})", list(args)),
            E::Lambda(p, body, v) => {
                format!("(fn({p}: num) -> num {{\n{}return {}\n }})", self.block(body), self.e(v))
            }
            E::Serve(None) => "Store.get()".into(),
            E::Serve(Some(a)) => format!("Store.add({})", self.e(a)),
            E::Provide(with, body, v) => {
                format!("(provide Held({}) {{\n{}({})\n }})", self.e(with), self.block(body), self.e(v))
            }
        }
    }

    /// Braces after an arrow would be a block.
    fn arm(&self, e: &E) -> String {
        format!("({})", self.e(e))
    }

    fn touch(&self, name: &str) -> String {
        if self.style == Style::Cells { format!("let _{name} = fn() {{ {name} = {name} }}\n") } else { String::new() }
    }

    fn block(&self, body: &[S]) -> String {
        body.iter().map(|s| self.s(s)).collect()
    }

    fn s(&self, s: &S) -> String {
        match s {
            S::Let(n, t, e) => format!("let {n}: {} = {}\n{}", ty(*t), self.e(e), self.touch(n)),
            S::Unpack(true, a, b, e) => format!("let [{a}, ...{b}] = {}\n{}{}", self.e(e), self.touch(a), self.touch(b)),
            S::Unpack(false, a, b, e) => {
                format!("let {{a: {a}, xs: {b}}} = {}\n{}{}", self.e(e), self.touch(a), self.touch(b))
            }
            S::Set(n, e) => format!("{n} = {}\n", self.e(e)),
            S::SetIndex(n, i, e) => format!("{n}[{}] = {}\n", self.e(i), self.e(e)),
            S::SetA(n, e) => format!("{n}.a = {}\n", self.e(e)),
            S::SetXs(n, e) => format!("{n}.xs = {}\n", self.e(e)),
            S::SetInner(n, i, e) => format!("{n}.xs[{}] = {}\n", self.e(i), self.e(e)),
            S::Push(a, e) => format!("grow({}, {})\n", self.e(a), self.e(e)),
            S::Log(e) => format!("log.push(str({}))\n", self.e(e)),
            S::If(c, a, b) if b.is_empty() => format!("if {} {{\n{}}}\n", self.e(c), self.block(a)),
            S::If(c, a, b) => format!("if {} {{\n{}}} else {{\n{}}}\n", self.e(c), self.block(a), self.block(b)),
            S::Range(n, over, body) => {
                let over: Vec<_> = over.iter().map(|x| self.e(x)).collect();
                format!("for {n} in range({}) {{\n{}{}}}\n", over.join(", "), self.touch(n), self.block(body))
            }
            S::Each(n, xs, body) => format!("for {n} in {} {{\n{}{}}}\n", self.e(xs), self.touch(n), self.block(body)),
            S::Gen(g, n, m, body) => {
                format!("for {n} in {g}({}) {{\n{}{}}}\n", self.e(m), self.touch(n), self.block(body))
            }
            S::While(n, most, body) => {
                format!("let {n} = 0\nwhile {n} < {most} {{\n{n} = {n} + 1\n{}}}\n", self.block(body))
            }
            S::Provide(e, body) => format!("provide Held({}) {{\n{}}}\n", self.e(e), self.block(body)),
            S::Break => "break\n".into(),
            S::Continue => "continue\n".into(),
            S::Return(e) => format!("return {}\n", self.e(e)),
            S::Fails(body) => format!("assert fails {{\n{}fail(\"on purpose\")\n}}\n", self.block(body)),
        }
    }

    fn program(mut self, p: &Prog) -> String {
        self.out += "type R = {a: num, xs: num[]}
service Store default Seven {
  fn get() -> num
  fn add(by: num) -> num
}
layer Seven: Store {
  let held = 7
  fn get() -> num => held
  fn add(by: num) -> num {
    held = held + by
    return held
  }
}
layer Held(held: num): Store {
  fn get() -> num => held
  fn add(by: num) -> num {
    held = held + by
    return held
  }
}
fn none() -> num? => missing
fn some(r: R) -> R? => r
fn rec(a: num, xs: num[]) -> R => {a: a, xs: xs}
fn grow(xs: num[], x: num) { if len(xs) < 12 { xs.push(x) } }
fn steps(n: num) -> Stream[num] {
  let i = 0
  while true {
    if i > n { return }
    for j in range(i) {
      if j == 2 { continue }
      yield i * 10 + j
    }
    i = i + 1
  }
}
let log: str[] = []
";
        if self.style == Style::Unfolded {
            for n in [0, 1, 2, 3, 4, 5, 6, 8, 10, 12, 18, 200] {
                self.out += &format!("let k{n} = {}\nk{n} = k{n}\n", n as f64 / 2.0);
            }
        }
        for f in &p.funcs {
            let params: Vec<_> = f.params.iter().map(|(n, t)| format!("{n}: {}", ty(*t))).collect();
            let touch: String = f.params.iter().map(|(n, _)| self.touch(n)).collect();
            let (body, value) = (self.block(&f.body), self.e(&f.value));
            self.out += &format!("fn {}({}) -> num {{\n{touch}{body}return {value}\n}}\n", f.name, params.join(", "));
        }
        let body = self.block(&p.body);
        self.out += &match self.style {
            Style::Globals => format!("{body}log.join(\"|\")\n"),
            // Two that leave the default to answer, and one that does not.
            Style::Registers | Style::Cells => format!("fn go() {{\n{body}}}\ngo()\nlog.join(\"|\")\n"),
            Style::Unfolded => format!("fn go() {{\n{body}}}\nprovide Held(7) {{\ngo()\n}}\nlog.join(\"|\")\n"),
        };
        self.out
    }
}

// ── the interpreter ────────────────────────────────────────────────────

type List = Rc<RefCell<Vec<f64>>>;
type Slot = Rc<RefCell<V>>;

#[derive(Clone)]
enum V {
    Num(f64),
    Bool(bool),
    List(List),
    Opt(Option<f64>),
    Rec(Rc<(Cell<f64>, RefCell<List>)>),
    Fun(Rc<Closure>),
}

struct Closure {
    lambda: *const E,
    env: Env,
    /// What was provided where it was made.
    home: Option<Rc<Cell<f64>>>,
}

type Env = Vec<HashMap<String, Slot>>;

enum Stop {
    Break,
    Continue,
    Return(V),
    Fail,
    /// The program does more work than a fuzz run has time for.
    Long,
}

type R<T> = Result<T, Stop>;

struct Interp<'a> {
    prog: &'a Prog,
    env: Env,
    /// What answers from the outside in. The first is the default, unless
    /// `inside` says that it was provided.
    held: Vec<Rc<Cell<f64>>>,
    inside: bool,
    log: Vec<String>,
    steps: u32,
    show: &'a dyn Fn(f64) -> String,
}

impl V {
    fn num(self) -> f64 {
        match self {
            V::Num(n) => n,
            _ => unreachable!("the generator types its programs"),
        }
    }
    fn bool(self) -> bool {
        matches!(self, V::Bool(true))
    }
    fn list(self) -> List {
        match self {
            V::List(l) => l,
            _ => unreachable!(),
        }
    }
    fn opt(self) -> Option<f64> {
        match self {
            V::Opt(o) => o,
            V::Num(n) => Some(n),
            _ => unreachable!(),
        }
    }
    fn rec(self) -> Rc<(Cell<f64>, RefCell<List>)> {
        match self {
            V::Rec(r) => r,
            _ => unreachable!(),
        }
    }
}

fn slot(v: V) -> Slot {
    Rc::new(RefCell::new(v))
}

fn fresh(xs: Vec<f64>) -> V {
    V::List(Rc::new(RefCell::new(xs)))
}

fn position(i: f64, len: usize) -> R<usize> {
    let at = if i < 0.0 { i + len as f64 } else { i };
    if i.fract() != 0.0 || !(0.0..len as f64).contains(&at) { Err(Stop::Fail) } else { Ok(at as usize) }
}

impl Interp<'_> {
    fn find(&self, name: &str) -> Slot {
        self.env.iter().rev().find_map(|s| s.get(name)).unwrap_or_else(|| panic!("{name} is bound")).clone()
    }

    fn get(&self, name: &str) -> V {
        self.find(name).borrow().clone()
    }

    fn bind(&mut self, name: &str, v: V) {
        self.env.last_mut().unwrap().insert(name.into(), slot(v));
    }

    fn scoped<T>(&mut self, bound: Vec<(&str, V)>, inner: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.env.push(bound.into_iter().map(|(n, v)| (n.to_string(), slot(v))).collect());
        let out = inner(self);
        self.env.pop();
        out
    }

    fn valued(&mut self, body: &[S], value: &E) -> R<V> {
        self.scoped(vec![], |i| {
            i.block(body)?;
            i.e(value)
        })
    }

    fn call(&mut self, env: Env, bound: Vec<(&str, V)>, body: &[S], value: &E) -> R<V> {
        let outer = std::mem::replace(&mut self.env, env);
        let out = self.scoped(bound, |i| {
            i.block(body)?;
            i.e(value)
        });
        self.env = outer;
        match out {
            Err(Stop::Return(v)) => Ok(v),
            other => other,
        }
    }

    fn e(&mut self, e: &E) -> R<V> {
        self.steps += 1;
        if self.steps > 20_000 {
            return Err(Stop::Long);
        }
        Ok(match e {
            E::Num(n) => V::Num(*n),
            E::Bool(b) => V::Bool(*b),
            E::Var(v) => self.get(v),
            E::Missing => V::Opt(None),
            E::Neg(a) => V::Num(-self.e(a)?.num()),
            E::Not(a) => V::Bool(!self.e(a)?.bool()),
            E::Bin("and", a, b) => V::Bool(self.e(a)?.bool() && self.e(b)?.bool()),
            E::Bin("or", a, b) => V::Bool(self.e(a)?.bool() || self.e(b)?.bool()),
            E::Bin("??", a, b) => match self.e(a)?.opt() {
                Some(n) => V::Num(n),
                None => self.e(b)?,
            },
            E::Bin(op, a, b) => {
                let (a, b) = (self.e(a)?, self.e(b)?);
                if let (V::List(a), V::List(b)) = (&a, &b) {
                    if *op == "+" {
                        return Ok(fresh(a.borrow().iter().chain(b.borrow().iter()).copied().collect()));
                    }
                    return Ok(V::Bool(Rc::ptr_eq(a, b) || *a.borrow() == *b.borrow()));
                }
                let (a, b) = (a.num(), b.num());
                match *op {
                    "+" => V::Num(a + b),
                    "-" => V::Num(a - b),
                    "*" => V::Num(a * b),
                    "/" | "%" if b == 0.0 => return Err(Stop::Fail),
                    "/" => V::Num(a / b),
                    // The sign follows the divisor.
                    "%" => {
                        let r = a % b;
                        V::Num(if r != 0.0 && (r < 0.0) != (b < 0.0) { r + b } else { r })
                    }
                    "<" => V::Bool(a < b),
                    "<=" => V::Bool(a <= b),
                    ">" => V::Bool(a > b),
                    ">=" => V::Bool(a >= b),
                    "==" => V::Bool(a == b),
                    _ => V::Bool(a != b),
                }
            }
            E::If(c, a, b) => if self.e(c)?.bool() { self.e(a)? } else { self.e(b)? },
            E::Match(s, k, a, n, over, b, c) => {
                let v = self.e(s)?.num();
                if v == *k {
                    self.e(a)?
                } else if v > *over {
                    self.scoped(vec![(n, V::Num(v))], |i| i.e(b))?
                } else {
                    self.e(c)?
                }
            }
            E::Opened(o, a, n, b) => match self.e(o)?.opt() {
                None => self.e(a)?,
                Some(v) => self.scoped(vec![(n, V::Num(v))], |i| i.e(b))?,
            },
            E::Do(body, v) => self.valued(body, v)?,
            E::List(xs) => {
                let xs: R<Vec<f64>> = xs.iter().map(|x| Ok(self.e(x)?.num())).collect();
                fresh(xs?)
            }
            E::Index(a, i) => {
                let xs = self.e(a)?.list();
                let i = self.e(i)?.num();
                let xs = xs.borrow();
                V::Num(xs[position(i, xs.len())?])
            }
            E::Slice(a, i, j) => {
                let xs = self.e(a)?.list();
                let xs = xs.borrow();
                let n = xs.len() as i32;
                let at = |i: i32| (if i < 0 { i + n } else { i }).clamp(0, n) as usize;
                fresh(if at(*i) < at(*j) { xs[at(*i)..at(*j)].to_vec() } else { vec![] })
            }
            E::First(a) => V::Opt(self.e(a)?.list().borrow().first().copied()),
            E::Len(a) => V::Num(self.e(a)?.list().borrow().len() as f64),
            E::Has(a, b) => {
                let xs = self.e(a)?.list();
                let x = self.e(b)?.num();
                let found = xs.borrow().contains(&x);
                V::Bool(found)
            }
            E::Map(a, n, f) | E::Filter(a, n, f) => {
                let xs = self.e(a)?.list();
                let mut out = vec![];
                let env = self.env.clone();
                let len = xs.borrow().len();
                for i in 0..len {
                    let x = xs.borrow()[i];
                    let v = self.call(env.clone(), vec![(n, V::Num(x))], &[], f)?;
                    match v {
                        V::Num(n) => out.push(n),
                        V::Bool(true) => out.push(x),
                        _ => {}
                    }
                }
                fresh(out)
            }
            E::Rec(a, xs) => V::Rec(Rc::new((Cell::new(self.e(a)?.num()), RefCell::new(self.e(xs)?.list())))),
            E::With(r, a) => {
                let xs = self.e(r)?.rec().1.clone();
                V::Rec(Rc::new((Cell::new(self.e(a)?.num()), xs)))
            }
            E::A(r) => V::Num(self.e(r)?.rec().0.get()),
            E::Xs(r) => V::List(self.e(r)?.rec().1.borrow().clone()),
            E::MaybeA(r) => V::Opt(Some(self.get(r).rec().0.get())),
            E::Call(f, args) => {
                let prog = self.prog;
                if let Some(def) = prog.funcs.iter().find(|d| d.name == *f) {
                    let args: R<Vec<V>> = args.iter().map(|a| self.e(a)).collect();
                    let bound = def.params.iter().map(|(n, _)| n.as_str()).zip(args?).collect();
                    return self.call(vec![], bound, &def.body, &def.value);
                }
                let V::Fun(made) = self.get(f) else { unreachable!() };
                let arg = self.e(&args[0])?;
                // Safety: every closure points into `prog`, which outlives
                // the interpreter.
                let E::Lambda(p, body, value) = (unsafe { &*made.lambda }) else { unreachable!() };
                // The caller's own provider comes first.
                let home = made.home.clone().filter(|_| self.held.len() == 1 && !self.inside);
                let extra = home.is_some();
                self.held.extend(home);
                let out = self.call(made.env.clone(), vec![(p, arg)], body, value);
                if extra {
                    self.held.pop();
                }
                out?
            }
            E::Lambda(..) => V::Fun(Rc::new(Closure {
                lambda: e,
                env: self.env.clone(),
                home: self.held[1..].last().cloned(),
            })),
            E::Serve(None) => V::Num(self.held.last().unwrap().get()),
            E::Serve(Some(by)) => {
                let by = self.e(by)?.num();
                let held = self.held.last().unwrap();
                held.set(held.get() + by);
                V::Num(held.get())
            }
            E::Provide(with, body, v) => {
                let with = self.e(with)?.num();
                self.provided(with, |i| i.valued(body, v))?
            }
        })
    }

    fn provided<T>(&mut self, with: f64, inner: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.held.push(Rc::new(Cell::new(with)));
        let out = inner(self);
        self.held.pop();
        out
    }

    fn block(&mut self, body: &[S]) -> R<()> {
        body.iter().try_for_each(|s| self.s(s))
    }

    fn within(&mut self, bound: Vec<(&str, V)>, body: &[S]) -> R<()> {
        self.scoped(bound, |i| i.block(body))
    }

    /// One round of a loop. False ends it.
    fn round(&mut self, bound: Vec<(&str, V)>, body: &[S]) -> R<bool> {
        match self.within(bound, body) {
            Ok(()) | Err(Stop::Continue) => Ok(true),
            Err(Stop::Break) => Ok(false),
            Err(other) => Err(other),
        }
    }

    fn s(&mut self, s: &S) -> R<()> {
        match s {
            S::Let(n, Ty::Opt, e) => {
                let v = self.e(e)?.opt();
                self.bind(n, V::Opt(v));
            }
            S::Let(n, _, e) => {
                let v = self.e(e)?;
                self.bind(n, v);
            }
            S::Unpack(true, a, b, e) => {
                let xs = self.e(e)?.list();
                let xs = xs.borrow().clone();
                let (first, rest) = xs.split_first().ok_or(Stop::Fail)?;
                self.bind(a, V::Num(*first));
                self.bind(b, fresh(rest.to_vec()));
            }
            S::Unpack(false, a, b, e) => {
                let r = self.e(e)?.rec();
                self.bind(a, V::Num(r.0.get()));
                self.bind(b, V::List(r.1.borrow().clone()));
            }
            S::Set(n, e) => {
                let v = self.e(e)?;
                *self.find(n).borrow_mut() = v;
            }
            S::SetIndex(n, i, e) => {
                let v = self.e(e)?.num();
                let xs = self.get(n).list();
                let i = self.e(i)?.num();
                let at = position(i, xs.borrow().len())?;
                xs.borrow_mut()[at] = v;
            }
            S::SetA(n, e) => {
                let v = self.e(e)?.num();
                self.get(n).rec().0.set(v);
            }
            S::SetXs(n, e) => {
                let v = self.e(e)?.list();
                *self.get(n).rec().1.borrow_mut() = v;
            }
            S::SetInner(n, i, e) => {
                let v = self.e(e)?.num();
                let xs = self.get(n).rec().1.borrow().clone();
                let i = self.e(i)?.num();
                let at = position(i, xs.borrow().len())?;
                xs.borrow_mut()[at] = v;
            }
            S::Push(a, e) => {
                let xs = self.e(a)?.list();
                let v = self.e(e)?.num();
                if xs.borrow().len() < 12 {
                    xs.borrow_mut().push(v);
                }
            }
            S::Log(e) => {
                let text = match self.e(e)? {
                    V::Num(n) => (self.show)(n),
                    V::Bool(b) => b.to_string(),
                    V::List(xs) => format!("[{}]", xs.borrow().iter().map(|x| (self.show)(*x)).collect::<Vec<_>>().join(", ")),
                    _ => unreachable!(),
                };
                self.log.push(text);
            }
            S::If(c, a, b) => {
                let c = self.e(c)?.bool();
                self.within(vec![], if c { a } else { b })?;
            }
            S::Range(n, over, body) => {
                let over: R<Vec<f64>> = over.iter().map(|x| Ok(self.e(x)?.num())).collect();
                let over = over?;
                let (from, to) = if over.len() == 1 { (0.0, over[0]) } else { (over[0], over[1]) };
                let mut at = from;
                while at < to && self.round(vec![(n, V::Num(at))], body)? {
                    at += 1.0;
                }
            }
            S::Each(n, xs, body) => {
                let xs = self.e(xs)?.list();
                let mut i = 0;
                loop {
                    let Some(x) = xs.borrow().get(i).copied() else { break };
                    if !self.round(vec![(n, V::Num(x))], body)? {
                        break;
                    }
                    i += 1;
                }
            }
            S::Gen(_, n, m, body) => {
                let m = self.e(m)?.num() as i32;
                for i in 0..=m {
                    for j in (0..i).filter(|j| *j != 2) {
                        if !self.round(vec![(n, V::Num((i * 10 + j).into()))], body)? {
                            return Ok(());
                        }
                    }
                }
            }
            S::While(_, most, body) => {
                for _ in 0..*most {
                    if !self.round(vec![], body)? {
                        break;
                    }
                }
            }
            S::Provide(e, body) => {
                let with = self.e(e)?.num();
                self.provided(with, |i| i.within(vec![], body))?;
            }
            S::Break => return Err(Stop::Break),
            S::Continue => return Err(Stop::Continue),
            S::Return(e) => return Err(Stop::Return(self.e(e)?)),
            S::Fails(body) => match self.within(vec![], body) {
                Err(Stop::Long) => return Err(Stop::Long),
                _ => {}
            },
        }
        Ok(())
    }
}

// ── the comparison ─────────────────────────────────────────────────────

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// What the machine makes of a program: its log, or None when it stops.
fn machine(source: &str) -> Result<Option<String>, String> {
    let mut p = Program::new(None, monty_std::PACKAGES);
    match p.run(source) {
        Ok(Some(log)) => Ok(Some(p.present(&log).trim_matches('"').to_string())),
        Ok(None) => Err("no log".into()),
        Err(stop) => {
            let text = stop.to_string();
            // Only a check gives a column.
            if text.contains(", col ") || text.contains("itself failed") { Err(text) } else { Ok(None) }
        }
    }
}

#[test]
fn the_machine_agrees_with_an_interpreter() {
    let (runs, seed) = (setting("MONTY_FUZZ", 1500), setting("MONTY_FUZZ_SEED", 1));
    let shower = RefCell::new(Program::new(None, monty_std::PACKAGES));
    let show = |n: f64| shower.borrow_mut().present(&Value::Num(n));
    let (mut finished, mut refused) = (0, 0);
    for run in 0..runs {
        let prog = Gen::program(seed.wrapping_mul(1 << 32) + run);
        for style in [Style::Globals, Style::Registers, Style::Cells, Style::Unfolded] {
            let source = Writer { style, out: String::new() }.program(&prog);
            let got = match machine(&source) {
                Ok(got) => got,
                Err(e) => {
                    refused += 1;
                    if std::env::var_os("MONTY_FUZZ_REFUSED").is_some() {
                        eprintln!("run {run} {style:?}\n{source}\n{e}\n");
                    }
                    continue;
                }
            };
            let mut i = Interp { prog: &prog, env: vec![HashMap::new()], held: vec![], inside: style == Style::Unfolded, log: vec![], steps: 0, show: &show };
            i.held.push(Rc::new(Cell::new(7.0)));
            let want = match i.block(&prog.body) {
                Ok(()) => Some(i.log.join("|")),
                Err(Stop::Fail) => None,
                Err(Stop::Long) => continue,
                Err(_) => unreachable!("a jump with nowhere to land"),
            };
            finished += u64::from(want.is_some());
            assert_eq!(got, want, "run {run} as {style:?}\n{source}");
        }
    }
    eprintln!("{finished} finished and {refused} were refused, of {}", runs * 4);
    assert!(finished > runs, "only {finished} of {} programs finish", runs * 4);
}
