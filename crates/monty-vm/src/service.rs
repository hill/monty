//! Services, the layers that answer them, and the stack of providers.

use crate::code::{CallSite, Closure, Globals, LayerCode, Proto, ServiceCode};
use crate::host;
use crate::machine::{bind, Args, Machine};
use crate::module::{Module, Namespace};
use crate::trace::untraceable;
use crate::value::Object;
use crate::{Error, Result, Value};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

/// The providers in force, innermost first. It is a shared list, so a closure
/// or a generator can hold on to the ones it was made under.
pub type Context = Option<Rc<Provider>>;

pub struct Provider {
    given: Rc<Given>,
    outer: Context,
    /// How many are in the list from here outwards.
    depth: usize,
}

/// What one `provide` put in force.
struct Given {
    service: Rc<str>,
    layer: Rc<str>,
    ops: Value,
    /// What its operations run under. A list that `join` made has more behind
    /// this provider than was there when it was provided.
    under: Context,
}

fn behind(given: Rc<Given>, outer: Context) -> Context {
    let depth = outer.as_ref().map_or(0, |o| o.depth) + 1;
    Some(Rc::new(Provider { given, outer, depth }))
}

fn each(context: &Context) -> impl Iterator<Item = &Rc<Provider>> {
    std::iter::successors(context.as_ref(), |p| p.outer.as_ref())
}

/// The layers a call runs under, which are its caller's with those of the
/// closure's home behind them. None when the caller has all of them, so two
/// closures that call each other do not make the list longer at every turn.
pub(crate) fn join(caller: &Context, home: &Rc<Provider>) -> Context {
    if caller.is_none() {
        return Some(home.clone());
    }
    if each(caller).find(|p| p.depth <= home.depth).is_some_and(|p| Rc::ptr_eq(p, home)) {
        return None;
    }
    let held = |p: &&Rc<Provider>| each(caller).any(|c| Rc::ptr_eq(&c.given, &p.given));
    let home = Some(home.clone());
    let new: Vec<_> = each(&home).filter(|p| !held(p)).collect();
    if new.is_empty() {
        return None;
    }
    let whole = Some(new.len()) == home.as_ref().map(|h| h.depth);
    let tail = if whole { home.clone() } else { new.iter().rev().fold(None, |out, p| behind(p.given.clone(), out)) };
    let front: Vec<_> = each(caller).collect();
    front.iter().rev().fold(tail, |out, p| behind(p.given.clone(), out))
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
    home: Context,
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
            build: Closure::plain(code.build.clone()),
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
        if self.tracing.is_some() {
            return untraceable();
        }
        let Ok(layer) = v.downcast::<Layer>() else {
            let shown = self.pretty(v);
            return Err(Error::new(format!("provide wants a layer, got {shown}"), 0));
        };
        let ops = self.build_layer(layer)?;
        let under = self.context.clone();
        let given = Given { service: layer.service.clone(), layer: layer.name.clone(), ops, under: under.clone() };
        self.context = behind(Rc::new(given), under);
        Ok(())
    }

    /// What a closure made now keeps.
    pub(crate) fn home(&self) -> Context {
        let here = self.context.as_ref()?;
        // A default layer outlives whoever called it first, so it keeps
        // nothing of theirs.
        if self.building.as_ref().is_some_and(|b| Rc::ptr_eq(b, here)) { None } else { Some(here.clone()) }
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
        Ok(Value::object(Operation { service: service.clone(), name: name.into(), home: self.home() }))
    }

    pub(crate) fn call_operation(&mut self, op: &Operation, args: Args, site: Option<&CallSite>) -> Result<Value> {
        let service = op.service.downcast()?;
        let Some(under) = op.home.as_ref().and_then(|home| join(&self.context, home)) else {
            return self.reach(service, &op.name, args, site);
        };
        let around = self.context.replace(under);
        let result = self.reach(service, &op.name, args, site);
        self.context = around;
        result
    }

    /// Calls an operation of the nearest provider that has it. The operation
    /// runs under the providers that one was put inside, so a layer that calls
    /// its own service reaches the one it wraps.
    pub(crate) fn reach(&mut self, s: &Service, op: &str, args: Args, site: Option<&CallSite>) -> Result<Value> {
        if self.tracing.is_some() {
            return untraceable();
        }
        // A service speaks for its layers, so its names and defaults are the
        // ones a caller goes by.
        let (args, site) = match s.ops.iter().find(|(o, _)| **o == *op) {
            Some((_, whole)) if site.is_some() || args.len() != whole.params.len() => {
                let fill = Value::Fn(Closure::plain(whole.clone()));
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
            if let Some(f) = (p.given.service == s.id).then(|| operation(&p.given.ops, op)).flatten() {
                let inside = std::mem::replace(&mut self.context, p.given.under.clone());
                let result = self.call_site(&f, args.into_iter(), n, site);
                self.context = inside;
                return result;
            }
            at = p.outer.clone();
        }
        if s.host {
            let Some(b) = host::op(&s.name, op) else { return s.lacks(op) };
            #[cfg(not(feature = "native"))]
            host::answers(&s.name)?;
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
                let around = std::mem::replace(&mut self.building, self.context.clone());
                let ops = self.build_layer(layer);
                self.building = around;
                let ops = ops?;
                layer.built.get_or_init(|| ops).clone()
            }
        };
        let Some(f) = operation(&ops, op) else { return s.lacks(op) };
        self.call_site(&f, args.into_iter(), n, site)
    }

    /// The name of the layer that answers an operation, or None when the host
    /// does.
    pub(crate) fn answers(&self, service: &str, op: &str) -> Option<Rc<str>> {
        let given = each(&self.context).map(|p| &p.given);
        let mut own = given.filter(|g| *g.service == *service && operation(&g.ops, op).is_some());
        own.next().map(|g| g.layer.clone())
    }

    /// Whether a layer answers a service, rather than its host or its default.
    pub(crate) fn provides(&self, service: &str) -> bool {
        each(&self.context).any(|p| *p.given.service == *service)
    }

    /// Stops a native that would go around a provider.
    pub(crate) fn guard(&self, native: &str, needs: &[Rc<str>]) -> Result<()> {
        #[cfg(not(feature = "native"))]
        {
            let part = native.split_once('.').and_then(|(p, n)| Some((self.packages.iter().find(|k| k.name == p)?, n)));
            let built = part.is_none_or(|(p, n)| p.natives.iter().any(|(name, _)| *name == n));
            host::guard(native, needs, built)?;
        }
        let Some(p) = each(&self.context).find(|p| needs.contains(&p.given.service)) else { return Ok(()) };
        let (service, layer) = (&p.given.service, &p.given.layer);
        let real = match &**service {
            "Fs" => "disk",
            "Net" => "network",
            "Clock" => "clock",
            "Proc" => "process",
            "Random" => "random source",
            _ => "service",
        };
        Err(Error::new(format!("{native} works on the real {real}, and {service} is answered by {layer} here"), 0))
    }

    /// An operation of a host service, for the builtins that touch the world.
    pub(crate) fn world(&mut self, service: &str, op: &str, args: &[Value]) -> Result<Value> {
        self.reach(&Service::host(service), op, args.iter().cloned().collect(), None)
    }
}
