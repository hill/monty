//! Services, the layers that answer them, and the stack of providers.

use crate::code::{CallSite, Closure, Globals, LayerCode, Proto, ServiceCode};
use crate::host;
use crate::machine::{bind, Args, Machine};
use crate::module::{Module, Namespace};
use crate::value::Object;
use crate::{Error, Result, Value};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

/// The providers in force, innermost first. It is a shared list, so a
/// generator keeps the ones it was started under.
pub type Context = Option<Rc<Provider>>;

pub struct Provider {
    service: Rc<str>,
    layer: Rc<str>,
    ops: Value,
    outer: Context,
}

pub struct Service {
    pub id: Rc<str>,
    pub name: Rc<str>,
    ops: Vec<(Rc<str>, Rc<Proto>)>,
    default: Option<(Rc<Globals>, u32)>,
    pub host: bool,
    /// What the derives above it wrote. An operation of the same name wins.
    pub derived: RefCell<Option<Rc<Module>>>,
}

impl Service {
    pub fn new(code: &ServiceCode, globals: &Rc<Globals>) -> Service {
        Service {
            id: code.id.clone(),
            name: code.name.clone(),
            ops: code.ops.clone(),
            default: code.default.map(|slot| (globals.clone(), slot)),
            host: false,
            derived: RefCell::default(),
        }
    }

    /// One the host answers when nothing is provided.
    pub fn host(name: &str) -> Service {
        Service { id: name.into(), name: name.into(), ops: vec![], default: None, host: true, derived: RefCell::default() }
    }

    fn has(&self, op: &str) -> bool {
        if self.host { host::op(&self.name, op).is_some() } else { self.ops.iter().any(|(o, _)| **o == *op) }
    }

    /// A name a derive wrote.
    pub fn written(&self, name: &str) -> Option<Value> {
        if self.has(name) {
            return None;
        }
        let module = self.derived.borrow().clone()?;
        Namespace::new(self.name.clone(), module).member(name).ok()
    }

    fn lacks<T>(&self, op: &str) -> Result<T> {
        Err(Error::new(format!("the service {} has no operation '{op}'", self.name), 0))
    }
}

impl Object for Service {
    fn type_name(&self) -> &str {
        &self.name
    }

    fn present(&self) -> String {
        format!("<service {}>", self.name)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// One operation as a value, answered by whoever provides the service when
/// it is called.
pub struct Operation {
    service: Value,
    name: Rc<str>,
}

impl Object for Operation {
    fn type_name(&self) -> &str {
        "fn"
    }

    fn present(&self) -> String {
        match self.service.downcast::<Service>() {
            Ok(s) => format!("<fn {}.{}>", s.name, self.name),
            Err(_) => format!("<fn {}>", self.name),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct Layer {
    name: Rc<str>,
    service: Rc<str>,
    pub build: Rc<Closure>,
    args: Option<Args>,
    /// The operations, once it has answered as a default. A default's state
    /// lasts as long as the program.
    built: OnceCell<Value>,
}

impl Layer {
    pub fn new(code: &LayerCode, service: &Value) -> Result<Layer> {
        let service = service
            .downcast::<Service>()
            .map_err(|_| Error::new(format!("the layer {} does not name a service", code.name), 0))?;
        Ok(Layer {
            name: code.name.clone(),
            service: service.id.clone(),
            build: Rc::new(Closure { proto: code.build.clone(), captured: Box::default() }),
            args: None,
            built: OnceCell::new(),
        })
    }

    /// The same layer with its parameters filled in.
    pub fn with(&self, args: Args) -> Value {
        Value::object(Layer {
            name: self.name.clone(),
            service: self.service.clone(),
            build: self.build.clone(),
            args: Some(args),
            built: OnceCell::new(),
        })
    }

    fn arguments(&self) -> Result<Args> {
        self.args.clone().map_or_else(|| bind(&self.build.proto, Args::new(), None), Ok)
    }
}

impl Object for Layer {
    fn type_name(&self) -> &str {
        "layer"
    }

    fn present(&self) -> String {
        format!("<layer {}>", self.name)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn operation(ops: &Value, name: &str) -> Option<Value> {
    if let Value::Record(r) = ops { r.get(name) } else { None }
}

impl Machine {
    fn build_layer(&mut self, layer: &Layer) -> Result<Value> {
        let args = layer.arguments()?;
        self.call_value(&Value::Fn(layer.build.clone()), &args)
    }

    pub(crate) fn provide(&mut self, v: &Value) -> Result<()> {
        let Ok(layer) = v.downcast::<Layer>() else {
            let shown = self.pretty(v);
            return Err(Error::new(format!("provide wants a layer, got {shown}"), 0));
        };
        let ops = self.build_layer(layer)?;
        let outer = self.context.clone();
        self.context = Some(Rc::new(Provider { service: layer.service.clone(), layer: layer.name.clone(), ops, outer }));
        Ok(())
    }

    pub(crate) fn unprovide(&mut self, n: u16) {
        for _ in 0..n {
            self.context = self.context.as_ref().and_then(|c| c.outer.clone());
        }
    }

    /// An operation of a service as a function value.
    pub(crate) fn operation(&mut self, service: &Value, name: &str) -> Result<Value> {
        let s = service.downcast::<Service>()?;
        if let Some(v) = s.written(name) {
            return Ok(v);
        }
        if !s.has(name) {
            return s.lacks(name);
        }
        Ok(Value::object(Operation { service: service.clone(), name: name.into() }))
    }

    pub(crate) fn call_operation(&mut self, op: &Operation, args: Args, site: Option<&CallSite>) -> Result<Value> {
        self.reach(op.service.downcast()?, &op.name, args, site)
    }

    /// Calls an operation of the nearest provider that has it. The operation
    /// runs under the providers outside that one, so a layer that calls its
    /// own service reaches the one it wraps.
    pub(crate) fn reach(&mut self, s: &Service, op: &str, args: Args, site: Option<&CallSite>) -> Result<Value> {
        // A service speaks for its layers, so its names and defaults are the
        // ones a caller goes by.
        let (args, site) = match s.ops.iter().find(|(o, _)| **o == *op) {
            Some((_, whole)) if site.is_some() || args.len() != whole.params.len() => {
                let fill = Value::Fn(Rc::new(Closure { proto: whole.clone(), captured: Box::default() }));
                let n = args.len();
                match self.call_site(&fill, args.into_iter(), n, site)? {
                    Value::Tuple(all) => (all.iter().cloned().collect(), None),
                    _ => unreachable!("lined_up returns a tuple"),
                }
            }
            _ => (args, site),
        };
        let n = args.len();
        let mut at = self.context.clone();
        while let Some(p) = &at {
            // A layer for a host service may answer part of it, and the rest
            // goes on outwards.
            if let Some(f) = (p.service == s.id).then(|| operation(&p.ops, op)).flatten() {
                let inside = std::mem::replace(&mut self.context, p.outer.clone());
                let result = self.call_site(&f, args.into_iter(), n, site);
                self.context = inside;
                return result;
            }
            at = p.outer.clone();
        }
        if s.host {
            let Some(b) = host::op(&s.name, op) else { return s.lacks(op) };
            let args = b.bind(args, site)?;
            return (b.call)(self, &args);
        }
        let default = s.default.as_ref().map(|(globals, slot)| globals.get(*slot));
        let Some(layer) = default.as_ref().and_then(|v| v.downcast::<Layer>().ok()) else {
            return Err(Error::new(format!("nothing provides {}", s.name), 0)
                .hint(format!("provide a layer for {} around this", s.name)));
        };
        let ops = match layer.built.get() {
            Some(ops) => ops.clone(),
            None => {
                let ops = self.build_layer(layer)?;
                layer.built.get_or_init(|| ops).clone()
            }
        };
        let Some(f) = operation(&ops, op) else { return s.lacks(op) };
        self.call_site(&f, args.into_iter(), n, site)
    }

    /// Whether a layer answers a service, rather than its host or its default.
    pub(crate) fn provides(&self, service: &str) -> bool {
        let mut at = &self.context;
        while let Some(p) = at {
            if *p.service == *service {
                return true;
            }
            at = &p.outer;
        }
        false
    }

    /// Stops a native that would go around a provider.
    pub(crate) fn guard(&self, native: &str, needs: &[Rc<str>]) -> Result<()> {
        let mut at = &self.context;
        while let Some(p) = at {
            if needs.contains(&p.service) {
                let (service, layer) = (&p.service, &p.layer);
                let real = match &**service {
                    "Fs" => "disk",
                    "Net" => "network",
                    "Clock" => "clock",
                    "Proc" => "process",
                    "Random" => "random source",
                    _ => "service",
                };
                return Err(Error::new(
                    format!("{native} works on the real {real}, and {service} is answered by {layer} here"),
                    0,
                ));
            }
            at = &p.outer;
        }
        Ok(())
    }

    /// An operation of a host service, for the builtins that touch the world.
    pub(crate) fn world(&mut self, service: &str, op: &str, args: &[Value]) -> Result<Value> {
        self.reach(&Service::host(service), op, args.iter().cloned().collect(), None)
    }
}
