//! The machine: frames over one stack of values, and the loop that runs
//! instructions.

use crate::code::*;
use crate::convert::Predicates;
use crate::foreign::Function;
use crate::module::{Module, Namespace};
use crate::native::{columns_or_numbers, over_columns, Host, Package};
use crate::ops::{eq, rem};
use crate::rng::Rng;
use crate::service::{join, Context, Layer, Operation, Service};
use crate::stream::Stream;
use crate::text::duration;
use crate::trace::{spoil, untraceable, Block, Func1, Func2, Rule, Traced, Tracing};
use crate::value::{Col, Dist, DistSamples, Family, List, Record, Shape, Table};
use crate::{sym, Error, Result, Value};
use monty_check::Loader;
use monty_syntax::ast::BinOp;
use smallvec::SmallVec;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

/// Values the stack has room for. The pages behind it are not touched until
/// a program nests deeply enough to need them.
const CAPACITY: usize = if cfg!(target_arch = "wasm32") { 1 << 18 } else { 1 << 22 };
/// How many times a function written in Rust may call back into monty and
/// be called again from there.
const NESTED: usize = if cfg!(target_arch = "wasm32") { 200 } else { 20_000 };
/// Marks an error that stays without a line, because its author wrote the
/// whole message.
pub(crate) const LINELESS: u32 = u32::MAX;
/// The packages whose native functions only work something out.
const PURE: &[&str] = &[
    "std:math", "std:stats", "std:linalg", "std:solve", "std:fit", "std:infer", "std:cause", "std:bio",
];
const TOO_DEEP: &str = "the calls nest too deeply, so this recursion may never end";

/// Why programs have to stop: 0 for no reason, `ASKED` for an interrupt, or
/// the number of a call that ran out of time. One load answers for both.
static STOPPING: AtomicU64 = AtomicU64::new(0);
const ASKED: u64 = u64::MAX;

thread_local! {
    /// The number and limit of the timed call this thread is in.
    static TIMED: Cell<(u64, Duration)> = const { Cell::new((0, Duration::ZERO)) };
}

/// Stops whatever program is running at its next loop, call or wait. Safe to
/// call from a signal handler.
pub fn interrupt() {
    STOPPING.store(ASKED, Ordering::Relaxed);
}

/// An error once the running program has been interrupted or is out of time.
/// A native that waits asks this between short waits.
pub fn check_interrupt() -> Result<()> {
    let why = STOPPING.load(Ordering::Relaxed);
    if why == 0 { Ok(()) } else { stopped(why) }
}

#[cold]
fn stopped(why: u64) -> Result<()> {
    let (call, limit) = TIMED.get();
    match why {
        ASKED => err("interrupted"),
        _ if why == call => err(format!("this took longer than {}", duration(limit.as_secs_f64()))),
        // Another program's time is up, in another thread.
        _ => Ok(()),
    }
}

/// Runs `f` and stops it once `limit` has passed. A second thread keeps the
/// time, so a program that never waits is stopped too.
pub(crate) fn timed<T>(limit: Duration, f: impl FnOnce() -> T) -> T {
    static CALLS: AtomicU64 = AtomicU64::new(1);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let (over, waiting) = channel::<()>();
    let watch = std::thread::spawn(move || {
        let mut wait = limit;
        // Said again now and then, because a call in another thread may have
        // been marked in between.
        while waiting.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
            let _ = STOPPING.compare_exchange(0, call, Ordering::Relaxed, Ordering::Relaxed);
            wait = Duration::from_millis(50);
        }
        let _ = STOPPING.compare_exchange(call, 0, Ordering::Relaxed, Ordering::Relaxed);
    });
    let outer = TIMED.replace((call, limit));
    let out = f();
    TIMED.set(outer);
    drop(over);
    let _ = watch.join();
    out
}

pub type Args = SmallVec<[Value; 4]>;

struct Stack {
    at: *mut Value,
}

impl Stack {
    fn layout() -> Layout {
        Layout::array::<Value>(CAPACITY).expect("the stack's size is a constant that fits")
    }

    fn new() -> Stack {
        // Safety: the layout is not empty. Zeroes are `Value::Nil`, whose tag
        // is the first of a `repr(u8)` enum.
        let at = unsafe { alloc_zeroed(Stack::layout()) }.cast::<Value>();
        if at.is_null() {
            handle_alloc_error(Stack::layout());
        }
        Stack { at }
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        // Safety: made by `new` with the same layout. Every frame releases
        // its registers as it ends, so nothing in here owns anything.
        unsafe { dealloc(self.at.cast(), Stack::layout()) }
    }
}

pub(crate) struct Frame {
    pub closure: Rc<Closure>,
    pub base: usize,
    /// The next instruction.
    pub pc: usize,
}

struct Handler {
    frames: usize,
    to: usize,
    context: Context,
}

pub(crate) enum Flow {
    Return(Value),
    Yield(Value),
}

pub struct Machine {
    stack: Stack,
    pub(crate) frames: Vec<Frame>,
    handlers: Vec<Handler>,
    caught: Vec<Error>,
    pub(crate) context: Context,
    /// What was in force when the default layer being built was called for.
    pub(crate) building: Context,
    pub(crate) rng: Rng,
    pub(crate) samples: usize,
    pub(crate) dists: usize,
    /// Where `print` goes while somebody is capturing.
    captured: Vec<String>,
    pub(crate) loader: Rc<Loader>,
    pub(crate) packages: &'static [&'static Package],
    pub(crate) modules: HashMap<Rc<str>, Rc<Module>>,
    pub(crate) predicates: Predicates,
    /// The values being printed or converted, from the outside in.
    pub(crate) walking: rustc_hash::FxHashSet<usize>,
    /// One string for each ASCII character, since walking a sequence would
    /// otherwise allocate for every letter.
    letters: Vec<Value>,
    nested: usize,
    /// What a callback raised while C was calling it.
    pub(crate) failed: Option<Error>,
    pub(crate) trampolines: Vec<&'static crate::foreign::Trampoline>,
    /// What the program was called with.
    pub(crate) args: Vec<String>,
    /// The functions being recorded, from the outside in.
    pub(crate) tracing: Option<Box<Tracing>>,
    /// The bound sliders made so far, and where a notebook has moved them.
    pub(crate) sliders: Vec<crate::Slider>,
    pub(crate) moved: HashMap<String, f64>,
    pub(crate) events: std::collections::VecDeque<crate::media::Event>,
}

/// # Safety
/// `p` points to a value. `Value` is `repr(u8)`, so its tag is its first byte.
#[inline(always)]
unsafe fn tag(p: *const Value) -> u8 {
    *p.cast::<u8>()
}

/// The highest tag of a value that owns nothing.
const PLAIN: u8 = 4;

/// # Safety
/// `p` points to a value nobody holds a reference to.
#[inline(always)]
unsafe fn put(p: *mut Value, v: Value) {
    if tag(p) > PLAIN {
        // The old value goes after the store, since dropping it can run
        // code that looks at this slot.
        drop(std::ptr::replace(p, v));
    } else {
        p.write(v);
    }
}

/// A clone that skips the match for a value that owns nothing.
#[inline(always)]
fn copy(v: &Value) -> Value {
    // Safety: a reference points to a value, and one that owns nothing is no
    // more than its bytes.
    unsafe {
        let p: *const Value = v;
        if tag(p) <= PLAIN { p.read() } else { v.clone() }
    }
}

/// # Safety
/// `p` points to a value nobody holds a reference to.
#[inline(always)]
unsafe fn take(p: *mut Value) -> Value {
    std::ptr::replace(p, Value::Nil)
}

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

impl Machine {
    pub fn new(loader: Rc<Loader>, packages: &'static [&'static Package]) -> Machine {
        let samples = std::env::var("MONTY_SAMPLES").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
        Machine {
            stack: Stack::new(),
            failed: None,
            trampolines: vec![],
            frames: vec![],
            handlers: vec![],
            caught: vec![],
            context: None,
            building: None,
            rng: Rng::new(1),
            samples: samples.max(2),
            dists: 0,
            captured: vec![],
            loader,
            packages,
            modules: HashMap::new(),
            predicates: Predicates::default(),
            walking: Default::default(),
            letters: (0..128u8).map(|b| Value::str((b as char).to_string())).collect(),
            nested: 0,
            args: vec![],
            tracing: None,
            sliders: vec![],
            moved: HashMap::new(),
            events: Default::default(),
        }
    }

    pub fn seed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    /// Collects what the program prints from here until the matching
    /// `end_capture`.
    pub fn begin_capture(&mut self) {
        self.captured.push(String::new());
    }

    pub fn end_capture(&mut self) -> String {
        self.captured.pop().unwrap_or_default()
    }

    /// Whether an interrupt ended the last program, forgetting it.
    pub fn take_interrupt(&mut self) -> bool {
        STOPPING.compare_exchange(ASKED, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }

    pub(crate) fn letter(&self, c: char) -> Value {
        match self.letters.get(c as usize) {
            Some(v) => v.clone(),
            None => Value::str(c.to_string()),
        }
    }

    // ---- calls -------------------------------------------------------

    /// The first stack slot no frame is using.
    fn top(&self) -> usize {
        self.frames.last().map_or(0, |f| f.base + f.closure.proto.regs as usize)
    }

    fn room(&self, base: usize, regs: usize) -> Result<()> {
        if base + regs + 300 >= CAPACITY { err(TOO_DEEP) } else { Ok(()) }
    }

    fn slot(&mut self, i: usize) -> *mut Value {
        debug_assert!(i < CAPACITY);
        // Safety: `room` keeps every index a frame uses inside the stack.
        unsafe { self.stack.at.add(i) }
    }

    /// Calls any callable value and runs it to its end.
    pub(crate) fn call_value(&mut self, f: &Value, args: &[Value]) -> Result<Value> {
        self.call_site(f, args.iter().cloned(), args.len(), None)
    }

    pub(crate) fn call_site(
        &mut self,
        f: &Value,
        args: impl Iterator<Item = Value>,
        n: usize,
        site: Option<&CallSite>,
    ) -> Result<Value> {
        check_interrupt()?;
        let s = self.top();
        self.room(s, n + 1)?;
        // Safety: the slots are above every live frame and inside the stack.
        unsafe {
            put(self.slot(s), f.clone());
            for (i, a) in args.enumerate() {
                put(self.slot(s + 1 + i), a);
            }
        }
        if self.begin(s, n, site)? {
            return match self.run(self.frames.len() - 1)? {
                Flow::Return(v) | Flow::Yield(v) => Ok(v),
            };
        }
        Ok(unsafe { take(self.slot(s)) })
    }

    /// Starts a call whose callee is at `s` with `n` arguments after it.
    /// True when a frame is ready to run. Otherwise the call is over and its
    /// result has replaced the callee.
    fn begin(&mut self, s: usize, n: usize, site: Option<&CallSite>) -> Result<bool> {
        // Safety: the caller laid the call out at these slots.
        let callee = unsafe { take(self.slot(s)) };
        if let Value::Fn(f) = callee {
            if site.is_some() || f.proto.params.len() != n {
                let args = self.args(s + 1, n);
                let bound = bind(&f.proto, args, site)?;
                for (i, a) in bound.into_iter().enumerate() {
                    unsafe { put(self.slot(s + 1 + i), a) };
                }
            }
            let regs = f.proto.regs as usize;
            self.room(s + 1, regs)?;
            if f.proto.generator {
                let mut saved: Vec<Value> = self.args(s + 1, f.proto.params.len()).into_vec();
                saved.resize(regs, Value::Nil);
                let wider = f.home.as_ref().and_then(|home| join(&self.context, home));
                let context = wider.or_else(|| self.context.clone());
                let stream = Stream::generator(f, saved, context);
                unsafe { put(self.slot(s), Value::object(stream)) };
                return Ok(false);
            }
            // Most closures are called inside the block that made them, where
            // their layers are in force already.
            let under = f.home.as_ref().and_then(|home| join(&self.context, home));
            self.frames.push(Frame { closure: f, base: s + 1, pc: 0 });
            let Some(under) = under else { return Ok(true) };
            let around = self.context.replace(under);
            let result = self.run(self.frames.len() - 1);
            self.context = around;
            let (Flow::Return(v) | Flow::Yield(v)) = result?;
            unsafe { put(self.slot(s), v) };
            return Ok(false);
        }
        let args = self.args(s + 1, n);
        let result = match &callee {
            Value::Builtin(b) => {
                let args = b.bind(args, site)?;
                (b.call)(self, &args)?
            }
            Value::Native(f) => (f.call)(self, &args)?,
            Value::Object(o) if o.as_any().is::<Layer>() => {
                let layer = o.as_any().downcast_ref::<Layer>().expect("the guard matched a layer");
                layer.with(bind(&layer.build.proto, args, site)?)
            }
            Value::Object(o) if o.as_any().is::<Function>() => {
                let f = o.as_any().downcast_ref::<Function>().expect("the guard matched a function");
                self.call_foreign(f, &args, site)?
            }
            Value::Object(o) if o.as_any().is::<Operation>() => {
                self.call_operation(callee.downcast()?, args, site)?
            }
            v => {
                let shown = self.pretty(v);
                return err(format!("{shown} is not callable"));
            }
        };
        unsafe { put(self.slot(s), result) };
        Ok(false)
    }

    fn args(&mut self, from: usize, n: usize) -> Args {
        // Safety: the caller laid out `n` values here.
        (0..n).map(|i| unsafe { take(self.slot(from + i)) }).collect()
    }

    /// The same for a method, whose receiver is at `s`.
    fn begin_method(&mut self, s: usize, name: u16, n: usize, site: Option<&CallSite>) -> Result<bool> {
        let target = unsafe { take(self.slot(s)) };
        let field = match &target {
            Value::Record(r) => match r.get(&sym::name(name)) {
                Some(f) => Some(f),
                None => return err(format!("record has no '{}'", sym::name(name))),
            },
            Value::Object(o) => match o.as_any().downcast_ref::<Namespace>() {
                Some(m) => Some(m.member(&sym::name(name))?),
                None => o.as_any().downcast_ref::<Service>().and_then(|s| s.written(&sym::name(name))),
            },
            _ => None,
        };
        if let Some(f) = field {
            unsafe { put(self.slot(s), f) };
            return self.begin(s, n, site);
        }
        let mut args = self.args(s + 1, n);
        let named: Vec<(Rc<str>, Value)> = match site {
            Some(site) => site.names.iter().cloned().zip(args.drain(site.positional..)).collect(),
            None => vec![],
        };
        let result = self.method(target, name, args, named)?;
        unsafe { put(self.slot(s), result) };
        Ok(false)
    }

    // ---- running -----------------------------------------------------

    fn release(&mut self, base: usize, regs: usize) {
        for i in base..base + regs {
            // Safety: these are the registers of a frame that is ending.
            unsafe {
                let p = self.stack.at.add(i);
                if tag(p) > PLAIN {
                    drop(take(p));
                }
            }
        }
    }

    fn unwind(&mut self, frames: usize) {
        while self.frames.len() > frames {
            if let Some(f) = self.frames.pop() {
                self.release(f.base, f.closure.proto.regs as usize);
            }
        }
    }

    /// Gives an error the line of the innermost frame a reader could go and
    /// change. A shipped package is not one.
    fn locate(&self, e: Error, floor: usize) -> Error {
        if e.line != 0 {
            return e;
        }
        let line = self.frames[floor..].iter().rev().find_map(|f| {
            let p = &f.closure.proto;
            let own = !p.native && !p.module.key.starts_with("std:");
            own.then(|| p.lines.get(f.pc.saturating_sub(1)).copied().unwrap_or(0)).filter(|l| *l != 0)
        });
        e.at(line.unwrap_or(0))
    }

    /// Runs the newest frame until it returns or yields. `floor` is how many
    /// frames lie under it.
    pub(crate) fn run(&mut self, floor: usize) -> Result<Flow> {
        if self.nested >= NESTED {
            self.unwind(floor);
            return err(TOO_DEEP);
        }
        let handlers = self.handlers.len();
        let context = self.context.clone();
        self.nested += 1;
        let result = loop {
            #[cfg(feature = "native")]
            let ran = stacker::maybe_grow(96 * 1024, 4 * 1024 * 1024, || self.exec(floor));
            #[cfg(not(feature = "native"))]
            let ran = self.exec(floor);
            let e = match ran {
                Ok(flow) => break Ok(flow),
                Err(e) => e,
            };
            if self.handlers.len() > handlers && check_interrupt().is_ok() {
                if let Some(h) = self.handlers.pop() {
                    let e = self.locate(e, h.frames - 1);
                    self.unwind(h.frames);
                    self.context = h.context;
                    self.caught.push(e);
                    if let Some(f) = self.frames.last_mut() {
                        f.pc = h.to;
                    }
                    continue;
                }
            }
            let e = self.locate(e, floor);
            self.unwind(floor);
            self.handlers.truncate(handlers);
            self.context = context;
            break Err(e);
        };
        self.nested -= 1;
        result
    }

    /// Runs a generator from where it stopped. Gives its value, or None once
    /// it has returned.
    pub(crate) fn resume(&mut self, f: &Rc<Closure>, regs: &mut Vec<Value>, pc: &mut usize) -> Result<Option<Value>> {
        let base = self.top();
        let count = regs.len();
        self.room(base, count)?;
        for (i, v) in regs.drain(..).enumerate() {
            unsafe { put(self.slot(base + i), v) };
        }
        self.frames.push(Frame { closure: f.clone(), base, pc: *pc });
        match self.run(self.frames.len() - 1)? {
            Flow::Return(_) => Ok(None),
            Flow::Yield(v) => {
                if let Some(frame) = self.frames.pop() {
                    *pc = frame.pc;
                }
                regs.extend((0..count).map(|i| unsafe { take(self.slot(base + i)) }));
                Ok(Some(v))
            }
        }
    }

    fn exec(&mut self, floor: usize) -> Result<Flow> {
        let mut proto: *const Proto;
        let mut closure: *const Closure;
        let mut code: *const Op;
        let mut regs: *mut Value;
        let mut base: usize;
        let mut pc: usize;

        // Safety, for the macros down to `cap`.
        //
        // The newest frame holds its closure and the closure its proto. So
        // `closure`, `proto` and `code` point at something alive until the
        // frame ends or another begins, and `load` follows either.
        //
        // The stack is one allocation that never moves. `room` was asked
        // for the frame's `regs` before it began, and every register,
        // constant and jump in its code is within bounds, which `verify`
        // checks in a debug build.
        //
        // A reference to a register stays good across a call back into the
        // machine, because whatever that runs uses slots above this frame.
        macro_rules! load {
            () => {{
                let f = self.frames.last().expect("a frame is running");
                closure = &*f.closure;
                proto = &*f.closure.proto;
                base = f.base;
                pc = f.pc;
                code = f.closure.proto.code.as_ptr();
                regs = self.slot(base);
            }};
        }
        macro_rules! save {
            () => {
                self.frames.last_mut().expect("a frame is running").pc = pc
            };
        }
        macro_rules! r {
            ($r:expr) => {
                unsafe { &*regs.add($r as usize) }
            };
        }
        macro_rules! dup {
            ($r:expr) => {
                copy(r!($r))
            };
        }
        macro_rules! take {
            ($r:expr) => {
                unsafe { take(regs.add($r as usize)) }
            };
        }
        macro_rules! set {
            ($d:expr, $v:expr) => {{
                let v = $v;
                unsafe { put(regs.add($d as usize), v) }
            }};
        }
        macro_rules! fail {
            ($e:expr) => {{
                save!();
                return Err($e);
            }};
        }
        macro_rules! ok {
            ($e:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(e) => fail!(e),
                }
            };
        }
        macro_rules! p {
            () => {
                unsafe { &*proto }
            };
        }
        macro_rules! k {
            ($k:expr) => {
                unsafe { (&(*proto).consts).get_unchecked($k as usize) }
            };
        }
        macro_rules! cap {
            ($i:expr) => {
                unsafe { &(&(*closure).captured)[$i as usize] }
            };
        }
        // For anything that may call back into the machine, which reads the
        // frame to find free slots and lines.
        macro_rules! slow {
            ($e:expr) => {{
                save!();
                $e?
            }};
        }
        macro_rules! arith {
            ($op:expr, $d:expr, $a:expr, $b:expr, |$x:ident, $y:ident| $e:expr) => {{
                let v = match ($a, $b) {
                    (Value::Num($x), Value::Num($y)) => Value::Num($e),
                    (a, b) => slow!(self.binary($op, a, b)),
                };
                set!($d, v)
            }};
        }
        macro_rules! divide {
            ($op:expr, $d:expr, $a:expr, $b:expr, |$x:ident, $y:ident| $e:expr) => {{
                let v = match ($a, $b) {
                    (Value::Num($x), Value::Num($y)) if *$y != 0.0 => Value::Num($e),
                    (a, b) => slow!(self.binary($op, a, b)),
                };
                set!($d, v)
            }};
        }
        macro_rules! short_jump {
            ($to:expr) => {
                pc = if $to == FAR { p!().far[&(pc as u32 - 1)] as usize } else { $to as usize }
            };
        }
        macro_rules! jump_unless {
            ($op:expr, $a:expr, $b:expr, $to:expr, |$x:ident, $y:ident| $e:expr) => {{
                let holds = match ($a, $b) {
                    (Value::Num($x), Value::Num($y)) => $e,
                    (a, b) => slow!(self.test($op, a, b)),
                };
                if !holds {
                    short_jump!($to);
                }
            }};
        }
        // The slot under the frame's base is where its caller wants the
        // result.
        macro_rules! leave {
            ($v:expr) => {{
                let v = $v;
                self.release(base, p!().regs as usize);
                self.frames.pop();
                if self.frames.len() == floor {
                    return Ok(Flow::Return(v));
                }
                unsafe { put(regs.sub(1), v) };
                load!();
            }};
        }

        load!();
        loop {
            let op = unsafe { *code.add(pc) };
            pc += 1;
            match op {
                Op::Const { d, k } => set!(d, copy(k!(k))),
                Op::Move { d, s } => set!(d, dup!(s)),
                Op::Take { d, s } => set!(d, take!(s)),
                Op::GetGlobal { d, g } => {
                    let v = p!().module.get(g);
                    if matches!(v, Value::Unset) {
                        fail!(Error::new(format!("unknown name '{}'", p!().module.name_of(g)), 0));
                    }
                    set!(d, v)
                }
                Op::SetGlobal { s, g } => {
                    if self.tracing.is_some() {
                        spoil();
                    }
                    p!().module.set(g, dup!(s))
                }
                Op::NewCell { d, s } => {
                    let v = take!(s);
                    set!(d, Value::Cell(Rc::new(RefCell::new(v))))
                }
                Op::EmptyCell { d } => set!(d, Value::Cell(Rc::new(RefCell::new(Value::Unset)))),
                Op::GetCell { d, c } => {
                    let v = ok!(read_cell(r!(c)));
                    set!(d, v)
                }
                Op::SetCell { c, s } => {
                    if self.tracing.is_some() {
                        self.trace_change(r!(c));
                    }
                    if let Value::Cell(cell) = r!(c) {
                        let v = dup!(s);
                        drop(cell.replace(v));
                    }
                }
                Op::GetCap { d, i } => set!(d, copy(cap!(i))),
                Op::GetCapCell { d, i } => {
                    let v = ok!(read_cell(cap!(i)));
                    set!(d, v)
                }
                Op::SetCapCell { i, s } => {
                    if self.tracing.is_some() {
                        self.trace_change(cap!(i));
                    }
                    if let Value::Cell(cell) = cap!(i) {
                        let v = dup!(s);
                        drop(cell.replace(v));
                    }
                }
                Op::Me { d } => {
                    let me = self.frames.last().expect("a frame is running").closure.clone();
                    set!(d, Value::Fn(me))
                }
                Op::ModuleFn { d, i } => {
                    let (globals, g) = &p!().module_fns[i as usize];
                    let v = globals.get(*g);
                    if matches!(v, Value::Unset) {
                        fail!(Error::new(format!("unknown name '{}'", globals.name_of(*g)), 0));
                    }
                    set!(d, v)
                }

                Op::Add { d, a, b } => arith!(BinOp::Add, d, r!(a), r!(b), |x, y| x + y),
                Op::Sub { d, a, b } => arith!(BinOp::Sub, d, r!(a), r!(b), |x, y| x - y),
                Op::Mul { d, a, b } => arith!(BinOp::Mul, d, r!(a), r!(b), |x, y| x * y),
                Op::Div { d, a, b } => divide!(BinOp::Div, d, r!(a), r!(b), |x, y| x / y),
                Op::Rem { d, a, b } => divide!(BinOp::Rem, d, r!(a), r!(b), |x, y| rem(*x, *y)),
                Op::AddK { d, a, k } => arith!(BinOp::Add, d, r!(a), k!(k), |x, y| x + y),
                Op::SubK { d, a, k } => arith!(BinOp::Sub, d, r!(a), k!(k), |x, y| x - y),
                Op::MulK { d, a, k } => arith!(BinOp::Mul, d, r!(a), k!(k), |x, y| x * y),
                Op::DivK { d, a, k } => divide!(BinOp::Div, d, r!(a), k!(k), |x, y| x / y),
                Op::RemK { d, a, k } => divide!(BinOp::Rem, d, r!(a), k!(k), |x, y| rem(*x, *y)),
                Op::Bin { op, d, a, b } => {
                    let v = match (op, r!(a), r!(b)) {
                        (BinOp::Lt, Value::Num(x), Value::Num(y)) => Value::Bool(x < y),
                        (BinOp::Le, Value::Num(x), Value::Num(y)) => Value::Bool(x <= y),
                        (BinOp::Gt, Value::Num(x), Value::Num(y)) => Value::Bool(x > y),
                        (BinOp::Ge, Value::Num(x), Value::Num(y)) => Value::Bool(x >= y),
                        (BinOp::Eq, Value::Num(x), Value::Num(y)) => Value::Bool(x == y),
                        (BinOp::Ne, Value::Num(x), Value::Num(y)) => Value::Bool(x != y),
                        (op, a, b) => slow!(self.binary(op, a, b)),
                    };
                    set!(d, v)
                }
                Op::Neg { d, a } => {
                    let v = match r!(a) {
                        Value::Num(x) => Value::Num(-x),
                        v => slow!(self.negate(v)),
                    };
                    set!(d, v)
                }
                Op::Not { d, a } => {
                    let v = match r!(a) {
                        Value::Bool(x) => Value::Bool(!x),
                        v => slow!(self.invert(v)),
                    };
                    set!(d, v)
                }
                Op::BitNot { d, a } => {
                    let v = slow!(self.bits("~", r!(a)));
                    set!(d, Value::Num(!v as f64))
                }
                Op::Near { d, s } => {
                    let v = slow!(self.near(r!(s), r!(s + 1), r!(s + 2)));
                    set!(d, v)
                }

                Op::Jump { to } => {
                    let to = to as usize;
                    if to < pc && STOPPING.load(Ordering::Relaxed) != 0 {
                        slow!(check_interrupt());
                    }
                    pc = to;
                }
                Op::JFalse { c, to } => {
                    let holds = match r!(c) {
                        Value::Bool(b) => *b,
                        v => slow!(self.truthy(v)),
                    };
                    if !holds {
                        pc = to as usize;
                    }
                }
                Op::JTrue { c, to } => {
                    let holds = match r!(c) {
                        Value::Bool(b) => *b,
                        v => slow!(self.truthy(v)),
                    };
                    if holds {
                        pc = to as usize;
                    }
                }
                Op::JLt { a, b, to } => jump_unless!(BinOp::Lt, r!(a), r!(b), to, |x, y| x < y),
                Op::JLe { a, b, to } => jump_unless!(BinOp::Le, r!(a), r!(b), to, |x, y| x <= y),
                Op::JGt { a, b, to } => jump_unless!(BinOp::Gt, r!(a), r!(b), to, |x, y| x > y),
                Op::JGe { a, b, to } => jump_unless!(BinOp::Ge, r!(a), r!(b), to, |x, y| x >= y),
                Op::JEq { a, b, to } => jump_unless!(BinOp::Eq, r!(a), r!(b), to, |x, y| x == y),
                Op::JNe { a, b, to } => jump_unless!(BinOp::Ne, r!(a), r!(b), to, |x, y| x != y),
                Op::JLtK { a, k, to } => jump_unless!(BinOp::Lt, r!(a), k!(k), to, |x, y| x < y),
                Op::JLeK { a, k, to } => jump_unless!(BinOp::Le, r!(a), k!(k), to, |x, y| x <= y),
                Op::JGtK { a, k, to } => jump_unless!(BinOp::Gt, r!(a), k!(k), to, |x, y| x > y),
                Op::JGeK { a, k, to } => jump_unless!(BinOp::Ge, r!(a), k!(k), to, |x, y| x >= y),
                Op::JEqK { a, k, to } => jump_unless!(BinOp::Eq, r!(a), k!(k), to, |x, y| x == y),
                Op::JNeK { a, k, to } => jump_unless!(BinOp::Ne, r!(a), k!(k), to, |x, y| x != y),
                Op::JMissing { s, to } => {
                    if matches!(r!(s), Value::Missing) {
                        pc = to as usize;
                    }
                }
                Op::JPresent { s, to } => {
                    if !matches!(r!(s), Value::Missing) {
                        pc = to as usize;
                    }
                }
                Op::JSet { s, to } => {
                    if !matches!(r!(s), Value::Unset) {
                        pc = to as usize;
                    }
                }
                Op::JUnset { s, to } => {
                    if matches!(r!(s), Value::Unset) {
                        pc = to as usize;
                    }
                }
                Op::JSettled { d, to } => match r!(d) {
                    Value::Bool(true) | Value::Dist(_) | Value::Col(_) => {}
                    v => {
                        slow!(self.truthy(v));
                        pc = to as usize;
                    }
                },
                Op::JSettledOr { d, to } => match r!(d) {
                    Value::Bool(false) | Value::Dist(_) | Value::Col(_) => {}
                    v => {
                        slow!(self.truthy(v));
                        pc = to as usize;
                    }
                },
                Op::Both { and, d, a, b } => {
                    let v = match (r!(a), r!(b)) {
                        (Value::Bool(_), Value::Bool(b)) => Value::Bool(*b),
                        (a, b) => slow!(self.both(and, a, b)),
                    };
                    set!(d, v)
                }

                Op::List { d, s, n } => {
                    let items: Vec<Value> = (0..n).map(|i| take!(s + i)).collect();
                    set!(d, Value::list(items))
                }
                Op::Tuple { d, s, n } => {
                    let items = (0..n).map(|i| take!(s + i)).collect();
                    set!(d, Value::Tuple(Rc::new(items)))
                }
                Op::Record { d, s, i } => {
                    let shape = &p!().shapes[i as usize];
                    let n = shape.names.len() as u16;
                    let values = (0..n).map(|i| take!(s + i)).collect();
                    set!(d, Value::record(shape, values))
                }
                Op::Spread { d, s, i } => {
                    let names = &p!().spreads[i as usize];
                    let items: Vec<Value> = (0..names.len()).map(|i| take!(s + i as u16)).collect();
                    let v = slow!(self.spread(names, items));
                    set!(d, v)
                }
                Op::Text { d, s, n } => {
                    save!();
                    let mut out = String::new();
                    for i in 0..n {
                        match r!(s + i) {
                            Value::Str(t) => out.push_str(t.as_str()),
                            Value::Num(n) => match crate::text::whole(*n) {
                                Some(n) => _ = write!(out, "{n}"),
                                None => out.push_str(&crate::text::number(*n)),
                            },
                            v => out.push_str(&self.pretty(v)),
                        }
                    }
                    set!(d, Value::str(out))
                }
                Op::Closure { d, i } => {
                    let made = &p!().protos[i as usize];
                    let me = || self.frames.last().expect("a frame is running").closure.clone();
                    let capture = |c: &Capture| match c {
                        Capture::Reg(reg) => dup!(*reg),
                        Capture::Outer(i) => copy(cap!(*i)),
                        Capture::Me => Value::Fn(me()),
                    };
                    let captured = made.captures.iter().map(capture).collect();
                    set!(d, Value::Fn(Closure::new(made.clone(), captured, self.home())))
                }

                Op::Field { d, s, i } => {
                    let site = &p!().fields[i as usize];
                    let v = match r!(s) {
                        Value::Record(rec) => ok!(record_field(rec, site)),
                        v => slow!(self.field(v, &site.name)),
                    };
                    set!(d, v)
                }
                Op::Index { d, a, b } => {
                    let v = match (r!(a), r!(b)) {
                        (Value::List(l), Value::Num(n)) => {
                            let l = l.borrow();
                            let i = *n as usize;
                            if i as f64 == *n && i < l.len() {
                                match &*l {
                                    List::Nums(v) => Value::Num(v[i]),
                                    List::Any(v) => copy(&v[i]),
                                }
                            } else {
                                let i = ok!(index(l.len(), r!(b)));
                                l.get(i).unwrap_or(Value::Nil)
                            }
                        }
                        (a, b) => slow!(self.item(a, b)),
                    };
                    set!(d, v)
                }
                Op::FieldAt { d, a, i } => {
                    let site = &p!().fields[i as usize];
                    let v = match r!(a) {
                        Value::Record(rec) => {
                            let held = ok!(record_field(rec, site));
                            slow!(self.item(&held, r!(a + 1)))
                        }
                        v => slow!(self.field_at(v, &site.name, r!(a + 1))),
                    };
                    set!(d, v)
                }
                Op::Slice { d, s } => {
                    let v = slow!(self.slice(r!(s), r!(s + 1), r!(s + 2)));
                    set!(d, v)
                }
                Op::Pick { d, s, spans } => {
                    let axes: Vec<Value> = (1..5).map(|i| dup!(s + i)).collect();
                    let v = slow!(self.pick(r!(s), &axes, spans));
                    set!(d, v)
                }
                Op::SetField { o, i, s } => {
                    let site = &p!().fields[i as usize];
                    let v = dup!(s);
                    slow!(self.set_field(r!(o), &site.name, v))
                }
                Op::SetIndex { o, k, s } => {
                    let v = dup!(s);
                    if self.tracing.is_some() {
                        self.trace_change(r!(o));
                    }
                    if let (Value::List(l), Value::Num(n)) = (r!(o), r!(k)) {
                        let mut l = l.borrow_mut();
                        let i = *n as usize;
                        if i as f64 == *n && i < l.len() {
                            l.set(i, v);
                            continue;
                        }
                    }
                    slow!(self.set_item(r!(o), r!(k), v))
                }
                Op::SetAtField { o, i } => {
                    let site = &p!().fields[i as usize];
                    let v = take!(o + 2);
                    slow!(self.set_at_field(r!(o), r!(o + 1), &site.name, v))
                }
                Op::SetFieldAt { o, i } => {
                    let site = &p!().fields[i as usize];
                    let v = take!(o + 2);
                    slow!(self.set_field_at(r!(o), &site.name, r!(o + 1), v))
                }
                Op::SetAtAt { o } => {
                    let v = take!(o + 3);
                    slow!(self.set_at_at(r!(o), r!(o + 1), r!(o + 2), v))
                }

                Op::CallGlobal { n, s, g } => {
                    save!();
                    check_interrupt()?;
                    if let Some(f) = p!().module.closure(g) {
                        if f.direct == Some(n) {
                            let at = base + s as usize + 1;
                            self.room(at, f.proto.regs as usize)?;
                            self.frames.push(Frame { closure: f, base: at, pc: 0 });
                            load!();
                            continue;
                        }
                        set!(s, Value::Fn(f));
                    } else {
                        let v = p!().module.get(g);
                        if matches!(v, Value::Unset) {
                            return err(format!("unknown name '{}'", p!().module.name_of(g)));
                        }
                        set!(s, v);
                    }
                    if self.begin(base + s as usize, n as usize, None)? {
                        load!();
                    }
                }
                Op::Call { s, n } => {
                    save!();
                    check_interrupt()?;
                    if self.begin(base + s as usize, n as usize, None)? {
                        load!();
                    }
                }
                Op::CallNamed { s, i } => {
                    save!();
                    let site = &p!().calls[i as usize];
                    let n = site.positional + site.names.len();
                    if self.begin(base + s as usize, n, Some(site))? {
                        load!();
                    }
                }
                Op::Method { s, name, n } => {
                    if name == sym::PUSH && n == 1 {
                        if let Value::List(l) = r!(s) {
                            if self.tracing.is_some() {
                                self.trace_change(r!(s));
                            }
                            let v = take!(s + 1);
                            l.borrow_mut().push(v);
                            set!(s, Value::Nil);
                            continue;
                        }
                    }
                    save!();
                    if self.begin_method(base + s as usize, name, n as usize, None)? {
                        load!();
                    }
                }
                Op::MethodNamed { s, i } => {
                    save!();
                    let site = &p!().calls[i as usize];
                    let n = site.positional + site.names.len();
                    if self.begin_method(base + s as usize, site.name, n, Some(site))? {
                        load!();
                    }
                }
                Op::Return { s } => leave!(take!(s)),
                Op::ReturnNil => leave!(Value::Nil),
                Op::Yield { s } => {
                    save!();
                    return Ok(Flow::Yield(dup!(s)));
                }
                Op::Guard => {
                    if self.tracing.is_some() {
                        ok!(untraceable())
                    }
                    if self.context.is_some() || cfg!(not(feature = "native")) {
                        let (native, needs) = &p!().guards[0];
                        ok!(self.guard(native, needs))
                    }
                }
                Op::CallNative { d, i } => {
                    let n = p!().params.len();
                    let args = unsafe { std::slice::from_raw_parts(regs, n) };
                    if self.tracing.is_some() && !PURE.contains(&&*p!().module.key) {
                        ok!(untraceable())
                    }
                    let v = slow!((p!().natives[i as usize])(self, args));
                    set!(d, v)
                }

                Op::Iter { s } => {
                    if let Some(v) = slow!(self.iterable(r!(s))) {
                        set!(s, v);
                    }
                    // The body may push to what it walks. The loop covers what
                    // was there when it began, as a method does.
                    let end = match r!(s) {
                        Value::List(l) => l.borrow().len() as f64,
                        Value::Table(t) => t.borrow().len() as f64,
                        _ => f64::INFINITY,
                    };
                    set!(s + 1, Value::Num(0.0));
                    set!(s + 2, Value::Num(end))
                }
                Op::Next { s, d, to } => {
                    let (Value::Num(n), Value::Num(end)) = (r!(s + 1), r!(s + 2)) else {
                        unreachable!("Iter left a position and an end here")
                    };
                    let (n, end) = (*n, *end);
                    if n >= end {
                        short_jump!(to);
                        continue;
                    }
                    let i = n as usize;
                    let v = match r!(s) {
                        Value::List(l) => match &*l.borrow() {
                            List::Nums(v) => v.get(i).map(|n| Value::Num(*n)),
                            List::Any(v) => v.get(i).map(copy),
                        },
                        Value::Str(t) => t.as_str().as_bytes().get(i).map(|b| self.letters[*b as usize].clone()),
                        Value::Table(t) => {
                            let t = t.borrow();
                            (i < t.len()).then(|| t.row(i))
                        }
                        Value::Col(c) => (i < c.len()).then(|| c.at(i)),
                        v => slow!(self.next(v)),
                    };
                    match v {
                        Some(v) => {
                            set!(s + 1, Value::Num(n + 1.0));
                            set!(d, v)
                        }
                        None => short_jump!(to),
                    }
                }
                Op::RangeIter { s, n } => {
                    let bounds: Args = (0..n as u16).map(|i| dup!(s + i)).collect();
                    let (start, stop, step) = slow!(self.range_bounds(&bounds));
                    set!(s, Value::Num(start));
                    set!(s + 1, Value::Num(stop));
                    set!(s + 2, Value::Num(step))
                }
                Op::RangeNext { s, d, to } => {
                    let (Value::Num(at), Value::Num(stop), Value::Num(step)) = (r!(s), r!(s + 1), r!(s + 2)) else {
                        unreachable!("RangeIter left three numbers here")
                    };
                    let (at, step) = (*at, *step);
                    if if step > 0.0 { at < *stop } else { at > *stop } {
                        set!(s, Value::Num(at + step));
                        set!(d, Value::Num(at))
                    } else {
                        short_jump!(to);
                    }
                }

                Op::TryField { d, s, i } => {
                    let name = &p!().fields[i as usize].name;
                    let v = match r!(s) {
                        Value::Record(rec) => rec.get(name),
                        _ => None,
                    };
                    set!(d, v.unwrap_or(Value::Unset))
                }
                Op::ListFits { d, s, n } => {
                    let fits = matches!(r!(s), Value::List(l) if l.borrow().len() == n as usize);
                    set!(d, Value::Bool(fits))
                }
                Op::ListAtLeast { d, s, n } => {
                    let fits = matches!(r!(s), Value::List(l) if l.borrow().len() >= n as usize);
                    set!(d, Value::Bool(fits))
                }
                Op::TupleFits { d, s, n } => {
                    let fits = matches!(r!(s), Value::Tuple(t) if t.len() == n as usize);
                    set!(d, Value::Bool(fits))
                }
                Op::Element { d, s, n } => {
                    let v = match r!(s) {
                        Value::List(l) => l.borrow().get(n as usize),
                        Value::Tuple(t) => t.get(n as usize).cloned(),
                        _ => None,
                    };
                    set!(d, v.unwrap_or(Value::Nil))
                }
                Op::RestOfList { d, s, n } => {
                    let rest = match r!(s) {
                        Value::List(l) => l.borrow().to_values().split_off(n as usize),
                        _ => vec![],
                    };
                    set!(d, Value::list(rest))
                }
                Op::RestOfRecord { d, s, i } => {
                    let named = &p!().spreads[i as usize];
                    let v = match r!(s) {
                        Value::Record(rec) => rest_of_record(rec, named),
                        v => v.clone(),
                    };
                    set!(d, v)
                }
                Op::WantRecord { s } => {
                    if !matches!(r!(s), Value::Record(_)) {
                        save!();
                        let shown = self.pretty(r!(s));
                        return err(format!("cannot destructure {shown} as a record"));
                    }
                }
                Op::WantList { s, n, rest } => slow!(self.want_list(r!(s), n as usize, rest)),
                Op::WantTuple { s, n } => {
                    if !matches!(r!(s), Value::Tuple(t) if t.len() == n as usize) {
                        save!();
                        let shown = self.pretty(r!(s));
                        return err(format!("cannot destructure {shown} as a tuple"));
                    }
                }
                Op::NoArm { s } => {
                    save!();
                    let shown = self.pretty(r!(s));
                    return err(format!("no arm matched {shown}"));
                }

                Op::Cast { d, s, i } => {
                    let v = slow!(self.cast(r!(s), &p!().casts[i as usize]));
                    set!(d, v)
                }
                Op::Annotate { s, i } => {
                    if let Some(v) = slow!(self.annotate(r!(s), &p!().casts[i as usize])) {
                        set!(s, v)
                    }
                }
                Op::CastPair { d, s, i } => {
                    let (good, issues) = slow!(self.cast_pair(r!(s), &p!().casts[i as usize]));
                    set!(d, good);
                    set!(d + 1, issues)
                }

                Op::Assert { s, i } => {
                    if !slow!(self.truthy(r!(s))) {
                        let [whole, part, _] = &p!().texts[i as usize];
                        let more = if part.is_empty() { String::new() } else { format!("\n  {part} is false") };
                        return err(format!("{whole}{more}"));
                    }
                }
                Op::AssertCompare { op, s, i } => {
                    let v = slow!(self.binary(op, r!(s), r!(s + 1)));
                    if !slow!(self.truthy(&v)) {
                        return Err(self.unequal(&p!().texts[i as usize][0], r!(s), r!(s + 1)));
                    }
                }
                Op::AssertNear { s, i } => {
                    let v = slow!(self.near(r!(s), r!(s + 1), r!(s + 2)));
                    if !slow!(self.truthy(&v)) {
                        let whole = &p!().texts[i as usize][0];
                        return Err(match crate::media::difference(r!(s), r!(s + 1), r!(s + 2)) {
                            Some(detail) => Error::new(format!("{whole}\n{detail}"), 0),
                            None => self.unequal(whole, r!(s), r!(s + 1)),
                        });
                    }
                }
                Op::AssertNot { s, i } => {
                    let v = slow!(self.invert(r!(s)));
                    if !slow!(self.truthy(&v)) {
                        let [whole, part, _] = &p!().texts[i as usize];
                        let shown = self.pretty(r!(s));
                        return err(format!("{whole}\n  {part} is {shown}"));
                    }
                }
                Op::DidNotFail => fail!(Error::new("this block was expected to fail, and did not", 0)),
                Op::Hole => fail!(Error::new("cannot run a program with a typed hole", 0)
                    .hint("`monty lint` lists what fits here")),
                Op::Try { to } => {
                    self.handlers.push(Handler {
                        frames: self.frames.len(),
                        to: to as usize,
                        context: self.context.clone(),
                    });
                }
                Op::Untry => {
                    self.handlers.pop();
                }
                Op::Forget => {
                    self.caught.pop();
                }
                Op::Rethrow => {
                    save!();
                    return Err(self.caught.pop().unwrap_or_else(|| Error::new("the test failed", 0)));
                }

                Op::Use { i } => {
                    let (module, g) = &p!().uses[i as usize];
                    let alias = p!().module.name_of(*g);
                    let held = p!().module.get(*g);
                    match held.downcast::<Service>() {
                        // What a derive wrote for a service lives behind it.
                        Ok(s) if !s.host => {
                            s.derived.replace(Some(module.clone()));
                        }
                        _ => p!().module.set(*g, Value::object(Namespace::new(alias, module.clone()))),
                    }
                }
                Op::Foreign { i } => slow!(self.foreign(&p!().module, &p!().foreign[i as usize])),
                Op::Service { d, i } => {
                    let service = Service::new(&p!().services[i as usize], &p!().module);
                    set!(d, Value::object(service))
                }
                Op::Layer { d, i } => {
                    let layer = ok!(Layer::new(&p!().layers[i as usize], r!(d)));
                    set!(d, Value::object(layer))
                }
                Op::Provide { s } => slow!(self.provide(r!(s))),
                Op::Unprovide { n } => self.unprovide(n),
            }
        }
    }

    // ---- what the loop leaves to others ------------------------------

    /// A comparison that decides a jump, for anything but two numbers.
    #[inline(never)]
    fn test(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<bool> {
        let lifts = |v: &Value| matches!(v, Value::Dist(_) | Value::Col(_));
        let traced = matches!(a, Value::Sym(_)) || matches!(b, Value::Sym(_));
        if matches!(op, BinOp::Eq | BinOp::Ne) && !lifts(a) && !lifts(b) && !traced {
            return Ok(eq(a, b) == (op == BinOp::Eq));
        }
        let v = self.binary(op, a, b)?;
        self.truthy(&v)
    }

    fn unequal(&mut self, whole: &str, a: &Value, b: &Value) -> Error {
        let (a, b) = (self.present(a), self.present(b));
        Error::new(format!("{whole}\n  left:  {a}\n  right: {b}"), 0)
    }

    fn spread(&mut self, names: &[Item], items: Vec<Value>) -> Result<Value> {
        let mut fields: indexmap::IndexMap<Rc<str>, Value> = Default::default();
        for (name, value) in names.iter().zip(items) {
            match (name, value) {
                (Item::Field(name), value) => {
                    fields.insert(name.clone(), value);
                }
                (Item::Spread(listed), Value::Record(r)) => {
                    let values = r.values.borrow();
                    let known = |name: &Rc<str>| match listed {
                        Some(l) => Rc::ptr_eq(l, &r.shape) || l.names.contains(name),
                        None => true,
                    };
                    let held = r.shape.names.iter().zip(values.iter()).filter(|(name, _)| known(name));
                    fields.extend(held.map(|(name, value)| (name.clone(), value.clone())));
                }
                (Item::Spread(_), v) => {
                    let shown = self.pretty(&v);
                    return err(format!("can only spread a record, got {shown}"));
                }
            }
        }
        let (names, values): (Vec<_>, Vec<_>) = fields.into_iter().unzip();
        Ok(Value::record(&Shape::new(&names), values))
    }

    fn want_list(&mut self, v: &Value, n: usize, rest: bool) -> Result<()> {
        let Value::List(l) = v else {
            let shown = self.pretty(v);
            return err(format!("cannot destructure {shown} as a list"));
        };
        let len = l.borrow().len();
        if !rest && len != n {
            return err(format!("cannot destructure a list of {len} into {n} names"));
        }
        if rest && len < n {
            return err(format!("cannot destructure a list of {len} into at least {n} names"));
        }
        Ok(())
    }

    /// What a loop should walk in place of `v`, or None when it is `v`.
    fn iterable(&mut self, v: &Value) -> Result<Option<Value>> {
        match v {
            Value::List(_) | Value::Table(_) | Value::Col(_) => Ok(None),
            Value::Str(s) if s.is_ascii() => Ok(None),
            Value::Str(s) => Ok(Some(Value::list(s.as_str().chars().map(|c| self.letter(c)).collect()))),
            // The keys as they are now, so that the loop may write to it.
            Value::Map(m) => Ok(Some(Value::list(m.borrow().keys().map(|k| k.0.clone()).collect()))),
            Value::Set(s) => Ok(Some(Value::list(s.borrow().iter().map(|k| k.0.clone()).collect()))),
            Value::Object(o) if o.as_any().is::<Stream>() => Ok(None),
            v => {
                let shown = self.pretty(v);
                err(format!("cannot loop over {shown}"))
            }
        }
    }

    pub(crate) fn range_bounds(&mut self, args: &[Value]) -> Result<(f64, f64, f64)> {
        let nums = args.iter().map(Value::as_num).collect::<Result<Vec<f64>>>();
        let (start, stop, step) = match nums.as_deref() {
            Ok([stop]) => (0.0, *stop, 1.0),
            Ok([start, stop]) => (*start, *stop, 1.0),
            Ok([start, stop, step]) => (*start, *stop, *step),
            _ => return err("range wants whole bounds"),
        };
        if start.fract() != 0.0 || stop.fract() != 0.0 {
            return err("range wants whole bounds");
        }
        if step == 0.0 || step.fract() != 0.0 {
            let got = crate::text::number(step);
            let wrong = Error::new(format!("range wants a whole step other than 0, got {got}"), 0);
            return Err(if step == 0.0 { wrong } else { wrong.hint(format!("range(n).map(fn(i) => i * {got})")) });
        }
        Ok((start, stop, step))
    }

    // ---- fields and items --------------------------------------------

    pub(crate) fn field(&mut self, v: &Value, name: &str) -> Result<Value> {
        match v {
            Value::Record(r) => r.get(name).ok_or_else(|| Error::new(format!("record has no field '{name}'"), 0)),
            Value::Dist(d) => self.dist_field(v, d, name),
            Value::Table(t) => {
                let t = t.borrow();
                match t.shape.index(name).and_then(|i| t.cols.get(i)) {
                    Some(c) => Ok(Value::Col(Rc::new(c.clone()))),
                    None if t.is_empty() => Ok(Value::Col(Rc::new(Col::from(vec![])))),
                    None => err(format!("the table has no column '{name}'")),
                }
            }
            Value::Object(o) => {
                if let Some(m) = o.as_any().downcast_ref::<Namespace>() {
                    return m.member(name);
                }
                if o.as_any().is::<Service>() {
                    return self.operation(v, name);
                }
                match o.attr(name) {
                    Some(v) => Ok(v),
                    None => err(format!("{} has no field '{name}'", o.type_name())),
                }
            }
            v => {
                let shown = self.pretty(v);
                err(format!("{shown} has no field '{name}'"))
            }
        }
    }

    pub(crate) fn item(&mut self, v: &Value, key: &Value) -> Result<Value> {
        match v {
            Value::List(l) => {
                let l = l.borrow();
                Ok(l.get(index(l.len(), key)?).unwrap_or(Value::Nil))
            }
            Value::Tuple(t) => Ok(t[index(t.len(), key)?].clone()),
            Value::Dist(d) => self.dist_item(v, d, key),
            Value::Str(s) => {
                let i = index(s.len(), key)?;
                if s.is_ascii() {
                    return Ok(self.letters[s.as_str().as_bytes()[i] as usize].clone());
                }
                Ok(self.letter(s.slice(i, i + 1).chars().next().expect("one character")))
            }
            Value::Map(m) => {
                let k = self.key(key)?;
                let found = m.borrow().get(&k).cloned();
                found.map_or_else(
                    || {
                        let shown = self.pretty(key);
                        err(format!("the map has no key {shown}"))
                    },
                    Ok,
                )
            }
            Value::Record(_) => match key {
                Value::Str(s) => self.field(v, s.as_str()),
                key => {
                    let shown = self.pretty(key);
                    err(format!("record has no field {shown}"))
                }
            },
            Value::Col(c) => match key {
                Value::Col(mask) => Ok(Value::Col(Rc::new(c.gather(&spots(mask, c.len())?)))),
                key => Ok(c.at(index(c.len(), key)?)),
            },
            Value::Table(t) => {
                let t = t.borrow();
                match key {
                    Value::Col(mask) => {
                        let kept = spots(mask, t.len())?;
                        Ok(table(t.each_col(|c| c.gather(&kept))))
                    }
                    key => Ok(t.row(index(t.len(), key)?)),
                }
            }
            v => {
                if let Some(part) = self.crop(v, key)? {
                    return Ok(part);
                }
                let shown = self.pretty(v);
                err(format!("cannot index {shown}"))
            }
        }
    }

    fn field_at(&mut self, v: &Value, name: &str, key: &Value) -> Result<Value> {
        if let (Value::Table(t), false) = (v, matches!(key, Value::Col(_))) {
            let t = t.borrow();
            if let Some(c) = t.shape.index(name).and_then(|i| t.cols.get(i)) {
                return Ok(c.at(index(t.len(), key)?));
            }
        }
        let held = self.field(v, name)?;
        self.item(&held, key)
    }

    fn slice(&mut self, v: &Value, start: &Value, stop: &Value) -> Result<Value> {
        if !matches!(v, Value::List(_) | Value::Str(_) | Value::Table(_) | Value::Col(_)) {
            if let Some(part) = self.stretch(v, start, stop)? {
                return Ok(part);
            }
            if let Value::Object(o) = v {
                if let Some(len) = o.places() {
                    let (a, b) = self.cut(start, stop, len)?;
                    if let Some(part) = o.part(a, b) {
                        return Ok(part);
                    }
                }
            }
            let shown = self.pretty(v);
            return err(format!("cannot slice {shown}"));
        }
        Ok(match v {
            Value::List(l) => {
                let l = l.borrow();
                let (a, b) = self.cut(start, stop, l.len())?;
                match &*l {
                    List::Nums(v) => Value::nums(v[a..b].to_vec()),
                    List::Any(v) => Value::list(v[a..b].to_vec()),
                }
            }
            Value::Str(s) => {
                let len = s.len();
                let (a, b) = self.cut(start, stop, len)?;
                Value::str(s.slice(a, b))
            }
            Value::Table(t) => {
                let t = t.borrow();
                let (a, b) = self.cut(start, stop, t.len())?;
                table(t.each_col(|c| c.range(a, b)))
            }
            Value::Col(c) => {
                let (a, b) = self.cut(start, stop, c.len())?;
                Value::Col(Rc::new(c.range(a, b)))
            }
            _ => Value::Nil,
        })
    }

    /// The positions a slice covers. A bound past an end clamps to it.
    pub(crate) fn cut(&mut self, start: &Value, stop: &Value, len: usize) -> Result<(usize, usize)> {
        let clamp = |b: f64| (if b < 0.0 { b + len as f64 } else { b }).clamp(0.0, len as f64) as usize;
        let a = self.slice_bound(start)?.map_or(0, clamp);
        let b = self.slice_bound(stop)?.map_or(len, clamp);
        Ok((a, b.max(a)))
    }

    fn slice_bound(&mut self, v: &Value) -> Result<Option<f64>> {
        match v {
            Value::Nil => Ok(None),
            Value::Num(n) if n.fract() == 0.0 => Ok(Some(*n)),
            v => {
                let shown = self.pretty(v);
                err(format!("a slice bound must be a whole number, got {shown}"))
            }
        }
    }

    fn set_field(&mut self, v: &Value, name: &str, value: Value) -> Result<()> {
        if self.tracing.is_some() {
            self.trace_change(v);
        }
        match v {
            Value::Record(r) => match r.shape.index(name) {
                Some(i) => {
                    let old = std::mem::replace(&mut r.values.borrow_mut()[i], value);
                    drop(old);
                    Ok(())
                }
                None => err(format!("record has no field '{name}'")),
            },
            Value::Table(t) => put_column(&mut t.borrow_mut(), name, &value, false),
            v => {
                if let Value::Object(o) = v {
                    if let Some(m) = o.as_any().downcast_ref::<Namespace>() {
                        return err(format!("cannot assign into the module '{}'", m.alias));
                    }
                }
                let shown = self.pretty(v);
                err(format!("cannot assign into {shown}"))
            }
        }
    }

    fn set_item(&mut self, v: &Value, key: &Value, value: Value) -> Result<()> {
        if self.tracing.is_some() {
            self.trace_change(v);
        }
        match v {
            Value::List(l) => {
                let mut l = l.borrow_mut();
                let i = index(l.len(), key)?;
                l.set(i, value);
                Ok(())
            }
            Value::Map(m) => {
                let k = self.key(key)?;
                let old = m.borrow_mut().insert(k, value);
                drop(old);
                Ok(())
            }
            Value::Table(t) => {
                let i = index(t.borrow().len(), key)?;
                let Value::Record(row) = &value else {
                    let shown = self.pretty(&value);
                    return err(format!("a table's row is a record, got {shown}"));
                };
                let t = &mut *t.borrow_mut();
                let row = row_values(&t.shape, row)?;
                t.cols.iter_mut().zip(row).for_each(|(c, v)| c.put(i, v));
                Ok(())
            }
            Value::Record(_) if matches!(key, Value::Str(_)) => {
                let name = key.as_str()?.to_string();
                self.set_field(v, &name, value)
            }
            v => {
                let shown = self.pretty(v);
                err(format!("cannot assign into {shown}"))
            }
        }
    }

    fn set_at_field(&mut self, v: &Value, key: &Value, name: &str, value: Value) -> Result<()> {
        if let Value::Table(t) = v {
            if self.tracing.is_some() {
                self.trace_change(v);
            }
            return put_cell(&mut t.borrow_mut(), name, key, value);
        }
        let held = self.item(v, key)?;
        self.set_field(&held, name, value)
    }

    fn set_field_at(&mut self, v: &Value, name: &str, key: &Value, value: Value) -> Result<()> {
        if let Value::Table(t) = v {
            if self.tracing.is_some() {
                self.trace_change(v);
            }
            return put_cell(&mut t.borrow_mut(), name, key, value);
        }
        let held = self.field(v, name)?;
        self.set_item(&held, key, value)
    }

    fn set_at_at(&mut self, v: &Value, first: &Value, second: &Value, value: Value) -> Result<()> {
        if let (Value::Table(t), Value::Str(name)) = (v, second) {
            if self.tracing.is_some() {
                self.trace_change(v);
            }
            return put_cell(&mut t.borrow_mut(), name.as_str(), first, value);
        }
        let held = self.item(v, first)?;
        self.set_item(&held, second, value)
    }

    /// A value as a map key.
    pub(crate) fn key(&mut self, v: &Value) -> Result<crate::value::Key> {
        crate::value::Key::new(v.clone()).map_err(|_| {
            let shown = self.pretty(v);
            Error::new(format!("{shown} cannot be a key"), 0)
                .hint("a key is a number, a string, a bool, a duration or a tuple of those")
        })
    }

    pub(crate) fn emit(&mut self, text: &str) {
        if self.tracing.is_some() {
            return spoil();
        }
        match self.captured.last_mut() {
            Some(out) => out.push_str(text),
            #[cfg(not(feature = "native"))]
            None => crate::host::print(text),
            #[cfg(feature = "native")]
            None => {
                use std::io::Write;
                // A reader that has gone away wants no more, and a program
                // piped into `head` should end there without a complaint.
                if std::io::stdout().lock().write_all(text.as_bytes()).is_err() {
                    std::process::exit(0);
                }
            }
        }
    }
}

fn read_cell(v: &Value) -> Result<Value> {
    let Value::Cell(c) = v else { return Ok(v.clone()) };
    match &*c.borrow() {
        Value::Unset => err("this name is used before it has a value"),
        v => Ok(v.clone()),
    }
}

#[inline(always)]
fn record_field(rec: &Rc<Record>, site: &FieldSite) -> Result<Value> {
    let shape = Rc::as_ptr(&rec.shape) as usize;
    if site.seen.get() != shape {
        match rec.shape.index(&site.name) {
            Some(i) => {
                site.seen.set(shape);
                site.slot.set(i as u32);
            }
            None => return err(format!("record has no field '{}'", site.name)),
        }
    }
    let values = rec.values.borrow();
    Ok(copy(&values[site.slot.get() as usize]))
}

fn rest_of_record(r: &Record, named: &[Item]) -> Value {
    let taken = |n: &Rc<str>| named.iter().any(|m| matches!(m, Item::Field(m) if m == n));
    let values = r.values.borrow();
    let kept = r.shape.names.iter().zip(values.iter()).filter(|(n, _)| !taken(n));
    let (names, values): (Vec<_>, Vec<_>) = kept.map(|(n, v)| (n.clone(), v.clone())).unzip();
    Value::record(&Shape::new(&names), values)
}

/// The position a key names, counting from the end when it is negative.
pub(crate) fn index(len: usize, key: &Value) -> Result<usize> {
    let n = match key {
        Value::Num(n) if n.fract() == 0.0 => *n,
        _ => return err("list index must be a whole number"),
    };
    let at = if n < 0.0 { n + len as f64 } else { n };
    if at < 0.0 || at >= len as f64 {
        return err(format!("index {n:.0} out of range for length {len}"));
    }
    Ok(at as usize)
}

/// The rows a column picks. One of bools keeps those where it is true, and
/// one of numbers names them in any order.
fn spots(mask: &Col, len: usize) -> Result<Vec<usize>> {
    match mask {
        Col::Num(v) => {
            let spot = |n: &f64| {
                let at = if *n < 0.0 { n + len as f64 } else { *n };
                if n.fract() != 0.0 || at < 0.0 || at >= len as f64 {
                    return err(format!("index {} out of range for length {len}", crate::text::number(*n)));
                }
                Ok(at as usize)
            };
            v.iter().map(spot).collect()
        }
        mask if mask.is_empty() => Ok(vec![]),
        mask if mask.len() != len => err(format!("the mask has {} values for {len} rows", mask.len())),
        Col::Bool(v) => Ok(v.iter().enumerate().filter(|(_, keep)| **keep).map(|(i, _)| i).collect()),
        _ => err("a mask is a column of bools"),
    }
}

pub(crate) fn table(t: Table) -> Value {
    Value::Table(Rc::new(RefCell::new(t)))
}

fn put_cell(t: &mut Table, name: &str, key: &Value, value: Value) -> Result<()> {
    let i = index(t.len(), key)?;
    let Some(c) = t.shape.index(name) else { return err(format!("the table has no column '{name}'")) };
    t.cols[c].put(i, value);
    Ok(())
}

/// Adds or replaces a whole column. With `start`, a table that has none
/// takes one of any length.
pub(crate) fn put_column(t: &mut Table, name: &str, value: &Value, start: bool) -> Result<()> {
    let col = match value {
        Value::Col(c) => (**c).clone(),
        v => Col::from(v.to_values()?),
    };
    if !(start && t.cols.is_empty()) && col.len() != t.len() {
        return err(format!("the table has {} rows and the new '{name}' has {}", t.len(), col.len()));
    }
    if t.cols.is_empty() {
        t.shape = Shape::new(&[name]);
        t.cols = vec![col];
        return Ok(());
    }
    match t.shape.index(name) {
        Some(i) => t.cols[i] = col,
        None => {
            let mut names = t.shape.names.clone();
            names.push(name.into());
            t.shape = Shape::new(&names);
            t.cols.push(col);
        }
    }
    Ok(())
}

/// A row's values in the table's order. Anything else in the row is left.
pub(crate) fn row_values(shape: &Shape, row: &Record) -> Result<Vec<Value>> {
    let value = |n: &Rc<str>| row.get(n).ok_or_else(|| Error::new(format!("record has no field '{n}'"), 0));
    shape.names.iter().map(value).collect()
}

/// Lines arguments up with parameters. One left out is `Unset`, which the
/// function's own code replaces with its default.
pub(crate) fn bind(proto: &Proto, args: Args, site: Option<&CallSite>) -> Result<Args> {
    let positional = site.map_or(args.len(), |s| s.positional);
    let (name, params) = (&proto.name, &proto.params);
    if positional > params.len() {
        let counting = if site.is_some_and(|s| s.piped) { ", counting the piped value" } else { "" };
        return err(format!("{name} wants at most {} arguments, got {positional}{counting}", params.len()));
    }
    let mut out: Args = params.iter().map(|_| Value::Unset).collect();
    let mut args = args.into_iter();
    for (slot, a) in out.iter_mut().zip(args.by_ref().take(positional)) {
        *slot = a;
    }
    for (key, a) in site.map_or(&[][..], |s| &s.names).iter().zip(args) {
        let Some(at) = params.iter().position(|p| p.name == *key) else {
            return err(format!("{name} has no parameter '{key}'"));
        };
        if !matches!(out[at], Value::Unset) {
            return err(format!("parameter '{key}' is given twice"));
        }
        out[at] = a;
    }
    for (i, (p, v)) in params.iter().zip(&out).enumerate() {
        if matches!(v, Value::Unset) && !p.optional {
            let which = if p.name.is_empty() { (i + 1).to_string() } else { format!("'{}'", p.name) };
            return err(format!("{name} is missing argument {which}"));
        }
    }
    Ok(out)
}

impl Host for Machine {
    fn call(&mut self, f: &Value, args: &[Value]) -> Result<Value> {
        // Whoever called may show the error, and the mark means nothing there.
        self.call_value(f, args).map_err(|mut e| {
            if e.line == LINELESS {
                e.line = 0;
            }
            e
        })
    }

    fn random(&mut self) -> f64 {
        if self.tracing.is_some() {
            spoil();
            return 0.5;
        }
        self.rng.random()
    }

    fn samples(&self) -> usize {
        self.samples
    }

    fn print(&mut self, text: &str) {
        self.emit(text);
    }

    fn next(&mut self, stream: &Value) -> Result<Option<Value>> {
        let Value::Object(o) = stream else { return err("only a stream has a next element") };
        match o.as_any().downcast_ref::<Stream>() {
            Some(s) => self.pull(s),
            None => err("only a stream has a next element"),
        }
    }

    fn op(&mut self, service: &str, op: &str, args: &[Value]) -> Result<Value> {
        self.world(service, op, args)
    }

    fn provided(&self, service: &str) -> bool {
        self.provides(service)
    }

    fn draw(&mut self, d: &Dist) -> DistSamples {
        self.drawn(d)
    }

    fn each_by(
        &mut self,
        args: &[Value],
        rule: Option<Rule>,
        f: &mut dyn FnMut(f64, f64) -> Result<f64>,
    ) -> Result<Value> {
        if self.tracing.is_none() && !args.iter().any(|a| matches!(a, Value::Dist(_))) {
            return columns_or_numbers(args, f);
        }
        let mut one = |m: &mut Machine, x: &Value, y: &Value| {
            if !matches!((x, y), (Value::Num(_), Value::Num(_))) && m.tracing.is_some() {
                return match rule {
                    Some(Rule::One(r)) => m.trace_one(r, x),
                    Some(Rule::Two(r)) => m.trace_two(r, x, y),
                    None => untraceable(),
                };
            }
            f(x.as_num()?, y.as_num()?).map(Value::Num)
        };
        if args.iter().any(|a| matches!(a, Value::Dist(_))) {
            let two = args.len() > 1;
            return self.lift_with(&args[0], args.get(1), &mut |m, x, y| {
                if two { one(m, x, y) } else { one(m, x, &Value::Num(0.0)) }
            });
        }
        over_columns(args, &mut |x, y| one(self, x, y))
    }

    fn trace(&mut self, f: &Value, at: &[f64], args: &mut dyn FnMut(&[Value]) -> Vec<Value>) -> Option<Traced> {
        self.write_down(f, at, args)
    }

    fn tracing(&self) -> bool {
        self.tracing.is_some()
    }

    fn known(&mut self, v: &Value) -> Result<f64> {
        self.trace_known(v)
    }

    fn apply1(&mut self, f: &'static Func1, a: &Value) -> Result<Value> {
        self.trace_one(f, a)
    }

    fn apply2(&mut self, f: &'static Func2, a: &Value, b: &Value) -> Result<Value> {
        self.trace_two(f, a, b)
    }

    fn apply_block(&mut self, f: Arc<dyn Block>, args: &[Value], outs: usize) -> Result<Vec<Value>> {
        self.trace_block(f, args, outs)
    }

    fn compare(&mut self, op: BinOp, a: &Value, b: &Value) -> Result<bool> {
        self.binary(op, a, b)?.as_bool()
    }

    fn law(&mut self, family: &'static dyn Family, params: &[Value]) -> Result<Value> {
        self.family(family, params)
    }
}
