//! Modules at run time: what a `use` binds, and how the compiler finds one.

use crate::builtins::is_ambient;
use crate::code::{Closure, Globals};
use crate::compile::{compile, Linker};
use crate::machine::Machine;
use crate::native::NativeFn;
use crate::types::TypeEnv;
use crate::value::Object;
use crate::{Error, Result, Value};
use monty_check::{Checked, Loader, Target};
use monty_syntax::ast::Stmt;
use std::any::Any;
use std::rc::Rc;

pub struct Module {
    pub globals: Rc<Globals>,
    pub types: Rc<TypeEnv>,
}

/// A module's exports behind the alias a program gave it. It reads like a
/// record and is not one, since nobody may assign into it.
pub struct Namespace {
    pub alias: Rc<str>,
    pub module: Rc<Module>,
}

impl Namespace {
    pub fn new(alias: Rc<str>, module: Rc<Module>) -> Namespace {
        Namespace { alias, module }
    }

    pub fn member(&self, name: &str) -> Result<Value> {
        let found = self.module.globals.lookup(name);
        match found.filter(|v| !name.starts_with('_') && !is_ambient(v)) {
            Some(v) => Ok(v),
            None => Err(Error::new(format!("module '{}' has no '{name}'", self.alias), 0)),
        }
    }
}

impl Object for Namespace {
    fn type_name(&self) -> &str {
        "module"
    }

    fn present(&self) -> String {
        format!("<module {}>", self.alias)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Machine {
    fn run_module(&mut self, tree: &[Stmt], checked: &Checked, module: &Module) -> Result<()> {
        let unit = compile(tree, checked, &module.globals, &module.types, false, self)?;
        // The first to use a module may be inside a `provide`, which the
        // module's functions are not.
        let outside = self.context.take();
        let result = self.call_value(&Value::Fn(Closure::plain(unit.main)), &[]);
        self.context = outside;
        result.map(|_| ())
    }

    /// A module whose source is part of the machine.
    pub(crate) fn inner_module(&mut self, key: &str, source: &str) -> Result<Rc<Module>> {
        if let Some(found) = self.modules.get(key) {
            return Ok(found.clone());
        }
        let tree = monty_syntax::parse(source)?;
        let module = Rc::new(Module { globals: Globals::new(key, None), types: Rc::default() });
        self.run_module(&tree, &Checked::default(), &module)?;
        self.modules.insert(key.into(), module.clone());
        Ok(module)
    }
}

impl Linker for Machine {
    fn module(&mut self, path: &str, from: &Globals) -> Result<Rc<Module>> {
        let loader: Rc<Loader> = self.loader.clone();
        let found = loader.load(path, &from.key, from.path.as_deref()).map_err(|e| e.error)?;
        if let Some(module) = self.modules.get(&found.key) {
            return Ok(module.clone());
        }
        let path = match &found.target {
            Target::Path(p) => Some(p.clone()),
            Target::Shipped(_) => None,
        };
        let module = Rc::new(Module { globals: Globals::new(&found.key, path), types: Rc::default() });
        self.run_module(&found.tree, &found.checked, &module)?;
        self.modules.insert(found.key.clone(), module.clone());
        Ok(module)
    }

    fn loaded(&self, key: &str) -> Option<Rc<Globals>> {
        self.modules.get(key).map(|m| m.globals.clone())
    }

    fn native(&self, module: &str, name: &str) -> Option<(NativeFn, bool)> {
        let package = module.strip_prefix("std:")?;
        let (natives, through) = match self.packages.iter().find(|p| p.name == package) {
            Some(p) => (p.natives, p.through.contains(&name)),
            None if package == "host" => (crate::memfs::NATIVES, true),
            None => return None,
        };
        let found = natives.iter().find(|(n, _)| *n == name).map(|(_, f)| (*f, through));
        #[cfg(not(feature = "native"))]
        let found = found.or(Some((crate::host::absent, false)));
        found
    }
}
