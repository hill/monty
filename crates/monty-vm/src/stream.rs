//! Lazy sequences, each good for one pass.

use crate::code::Closure;
use crate::machine::{check_interrupt, Machine};
use crate::methods::{truth, whole};
use crate::native::Host;
use crate::service::Context;
use crate::trace::untraceable;
use crate::value::{Object, Shape};
use crate::{sym, Error, Result, Value};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

type Pull = Box<dyn FnMut(&mut dyn Host) -> Result<Option<Value>>>;

enum State {
    /// A function stopped at a `yield`, with the registers it had there.
    Paused { f: Rc<Closure>, regs: Vec<Value>, pc: usize, context: Context },
    Source(Pull),
    Running,
    Done,
}

pub struct Stream {
    label: String,
    state: RefCell<State>,
}

impl Stream {
    /// A stream out of Rust. `pull` gives the next element, or None at the
    /// end, after which it is not called again.
    pub fn new(
        label: impl Into<String>,
        pull: impl FnMut(&mut dyn Host) -> Result<Option<Value>> + 'static,
    ) -> Stream {
        Stream { label: label.into(), state: RefCell::new(State::Source(Box::new(pull))) }
    }

    pub(crate) fn generator(f: Rc<Closure>, regs: Vec<Value>, context: Context) -> Stream {
        let label = format!("{}()", f.proto.name);
        Stream { label, state: RefCell::new(State::Paused { f, regs, pc: 0, context }) }
    }
}

impl Object for Stream {
    fn type_name(&self) -> &str {
        "Stream"
    }

    fn present(&self) -> String {
        format!("<stream {}>", self.label)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Waits, waking early for an interrupt.
pub fn pause(seconds: f64) -> Result<()> {
    let mut left = seconds;
    while left > 0.0 {
        check_interrupt()?;
        let step = left.min(0.05);
        #[cfg(feature = "native")]
        std::thread::sleep(std::time::Duration::from_secs_f64(step));
        #[cfg(not(feature = "native"))]
        crate::host::sleep(step);
        left -= step;
    }
    check_interrupt()
}

impl Machine {
    pub(crate) fn pull(&mut self, s: &Stream) -> Result<Option<Value>> {
        if self.tracing.is_some() {
            return untraceable();
        }
        let state = s.state.replace(State::Running);
        // An error leaves the stream finished.
        let (next, got) = match state {
            State::Done => (State::Done, Ok(None)),
            State::Running => return Err(Error::new("a stream cannot read from itself", 0)),
            State::Source(mut pull) => match pull(self) {
                Ok(Some(v)) => (State::Source(pull), Ok(Some(v))),
                other => (State::Done, other),
            },
            State::Paused { f, mut regs, mut pc, context } => {
                let outside = std::mem::replace(&mut self.context, context);
                let got = self.resume(&f, &mut regs, &mut pc);
                let context = std::mem::replace(&mut self.context, outside);
                match got {
                    Ok(Some(v)) => (State::Paused { f, regs, pc, context }, Ok(Some(v))),
                    other => (State::Done, other),
                }
            }
        };
        s.state.replace(next);
        got
    }

    /// A method of a stream, or None when it has no such method. Each gives
    /// another stream and pulls nothing until that one is pulled.
    pub(crate) fn stream_method(&mut self, target: &Value, name: u16, args: &[Value]) -> Result<Option<Value>> {
        let label = &target.downcast::<Stream>()?.label;
        let src = target.clone();
        let made = match (name, args) {
            (sym::TAKE, [n]) => {
                let mut left = whole(self, n, "take wants a whole count")?;
                Stream::new(format!("{label} take {left}"), move |host| {
                    if left == 0 {
                        return Ok(None);
                    }
                    left -= 1;
                    host.next(&src)
                })
            }
            (sym::MAP, [f]) => {
                let f = f.clone();
                Stream::new(format!("{label} map"), move |host| match host.next(&src)? {
                    Some(v) => host.call(&f, &[v]).map(Some),
                    None => Ok(None),
                })
            }
            (sym::FILTER, [f]) => {
                let f = f.clone();
                Stream::new(format!("{label} filter"), move |host| {
                    while let Some(v) = host.next(&src)? {
                        if truth(host.call(&f, std::slice::from_ref(&v))?)? {
                            return Ok(Some(v));
                        }
                    }
                    Ok(None)
                })
            }
            (sym::TAKE_WHILE, [f]) => {
                let f = f.clone();
                Stream::new(format!("{label} take_while"), move |host| {
                    let Some(v) = host.next(&src)? else { return Ok(None) };
                    let keep = truth(host.call(&f, std::slice::from_ref(&v))?)?;
                    Ok(keep.then_some(v))
                })
            }
            (sym::DROP_WHILE, [f]) => {
                let (f, mut dropping) = (f.clone(), true);
                Stream::new(format!("{label} drop_while"), move |host| {
                    while let Some(v) = host.next(&src)? {
                        if !dropping || !truth(host.call(&f, std::slice::from_ref(&v))?)? {
                            dropping = false;
                            return Ok(Some(v));
                        }
                    }
                    Ok(None)
                })
            }
            (sym::ENUMERATE, []) => {
                let (shape, mut at) = (Shape::new(&["at", "value"]), 0.0);
                Stream::new(format!("{label} enumerate"), move |host| {
                    let Some(v) = host.next(&src)? else { return Ok(None) };
                    at += 1.0;
                    Ok(Some(Value::record(&shape, vec![Value::Num(at - 1.0), v])))
                })
            }
            (sym::COLLECT, []) => {
                let mut out = vec![];
                while let Some(v) = self.next(target)? {
                    check_interrupt()?;
                    out.push(v);
                }
                return Ok(Some(Value::list(out)));
            }
            _ => return Ok(None),
        };
        Ok(Some(Value::object(made)))
    }
}
