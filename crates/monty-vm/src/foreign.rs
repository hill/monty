//! `foreign` blocks: how a monty value becomes a C argument and back.
//!
//! The declaration is all anybody knows about the library, so a wrong one is
//! as dangerous here as it is in C. Everything else is checked: a value that
//! does not fit its declared type is an error before the call is made.

use crate::code::{CallSite, ForeignCode, Globals};
use crate::machine::Machine;
use crate::value::{Object, Shape};
use crate::{Error, Result, Value};
use libffi::low::CodePtr;
use libffi::middle::{Cif, Closure, Type};
use monty_syntax::ast::{CType, ForeignDecl};
use std::any::Any;
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::rc::Rc;

/// Past this a num cannot hold every integer, so a result would be quietly
/// wrong.
const SAFE_INTEGER: u64 = 1 << 53;

/// An address, which monty can pass around and test for null.
pub struct Pointer(pub usize);

impl Object for Pointer {
    fn type_name(&self) -> &str {
        "ptr"
    }

    fn present(&self) -> String {
        if self.0 == 0 { "<ptr null>".into() } else { format!("<ptr {:#x}>", self.0) }
    }

    fn equals(&self, other: &dyn Object) -> bool {
        other.as_any().downcast_ref::<Pointer>().is_some_and(|p| p.0 == self.0)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A slot the size of a pointer, for a C function that writes its result
/// through an argument.
#[derive(Default)]
pub struct Slot(Cell<usize>);

impl Slot {
    pub fn pointer(&self) -> Value {
        Value::object(Pointer(self.0.get()))
    }

    pub fn text(&self) -> Result<Value> {
        text(self.0.get(), "cell_str")
    }
}

impl Object for Slot {
    fn type_name(&self) -> &str {
        "cell"
    }

    fn present(&self) -> String {
        format!("<cell {:#x}>", self.0.get())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// One C function, ready to call.
pub struct Function {
    name: Rc<str>,
    params: Vec<(String, CType)>,
    ret: CType,
    cif: Cif,
    code: CodePtr,
}

impl Object for Function {
    fn type_name(&self) -> &str {
        "fn"
    }

    fn present(&self) -> String {
        format!("<fn {}>", self.name)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

fn text(at: usize, name: &str) -> Result<Value> {
    if at == 0 {
        return Ok(Value::Missing);
    }
    // Safety: the declaration says this address is a C string.
    let bytes = unsafe { CStr::from_ptr(at as *const c_char) };
    match bytes.to_str() {
        Ok(s) => Ok(Value::str(s)),
        Err(_) => err(format!("{name} gave back text that is not UTF-8")),
    }
}

fn c_type(t: &CType) -> Result<Type> {
    Ok(match t {
        CType::Callback(..) => Type::pointer(),
        CType::Struct(_, fields) => Type::structure(fields.iter().map(|(_, t)| c_type(t)).collect::<Result<Vec<_>>>()?),
        CType::Scalar(s) => match s.as_str() {
            "i32" => Type::i32(),
            "i64" => Type::i64(),
            "f64" => Type::f64(),
            "cstr" | "ptr" | "out" => Type::pointer(),
            "nil" => Type::void(),
            _ => return err(format!("'{s}' is not a C type")),
        },
    })
}

/// How many bytes a type takes. Each is aligned to its own size, and a
/// struct to its widest field.
fn size(t: &CType) -> usize {
    match t {
        CType::Struct(_, fields) => {
            let end = offsets(fields).last().map_or(0, |(at, t)| at + size(t));
            end.next_multiple_of(fields.iter().map(|(_, t)| size(t)).max().unwrap_or(1))
        }
        CType::Scalar(s) if s == "i32" => 4,
        _ => 8,
    }
}

fn offsets(fields: &[(String, CType)]) -> Vec<(usize, &CType)> {
    let mut next = 0usize;
    let place = |(_, t): &'_ (String, CType)| {
        let at = next.next_multiple_of(size(t));
        next = at + size(t);
        at
    };
    let at: Vec<usize> = fields.iter().map(place).collect();
    at.into_iter().zip(fields.iter().map(|(_, t)| t)).collect()
}

/// Memory for one value, in words so that anything put there is aligned.
struct Room(Vec<u64>);

impl Room {
    /// At least a word, because a small result is widened to one.
    fn of(t: &CType) -> Room {
        Room(vec![0; size(t).div_ceil(8).max(1)])
    }

    fn at(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }

    fn put(&mut self, offset: usize, bytes: &[u8]) {
        // Safety: a u64 may be looked at as bytes, and `copy_from_slice`
        // below checks the range.
        let (_, room, _) = unsafe { self.0.align_to_mut::<u8>() };
        room[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
}

/// Reads a value out of memory C filled in.
///
/// # Safety
/// `at` points to a value of this type.
unsafe fn read(t: &CType, at: *const u8, name: &str) -> Result<Value> {
    let kind = match t {
        CType::Struct(_, fields) => {
            let values = offsets(fields).into_iter().map(|(offset, t)| read(t, at.add(offset), name));
            let values = values.collect::<Result<Vec<_>>>()?;
            let shape = Shape::new(&fields.iter().map(|(n, _)| n).collect::<Vec<_>>());
            return Ok(Value::record(&shape, values));
        }
        CType::Callback(..) => "ptr",
        CType::Scalar(s) => s.as_str(),
    };
    Ok(match kind {
        "nil" => Value::Nil,
        "i32" => Value::Num(at.cast::<i32>().read().into()),
        "i64" => {
            let n = at.cast::<i64>().read();
            if n.unsigned_abs() > SAFE_INTEGER {
                return err(format!("{name} returned {n}, which monty cannot represent exactly"));
            }
            Value::Num(n as f64)
        }
        "f64" => Value::Num(at.cast::<f64>().read()),
        "cstr" => text(at.cast::<usize>().read(), name)?,
        _ => Value::object(Pointer(at.cast::<usize>().read())),
    })
}

thread_local! {
    /// The machine that is inside a foreign call on this thread.
    static RUNNING: Cell<*mut Machine> = const { Cell::new(null_mut()) };
}

/// A monty function C holds a pointer to. It is never freed, because a
/// library may keep the pointer for as long as it likes.
pub(crate) struct Trampoline {
    f: Value,
    params: Vec<CType>,
    ret: CType,
    name: Rc<str>,
    code: Cell<usize>,
}

/// What C calls. A failure cannot be thrown through C, so C gets a zero and
/// the machine holds the error until the foreign call returns.
unsafe extern "C" fn enter(_: &libffi::low::ffi_cif, out: &mut u64, args: *const *const c_void, held: &Trampoline) {
    let nil = matches!(&held.ret, CType::Scalar(s) if s == "nil");
    if !nil {
        *out = 0;
    }
    let machine = RUNNING.get();
    // Another thread, or a call after the one that lent us the machine.
    // Nothing of monty's may be touched here.
    if machine.is_null() || (*machine).failed.is_some() {
        return;
    }
    let called = catch_unwind(AssertUnwindSafe(|| {
        let given = held.params.iter().enumerate().map(|(i, t)| read(t, (*args.add(i)).cast(), &held.name));
        let given = given.collect::<Result<Vec<_>>>()?;
        answer(&held.ret, &(*machine).call_value(&held.f, &given)?)
    }));
    RUNNING.set(machine);
    match called {
        Ok(Ok(word)) if !nil => *out = word,
        Ok(Ok(_)) => {}
        Ok(Err(e)) => (*machine).failed = Some(e),
        Err(_) => (*machine).failed = Some(Error::new("the callback failed", 0)),
    }
}

fn answer(ret: &CType, v: &Value) -> Result<u64> {
    let CType::Scalar(kind) = ret else { return err("a callback returns a plain C value") };
    Ok(match (kind.as_str(), v) {
        ("nil", _) | (_, Value::Nil | Value::Missing) => 0,
        ("f64", v) => v.as_num()?.to_bits(),
        ("ptr", v) => v.downcast::<Pointer>()?.0 as u64,
        ("i32", v) => i64::from(v.as_num()? as i64 as i32) as u64,
        (_, v) => v.as_num()? as i64 as u64,
    })
}

impl Machine {
    /// Binds the functions a block declares. A wrong name is reported at its
    /// own declaration, which is the line the reader has to change.
    pub(crate) fn foreign(&mut self, module: &Rc<Globals>, code: &ForeignCode) -> Result<()> {
        for (decl, g) in code.decls.iter().zip(&code.globals) {
            let (ForeignDecl::Fn { pos, name, params, ret }, Some(g)) = (decl, g) else { continue };
            let bound = bind(&code.lib, module.path.as_deref(), name, params, ret).map_err(|e| e.at(pos.line))?;
            module.set(*g, Value::object(bound));
        }
        Ok(())
    }

    pub(crate) fn call_foreign(&mut self, f: &Function, args: &[Value], site: Option<&CallSite>) -> Result<Value> {
        let name = &f.name;
        let mut placed: Vec<Option<&Value>> = vec![None; f.params.len()];
        let positional = site.map_or(args.len(), |s| s.positional);
        let count = || err(format!("{name} wants {} arguments, got {}", f.params.len(), args.len()));
        for (i, v) in args.iter().enumerate() {
            let at = match site.filter(|_| i >= positional) {
                Some(site) => {
                    let label = &site.names[i - positional];
                    match f.params.iter().position(|(p, _)| **p == **label) {
                        Some(at) => at,
                        None => return err(format!("{name} has no parameter '{label}'")),
                    }
                }
                None => i,
            };
            match placed.get_mut(at) {
                Some(slot @ None) => *slot = Some(v),
                _ => return count(),
            }
        }

        // The strings live here until the call is over.
        let mut texts: Vec<CString> = vec![];
        let mut rooms = Vec::with_capacity(placed.len());
        for (i, (v, (_, t))) in placed.into_iter().zip(&f.params).enumerate() {
            let Some(v) = v else { return count() };
            let mut room = Room::of(t);
            self.lay_out(t, v, &mut room, 0, &mut texts, name, i + 1)?;
            rooms.push(room);
        }
        let mut pointers: Vec<*mut c_void> = rooms.iter_mut().map(Room::at).collect();
        let mut out = Room::of(&f.ret);

        let held = self.failed.take();
        let before = RUNNING.replace(self);
        // Safety: the cif was made from the same declaration that laid out
        // the arguments and the result. A callback reaches the machine
        // through RUNNING, and nothing here touches it until C is done.
        unsafe {
            let code = Some(*f.code.as_fun());
            libffi::raw::ffi_call(f.cif.as_raw_ptr(), code, out.at(), pointers.as_mut_ptr());
        }
        RUNNING.set(before);
        if let Some(e) = std::mem::replace(&mut self.failed, held) {
            let told = format!("{} (raised inside a callback given to {name})", e.message);
            return Err(Error { message: told, ..e });
        }
        // Safety: C has just written its result here.
        unsafe { read(&f.ret, out.at().cast(), name) }
    }

    #[allow(clippy::too_many_arguments)]
    fn lay_out(
        &mut self,
        t: &CType,
        v: &Value,
        room: &mut Room,
        at: usize,
        texts: &mut Vec<CString>,
        name: &Rc<str>,
        i: usize,
    ) -> Result<()> {
        let wants = |what: &str| err(format!("{name}: argument {i} wants {what}"));
        let kind = match t {
            CType::Callback(params, ret) => {
                let callable = match v {
                    Value::Fn(_) | Value::Builtin(_) | Value::Native(_) => true,
                    Value::Object(o) => o.as_any().is::<Function>(),
                    _ => false,
                };
                if !callable {
                    return wants("a function");
                }
                room.put(at, &self.trampoline(v, params, ret, name)?.to_ne_bytes());
                return Ok(());
            }
            CType::Struct(shape, fields) => {
                let Value::Record(r) = v else { return wants(&format!("a {shape} record")) };
                let missing: Vec<&str> =
                    fields.iter().map(|(n, _)| n.as_str()).filter(|n| r.get(n).is_none()).collect();
                if !missing.is_empty() {
                    let all: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
                    return Err(Error::new(format!("{name}: argument {i} is missing {}", missing.join(", ")), 0)
                        .hint(format!("{shape} has {}", all.join(", "))));
                }
                for ((n, _), (offset, t)) in fields.iter().zip(offsets(fields)) {
                    let v = r.get(n).unwrap_or(Value::Missing);
                    self.lay_out(t, &v, room, at + offset, texts, name, i)?;
                }
                return Ok(());
            }
            CType::Scalar(s) => s.as_str(),
        };
        let word = match (kind, v) {
            ("i32", Value::Num(n)) => {
                room.put(at, &(*n as i64 as i32).to_ne_bytes());
                return Ok(());
            }
            ("i64", Value::Num(n)) => *n as i64 as u64,
            ("f64", Value::Num(n)) => n.to_bits(),
            ("i32" | "i64" | "f64", _) => return wants("a number"),
            ("cstr" | "ptr", Value::Missing) => 0,
            ("cstr", Value::Str(s)) => match CString::new(s.as_str()) {
                Ok(s) => {
                    let at = s.as_ptr() as u64;
                    texts.push(s);
                    at
                }
                Err(_) => return err(format!("{name}: argument {i} has a zero byte, where C would stop reading")),
            },
            ("cstr", _) => return wants("a string"),
            ("out", v) => match v.downcast::<Slot>() {
                Ok(slot) => slot.0.as_ptr() as u64,
                Err(_) => return wants("a cell to write through"),
            },
            (_, v) => match v.downcast::<Pointer>() {
                Ok(p) => p.0 as u64,
                Err(_) => return wants("a pointer"),
            },
        };
        room.put(at, &word.to_ne_bytes());
        Ok(())
    }

    /// The address C calls to reach a monty function. The same function gets
    /// the same address each time.
    fn trampoline(&mut self, f: &Value, params: &[CType], ret: &CType, name: &Rc<str>) -> Result<usize> {
        let same = |a: &Value| match (a, f) {
            (Value::Fn(a), Value::Fn(b)) => Rc::ptr_eq(a, b),
            (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        if let Some(t) = self.trampolines.iter().find(|t| same(&t.f) && t.params == params && t.ret == *ret) {
            return Ok(t.code.get());
        }
        let types = params.iter().map(c_type).collect::<Result<Vec<_>>>()?;
        let cif = Cif::new(types, c_type(ret)?);
        let held: &'static Trampoline = Box::leak(Box::new(Trampoline {
            f: f.clone(),
            params: params.to_vec(),
            ret: ret.clone(),
            name: name.clone(),
            code: Cell::new(0),
        }));
        let Ok(closure) = Closure::try_new(cif, enter, held) else {
            return err(format!("{name}: this system does not allow callbacks"));
        };
        held.code.set(*closure.code_ptr() as usize);
        std::mem::forget(closure);
        self.trampolines.push(held);
        Ok(held.code.get())
    }
}

fn bind(lib: &str, from: Option<&Path>, name: &str, params: &[(String, CType)], ret: &CType) -> Result<Function> {
    let types = params.iter().map(|(_, t)| c_type(t)).collect::<Result<Vec<_>>>()?;
    let cif = Cif::new(types, c_type(ret)?);
    let handle = library(lib, from)?;
    let Ok(symbol) = CString::new(name) else { return err("a C name has no zero byte") };
    // Safety: the handle is open, and never closed.
    let at = unsafe { libc::dlsym(handle, symbol.as_ptr()) };
    if at.is_null() {
        return err(format!("{lib} does not export '{name}'"));
    }
    Ok(Function { name: name.into(), params: params.to_vec(), ret: ret.clone(), cif, code: CodePtr(at) })
}

/// Opens a library, or finds the one already open. A plain name is looked up
/// the way a linker would. A path starts at the file that declared it, so a
/// package can ship a library it built itself.
fn library(name: &str, from: Option<&Path>) -> Result<*mut c_void> {
    if name.contains('/') {
        let root = from.and_then(Path::parent).unwrap_or(Path::new(""));
        let mut target = root.join(name);
        if !target.exists() {
            // One declaration loads on every platform, so a missing .so may
            // mean the .dylib beside it.
            let beside = ["so", "dylib"].map(|e| target.with_extension(e)).into_iter().find(|p| p.exists());
            match beside {
                Some(p) => target = p,
                None => {
                    let shown = std::path::absolute(&target).unwrap_or(target);
                    let told = format!("there is no library at {}", shown.display());
                    return Err(Error::new(told, 0).hint("build it first"));
                }
            }
        }
        // dlopen searches the system for a path with no slash in it.
        let target = std::path::absolute(&target).unwrap_or(target);
        return open(&target.to_string_lossy()).map_err(|why| Error::new(format!("cannot load the library '{name}': {why}"), 0));
    }
    // The program already holds the C library, and on Linux `libc.so` is a
    // script for the linker that nothing can open.
    if name == "c" {
        // Safety: a null name asks for the program itself.
        return Ok(unsafe { libc::dlopen(std::ptr::null(), libc::RTLD_LAZY) });
    }
    let mut why = None;
    for candidate in candidates(name) {
        match open(&candidate) {
            Ok(handle) => return Ok(handle),
            Err(e) if Path::new(&candidate).is_file() => why = Some(e),
            Err(_) => {}
        }
    }
    let told = match why {
        Some(why) => format!("cannot load the library '{name}': {why}"),
        None => format!("cannot find the library '{name}'"),
    };
    Err(Error::new(told, 0).hint(format!("install it, or the package that provides lib{name}")))
}

fn candidates(name: &str) -> Vec<String> {
    let suffix = if cfg!(target_os = "macos") { "dylib" } else { "so" };
    let file = format!("lib{name}.{suffix}");
    let mut out = vec![file.clone()];
    let arch = format!("{}-linux-gnu", std::env::consts::ARCH);
    let dirs = if cfg!(target_os = "macos") {
        vec!["/usr/lib".into(), "/opt/homebrew/lib".into(), "/usr/local/lib".into()]
    } else {
        vec![format!("/lib/{arch}"), format!("/usr/lib/{arch}"), "/lib64".into(), "/usr/lib64".into(), "/usr/lib".into(), "/usr/local/lib".into()]
    };
    out.extend(dirs.iter().map(|d| format!("{d}/{file}")));
    // Without its headers installed, a Linux library only has the name with
    // a version after it.
    if !cfg!(target_os = "macos") {
        let versioned = dirs.iter().filter_map(|d| glob::glob(&format!("{d}/{file}.*")).ok()).flatten().flatten();
        out.extend(versioned.map(|p: PathBuf| p.to_string_lossy().into_owned()));
    }
    out
}

fn open(path: &str) -> std::result::Result<*mut c_void, String> {
    let name = CString::new(path).map_err(|_| "its name has a zero byte".to_string())?;
    // Safety: loading a library runs its initialisers, which is what the
    // program asked for by naming it. dlerror's text is copied at once.
    unsafe {
        let handle = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY);
        if !handle.is_null() {
            return Ok(handle);
        }
        let why = libc::dlerror();
        Err(if why.is_null() { "no reason given".into() } else { CStr::from_ptr(why).to_string_lossy().into_owned() })
    }
}
