//! Compiled functions. A function is a run of eight-byte instructions over
//! numbered registers, with its parameters in the first of them.

use crate::service::Context;
use crate::value::Shape;
use crate::Value;
use monty_check::Ty;
use monty_syntax::ast::BinOp;
use rustc_hash::{FxBuildHasher, FxHashMap};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// A register, counted from the frame's base.
pub type Reg = u16;

/// `d` is where a result goes. `k`, `g`, `i` and `n` count into the
/// function's constants, the module's globals, a side table, or a run of
/// registers. `to` is the instruction a jump lands on.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Const { d: Reg, k: u32 },
    Move { d: Reg, s: Reg },
    /// A move that leaves the source empty, for a temporary read once.
    Take { d: Reg, s: Reg },
    GetGlobal { d: Reg, g: u32 },
    SetGlobal { s: Reg, g: u32 },
    NewCell { d: Reg, s: Reg },
    EmptyCell { d: Reg },
    GetCell { d: Reg, c: Reg },
    SetCell { c: Reg, s: Reg },
    GetCap { d: Reg, i: u16 },
    GetCapCell { d: Reg, i: u16 },
    SetCapCell { i: u16, s: Reg },
    /// The running closure itself, which is how a nested function recurses
    /// without holding a reference to itself.
    Me { d: Reg },
    /// The function `n` of the module, for a package function called as a
    /// method.
    ModuleFn { d: Reg, i: u16 },

    Add { d: Reg, a: Reg, b: Reg },
    Sub { d: Reg, a: Reg, b: Reg },
    Mul { d: Reg, a: Reg, b: Reg },
    Div { d: Reg, a: Reg, b: Reg },
    Rem { d: Reg, a: Reg, b: Reg },
    AddK { d: Reg, a: Reg, k: u16 },
    SubK { d: Reg, a: Reg, k: u16 },
    MulK { d: Reg, a: Reg, k: u16 },
    DivK { d: Reg, a: Reg, k: u16 },
    RemK { d: Reg, a: Reg, k: u16 },
    Bin { op: BinOp, d: Reg, a: Reg, b: Reg },
    Neg { d: Reg, a: Reg },
    Not { d: Reg, a: Reg },
    BitNot { d: Reg, a: Reg },
    /// `s` is the left side, the right and the tolerance follow it.
    Near { d: Reg, s: Reg },

    Jump { to: u32 },
    JFalse { c: Reg, to: u32 },
    JTrue { c: Reg, to: u32 },
    /// Jump unless the comparison holds.
    JLt { a: Reg, b: Reg, to: u16 },
    JLe { a: Reg, b: Reg, to: u16 },
    JGt { a: Reg, b: Reg, to: u16 },
    JGe { a: Reg, b: Reg, to: u16 },
    JEq { a: Reg, b: Reg, to: u16 },
    JNe { a: Reg, b: Reg, to: u16 },
    JLtK { a: Reg, k: u16, to: u16 },
    JLeK { a: Reg, k: u16, to: u16 },
    JGtK { a: Reg, k: u16, to: u16 },
    JGeK { a: Reg, k: u16, to: u16 },
    JEqK { a: Reg, k: u16, to: u16 },
    JNeK { a: Reg, k: u16, to: u16 },
    JMissing { s: Reg, to: u32 },
    JPresent { s: Reg, to: u32 },
    JSet { s: Reg, to: u32 },
    JUnset { s: Reg, to: u32 },
    /// The first half of `and` and `or`. A bool settles it or leaves the
    /// right side to run. Anything else goes to `Both`.
    JSettled { d: Reg, to: u32 },
    JSettledOr { d: Reg, to: u32 },
    Both { and: bool, d: Reg, a: Reg, b: Reg },

    List { d: Reg, s: Reg, n: u16 },
    Tuple { d: Reg, s: Reg, n: u16 },
    Record { d: Reg, s: Reg, i: u16 },
    /// A record with spreads. `i` names the items.
    Spread { d: Reg, s: Reg, i: u16 },
    Text { d: Reg, s: Reg, n: u16 },
    Closure { d: Reg, i: u16 },

    Field { d: Reg, s: Reg, i: u16 },
    Index { d: Reg, a: Reg, b: Reg },
    /// `t.x[i]`, read without lending the column's buffer. `a` holds the
    /// table and the register after it the position.
    FieldAt { d: Reg, a: Reg, i: u16 },
    Slice { d: Reg, s: Reg },
    /// Two keys on an image. `s` holds the image, then a start and a stop
    /// for each axis. Bit 0 of `spans` says x is a span, bit 1 that y is.
    Pick { d: Reg, s: Reg, spans: u8 },
    SetField { o: Reg, i: u16, s: Reg },
    SetIndex { o: Reg, k: Reg, s: Reg },
    /// `o[k].f = s`, with `k` in the register after `o` and `s` after that.
    SetAtField { o: Reg, i: u16 },
    /// `o.f[k] = s`, laid out the same way.
    SetFieldAt { o: Reg, i: u16 },
    /// `o[k][j] = s`, with `k`, `j` and `s` after `o`.
    SetAtAt { o: Reg },

    /// The callee is in `s` and its arguments follow. The result replaces it.
    Call { s: Reg, n: u8 },
    /// The same with the callee read from a global.
    CallGlobal { n: u8, s: Reg, g: u32 },
    CallNamed { s: Reg, i: u16 },
    Method { s: Reg, name: u16, n: u8 },
    MethodNamed { s: Reg, i: u16 },
    Return { s: Reg },
    ReturnNil,
    Yield { s: Reg },
    CallNative { d: Reg, i: u16 },
    /// Refuses a native that works on the real thing while something else
    /// answers for it.
    Guard,

    /// Turns what `s` holds into something `Next` can walk. `s` and the two
    /// registers after it belong to the loop.
    Iter { s: Reg },
    Next { s: Reg, d: Reg, to: u16 },
    RangeIter { s: Reg, n: u8 },
    RangeNext { s: Reg, d: Reg, to: u16 },

    /// Reads a field for a pattern, leaving `d` unset when there is none.
    TryField { d: Reg, s: Reg, i: u16 },
    ListFits { d: Reg, s: Reg, n: u16 },
    ListAtLeast { d: Reg, s: Reg, n: u16 },
    TupleFits { d: Reg, s: Reg, n: u16 },
    Element { d: Reg, s: Reg, n: u16 },
    RestOfList { d: Reg, s: Reg, n: u16 },
    RestOfRecord { d: Reg, s: Reg, i: u16 },
    WantRecord { s: Reg },
    WantList { s: Reg, n: u16, rest: bool },
    WantTuple { s: Reg, n: u16 },
    NoArm { s: Reg },

    Cast { d: Reg, s: Reg, i: u16 },
    /// An annotated `let`. Json is converted and an empty table learns its
    /// fields. Anything else passes.
    Annotate { s: Reg, i: u16 },
    CastPair { d: Reg, s: Reg, i: u16 },

    Assert { s: Reg, i: u16 },
    /// The two sides are in `s` and the register after it.
    AssertCompare { op: BinOp, s: Reg, i: u16 },
    AssertNear { s: Reg, i: u16 },
    AssertNot { s: Reg, i: u16 },
    DidNotFail,
    Hole,
    /// Runs the code up to `Untry`, landing on `to` if it fails.
    Try { to: u32 },
    Untry,
    Forget,
    Rethrow,

    Use { i: u16 },
    Foreign { i: u16 },
    Service { d: Reg, i: u16 },
    Layer { d: Reg, i: u16 },
    /// Puts the layer in `s` in front of the providers so far.
    Provide { s: Reg },
    Unprovide { n: u16 },
}

const _: () = assert!(std::mem::size_of::<Op>() == 8);

/// Where a jump with no room for its target goes. `Proto::far` has the target.
pub const FAR: u16 = u16::MAX;

pub struct Param {
    /// Empty for a destructuring pattern.
    pub name: Rc<str>,
    pub optional: bool,
}

/// Where a new closure finds one captured value.
#[derive(Clone, Copy, Debug)]
pub enum Capture {
    Reg(Reg),
    Outer(u16),
    /// The enclosing function's own closure.
    Me,
}

/// Remembers which slot a field was in the last time.
pub struct FieldSite {
    pub name: Rc<str>,
    pub seen: Cell<usize>,
    pub slot: Cell<u32>,
}

pub struct CallSite {
    pub positional: usize,
    pub names: Vec<Rc<str>>,
    /// The method, for a method call.
    pub name: u16,
    /// Whether a pipe supplied the first argument, which the author did not
    /// count.
    pub piped: bool,
}

pub struct CastSite {
    pub ty: Ty,
    pub shown: String,
    pub source: String,
    pub optional: bool,
}

pub struct LayerCode {
    pub name: Rc<str>,
    /// Builds the layer's record of operations. Its parameters are the
    /// layer's own.
    pub build: Rc<Proto>,
}

pub struct ServiceCode {
    pub id: Rc<str>,
    pub name: Rc<str>,
    /// Each operation, with the function that fills in its defaults.
    pub ops: Vec<(Rc<str>, Rc<Proto>)>,
    pub default: Option<u32>,
}

pub struct ForeignCode {
    pub lib: String,
    pub decls: Vec<monty_syntax::ast::ForeignDecl>,
    pub globals: Vec<Option<u32>>,
}

pub struct Proto {
    pub name: Rc<str>,
    pub code: Vec<Op>,
    /// The targets past what a short jump can hold, by the jump's own place.
    pub far: FxHashMap<u32, u32>,
    pub lines: Vec<u32>,
    pub consts: Vec<Value>,
    pub params: Vec<Param>,
    pub regs: u16,
    pub captures: Vec<Capture>,
    pub generator: bool,
    /// Stands for a function written in Rust.
    pub native: bool,
    pub module: Rc<Globals>,
    pub protos: Vec<Rc<Proto>>,
    pub fields: Vec<FieldSite>,
    pub shapes: Vec<Rc<Shape>>,
    pub spreads: Vec<Vec<Item>>,
    pub calls: Vec<CallSite>,
    pub casts: Vec<CastSite>,
    pub texts: Vec<[String; 3]>,
    pub uses: Vec<(Rc<crate::module::Module>, u32)>,
    pub natives: Vec<crate::native::NativeFn>,
    /// A native's full name, and the services it goes around.
    pub guards: Vec<(String, Vec<Rc<str>>)>,
    pub services: Vec<ServiceCode>,
    pub layers: Vec<LayerCode>,
    pub foreign: Vec<ForeignCode>,
    pub module_fns: Vec<(Rc<Globals>, u32)>,
}

/// One module's top-level names. A slot belongs to a name for good, so a
/// session's later entries can replace what an earlier function calls.
pub struct Globals {
    pub key: Rc<str>,
    pub path: Option<PathBuf>,
    pub names: RefCell<indexmap::IndexMap<Rc<str>, u32, FxBuildHasher>>,
    values: std::cell::UnsafeCell<Vec<Value>>,
}

impl Globals {
    pub fn new(key: &str, path: Option<PathBuf>) -> Rc<Globals> {
        Rc::new(Globals {
            key: key.into(),
            path,
            names: Default::default(),
            values: Default::default(),
        })
    }

    pub fn slot(&self, name: &str) -> Option<u32> {
        self.names.borrow().get(name).copied()
    }

    /// The slot of a name, made if there is none. A new one starts as the
    /// builtin of that name if there is one.
    pub fn declare(&self, name: &str) -> u32 {
        if let Some(slot) = self.slot(name) {
            return slot;
        }
        let initial = crate::builtins::value(name).unwrap_or(Value::Unset);
        // Safety: no reference into the vector outlives a method here.
        let values = unsafe { &mut *self.values.get() };
        values.push(initial);
        let slot = values.len() as u32 - 1;
        self.names.borrow_mut().insert(name.into(), slot);
        slot
    }

    /// The names the module itself gave a meaning. A builtin takes a slot
    /// when code mentions it, and that does not make it the module's.
    pub fn own_names(&self) -> Vec<Rc<str>> {
        let names = self.names.borrow();
        names.iter().filter(|(_, s)| !crate::builtins::is_ambient(&self.get(**s))).map(|(n, _)| n.clone()).collect()
    }

    pub fn name_of(&self, slot: u32) -> Rc<str> {
        self.names.borrow().get_index(slot as usize).map_or_else(|| "?".into(), |(n, _)| n.clone())
    }

    pub fn get(&self, slot: u32) -> Value {
        // Safety: as in `declare`.
        unsafe { (&(*self.values.get()))[slot as usize].clone() }
    }

    pub fn set(&self, slot: u32, value: Value) {
        // Safety: as in `declare`. The old value is dropped after the store,
        // since dropping it may run code that reads this module.
        let old = unsafe { std::mem::replace(&mut (&mut *self.values.get())[slot as usize], value) };
        drop(old);
    }

    /// Takes a name's value away, which leaves the builtin of that name if
    /// there is one.
    pub fn clear(&self, name: &str) {
        if let Some(slot) = self.slot(name) {
            self.set(slot, crate::builtins::value(name).unwrap_or(Value::Unset));
        }
    }

    /// The closure in a slot, if it holds one.
    #[inline(always)]
    pub fn closure(&self, slot: u32) -> Option<Rc<Closure>> {
        // Safety: as in `declare`.
        match unsafe { &(&(*self.values.get()))[slot as usize] } {
            Value::Fn(f) => Some(f.clone()),
            _ => None,
        }
    }

    pub fn all(&self) -> Vec<Value> {
        // Safety: as in `declare`.
        unsafe { (*self.values.get()).clone() }
    }

    pub fn lookup(&self, name: &str) -> Option<Value> {
        match self.get(self.slot(name)?) {
            Value::Unset => None,
            v => Some(v),
        }
    }
}

/// One item of a record that is written with a spread.
#[derive(Clone)]
pub enum Item {
    Field(Rc<str>),
    /// A spread, and the fields its type lists. The value may hold others,
    /// and one of those must not cover a field the reader can see. None when
    /// the type is not known, and then every field is copied.
    Spread(Option<Rc<Shape>>),
}

pub struct Closure {
    pub proto: Rc<Proto>,
    pub captured: Box<[Value]>,
    /// The layers in force where it was made. They answer whatever its caller
    /// does not provide.
    pub home: Context,
    /// How many arguments a call may give and have the frame begin with
    /// nothing else to see to. None when there always is something.
    pub direct: Option<u8>,
}

impl Closure {
    /// One with nothing around it.
    pub fn plain(proto: Rc<Proto>) -> Rc<Closure> {
        Closure::new(proto, Box::default(), None)
    }

    pub fn new(proto: Rc<Proto>, captured: Box<[Value]>, home: Context) -> Rc<Closure> {
        let simple = !proto.generator && home.is_none();
        let direct = u8::try_from(proto.params.len()).ok().filter(|_| simple);
        Rc::new(Closure { proto, captured, home, direct })
    }

    pub fn present(&self) -> String {
        if self.proto.native {
            return format!("<builtin {}>", self.proto.name);
        }
        let shown: Vec<&str> =
            self.proto.params.iter().map(|p| if p.name.is_empty() { "{…}" } else { &p.name }).collect();
        format!("<fn {}({})>", self.proto.name, shown.join(", "))
    }
}
