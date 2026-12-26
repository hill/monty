//! Values that hold themselves. A list is shared by whoever holds it, so a
//! node can be pushed into its own children.

use crate::machine::Machine;
use crate::Value;
use rustc_hash::FxHashSet;
use std::rc::Rc;

/// Where a value that can be changed in place lives.
pub(crate) fn address(v: &Value) -> Option<usize> {
    Some(match v {
        Value::List(x) => Rc::as_ptr(x) as usize,
        Value::Record(x) => Rc::as_ptr(x) as usize,
        Value::Map(x) => Rc::as_ptr(x) as usize,
        Value::Table(x) => Rc::as_ptr(x) as usize,
        Value::Set(x) => Rc::as_ptr(x) as usize,
        Value::Cell(x) => Rc::as_ptr(x) as usize,
        _ => return None,
    })
}

impl Machine {
    /// Runs `f` as a walk over the insides of `v`. None when a walk is already
    /// inside it, which is the value turning up in itself.
    pub(crate) fn within<R>(&mut self, v: &Value, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        let Some(at) = address(v) else { return Some(f(self)) };
        if !self.walking.insert(at) {
            return None;
        }
        let out = f(self);
        self.walking.remove(&at);
        Some(out)
    }
}

/// The pairs one comparison has been through. The first pair that differs ends
/// it, so a pair met again is equal as far as anybody can tell.
#[derive(Default)]
pub(crate) struct Trail {
    steps: usize,
    seen: FxHashSet<(usize, usize)>,
}

impl Trail {
    /// Most comparisons are short, and are over before a pair is worth keeping.
    const FREE: usize = 1000;

    pub fn again<T: ?Sized>(&mut self, a: &Rc<T>, b: &Rc<T>) -> bool {
        self.steps += 1;
        let pair = (Rc::as_ptr(a).cast::<()>() as usize, Rc::as_ptr(b).cast::<()>() as usize);
        self.steps > Self::FREE && !self.seen.insert(pair)
    }
}
