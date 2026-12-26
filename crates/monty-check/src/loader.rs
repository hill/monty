//! Finding, parsing and checking the modules a program uses. A module is
//! checked once, however many files name it, and nothing here runs code.

use crate::checker::{Binding, Checker, Exports};
use crate::types::{Name, Ty};
use crate::Checked;
use monty_syntax::ast::Block;
use monty_syntax::Error;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const PACKAGES_DIR: &str = "monty_packages";

/// Where a `use` path leads.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A file, or a directory whose `.mt` files make one module.
    Path(PathBuf),
    /// A package that ships in the binary.
    Shipped(Name),
}

impl Target {
    /// Unique across a run, which is what `Checked::uses` and
    /// `Callee::Function` name a module by.
    pub fn key(&self) -> Name {
        match self {
            Target::Path(p) => p.to_string_lossy().into(),
            Target::Shipped(name) => format!("std:{name}").into(),
        }
    }

    fn file_name(&self) -> String {
        match self {
            Target::Path(p) => p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned(),
            Target::Shipped(name) => name.to_string(),
        }
    }
}

/// A checked module: what it says, and what it gives away. A name with a
/// leading underscore stays inside.
pub struct Module {
    pub key: Name,
    pub target: Target,
    pub source: Rc<str>,
    pub tree: Rc<Block>,
    pub checked: Checked,
    pub values: Vec<(Name, Binding)>,
    /// Type parameters and the type they stand in. No parameters is an
    /// ordinary declaration.
    pub types: Vec<(Name, Vec<Name>, Ty)>,
    /// The services whose declaration names a default layer, and what that
    /// layer needs in turn.
    pub defaults: Vec<(Name, Vec<Name>)>,
    /// The functions and layers derives wrote, by the identity of the type or
    /// service they are reached through.
    pub derived: Vec<(Name, Vec<(Name, Binding)>)>,
}

#[derive(Debug, Clone)]
pub struct LoadError {
    pub error: Error,
    pub cycle: bool,
}

impl From<Error> for LoadError {
    fn from(error: Error) -> Self {
        LoadError { error, cycle: false }
    }
}

/// Shared by every checker of one run, so take it in an `Rc`.
#[derive(Default)]
pub struct Loader {
    shipped: Vec<(Name, Rc<str>)>,
    overrides: RefCell<FxHashMap<PathBuf, Rc<str>>>,
    modules: RefCell<FxHashMap<Name, Rc<Module>>>,
    stack: RefCell<Vec<Target>>,
    /// The only folder modules may come from, apart from installed packages.
    within: Option<PathBuf>,
}

impl Loader {
    /// `shipped` is each package in the binary, as its name and its source.
    pub fn new<'a>(shipped: impl IntoIterator<Item = (&'a str, &'a str)>) -> Rc<Self> {
        Rc::new(Loader {
            shipped: shipped.into_iter().map(|(n, s)| (n.into(), s.into())).collect(),
            ..Default::default()
        })
    }

    /// The same, for source nobody has vouched for. Nothing outside `root` is
    /// read, except from the folders packages are installed in.
    pub fn within<'a>(root: &Path, shipped: impl IntoIterator<Item = (&'a str, &'a str)>) -> Rc<Self> {
        Rc::new(Loader {
            shipped: shipped.into_iter().map(|(n, s)| (n.into(), s.into())).collect(),
            within: Some(real(root)),
            ..Default::default()
        })
    }

    pub fn ships(&self, name: &str) -> bool {
        self.shipped.iter().any(|(n, _)| **n == *name)
    }

    fn allows(&self, path: &Path, installed: &[PathBuf]) -> bool {
        let below = |root: &PathBuf| path.starts_with(real(root));
        self.within.as_ref().is_none_or(|root| path.starts_with(root) || installed.iter().any(below))
    }

    /// Reads `source` in place of the file at `path`, for an editor with
    /// changes that are not on disk. Forgets every module already checked.
    pub fn override_source(&self, path: &Path, source: &str) {
        self.overrides.borrow_mut().insert(real(path), source.into());
        self.modules.borrow_mut().clear();
    }

    /// A module already loaded, by its key.
    pub fn module(&self, key: &str) -> Option<Rc<Module>> {
        self.modules.borrow().get(key).cloned()
    }

    /// Every module loaded so far.
    pub fn modules(&self) -> Vec<Rc<Module>> {
        self.modules.borrow().values().cloned().collect()
    }

    /// Finds what `spec` means in the file at `importer`, or in the working
    /// directory when there is no file. `from` is the importing module's key.
    pub fn resolve(&self, spec: &str, from: &str, importer: Option<&Path>) -> Result<Target, Error> {
        // A package in the binary means the ones it was built with. A folder
        // of the same name beside somebody's program is not one of them.
        if from.starts_with("std:") {
            return self.packaged(spec).ok_or_else(|| Error::new(format!("no package named '{spec}'"), 0));
        }
        let base = importer_dir(importer);
        if spec.starts_with("./") || spec.starts_with("../") {
            let found = first_module(&base.join(spec));
            if found.as_ref().is_some_and(|p| !self.allows(p, &[])) {
                return Err(Error::new(format!("the module '{spec}' is outside the project root"), 0));
            }
            return found
                .map(Target::Path)
                .ok_or_else(|| Error::new(format!("no module at '{spec}'"), 0).hint("the path is relative to this file"));
        }
        let own = importer.map(real);
        let mut roots = vec![base.clone()];
        if let Some(paths) = std::env::var_os("MONTY_PATH") {
            roots.extend(std::env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()));
        }
        roots.extend(base.ancestors().map(|d| d.join(PACKAGES_DIR)).filter(|d| d.is_dir()));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(Path::new(&home).join(".monty").join(PACKAGES_DIR));
        }
        let shipped = self.packaged(spec);
        let installed = &roots[1..];
        for root in &roots {
            // A directory with no monty in it is data that happens to share
            // the name, and a file never means itself.
            let found = first_module(&root.join(spec)).filter(|p| self.allows(p, installed));
            let Some(p) = found.filter(|p| Some(p) != own.as_ref() && !sources(p).is_empty()) else { continue };
            // Native code is only ever in the binary, so of two packages with
            // one name the shipped one is the one that can run.
            if shipped.is_none() || !wants_native(&p) {
                return Ok(Target::Path(p));
            }
        }
        if let Some(found) = shipped {
            return Ok(found);
        }
        let looked: Vec<_> = roots.iter().map(|r| r.display().to_string()).collect();
        Err(Error::new(format!("no package named '{spec}'"), 0)
            .hint(format!("looked in {}, and a relative import starts with ./", looked.join(", "))))
    }

    fn packaged(&self, spec: &str) -> Option<Target> {
        self.shipped.iter().find(|(n, _)| &**n == spec).map(|(n, _)| Target::Shipped(n.clone()))
    }

    /// Finds, parses and checks a module. A second request for the same one
    /// gives back the first answer.
    pub fn load(self: &Rc<Self>, spec: &str, from: &str, importer: Option<&Path>) -> Result<Rc<Module>, LoadError> {
        let target = self.resolve(spec, from, importer)?;
        let key = target.key();
        if let Some(found) = self.module(&key) {
            return Ok(found);
        }
        if let Some(at) = self.stack.borrow().iter().position(|t| *t == target) {
            let mut names: Vec<_> = self.stack.borrow()[at..].iter().map(Target::file_name).collect();
            names.push(target.file_name());
            let error = Error::new(format!("import cycle: {}", names.join(" -> ")), 0);
            return Err(LoadError { error, cycle: true });
        }
        self.stack.borrow_mut().push(target.clone());
        let module = self.check(&target, key.clone());
        self.stack.borrow_mut().pop();
        let module = Rc::new(module?);
        self.modules.borrow_mut().insert(key, module.clone());
        Ok(module)
    }

    fn check(self: &Rc<Self>, target: &Target, key: Name) -> Result<Module, LoadError> {
        let source = self.source(target)?;
        let fails = |message: &str| {
            Error::new(format!("{} does not check: {message}", target.file_name()), 0)
                .hint("run monty lint for the full report")
        };
        let tree = monty_derive::parse(&source).map_err(|e| fails(&e.message))?;
        let mut checker = Checker::for_module(key.clone(), target, self.clone());
        let checked = checker.check(&tree);
        if let Some(first) = checked.diags.first() {
            if first.cycle {
                return Err(LoadError { error: Error::new(first.message.clone(), 0), cycle: true });
            }
            return Err(fails(&first.message).into());
        }
        let Exports { values, types, defaults, derived } = checker.exports();
        Ok(Module { key, target: target.clone(), source, tree: Rc::new(tree), checked, values, types, defaults, derived })
    }

    /// The text of a module. The files of a directory join in name order.
    pub fn source(&self, target: &Target) -> Result<Rc<str>, Error> {
        let path = match target {
            Target::Shipped(name) => {
                let found = self.shipped.iter().find(|(n, _)| n == name);
                return found.map(|(_, s)| s.clone()).ok_or_else(|| Error::new(format!("no package named '{name}'"), 0));
            }
            Target::Path(path) => path,
        };
        let mut files = sources(path);
        if let Some(root) = &self.within {
            // A link in a package's folder can lead anywhere, and reading a
            // pipe would wait for ever.
            let inside = |file: &PathBuf| (file.starts_with(path) || file.starts_with(root)) && file.is_file();
            files.retain(|file| self.overrides.borrow().contains_key(file) || inside(&real(file)));
        }
        if files.is_empty() {
            return Err(Error::new(format!("no .mt files in the package {}", path.display()), 0));
        }
        let mut texts = Vec::new();
        for file in files {
            if let Some(text) = self.overrides.borrow().get(&file) {
                texts.push(text.to_string());
                continue;
            }
            let text = std::fs::read_to_string(&file)
                .map_err(|e| Error::new(format!("cannot read {}: {e}", file.display()), 0))?;
            texts.push(text);
        }
        Ok(texts.join("\n").into())
    }
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn importer_dir(importer: Option<&Path>) -> PathBuf {
    let Some(path) = importer else {
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    };
    let path = real(path);
    if path.is_dir() {
        return path;
    }
    path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn first_module(candidate: &Path) -> Option<PathBuf> {
    [candidate.to_path_buf(), candidate.with_extension("mt")].iter().find(|p| p.exists()).map(|p| real(p))
}

fn wants_native(path: &Path) -> bool {
    let native = |file: &PathBuf| {
        std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(|line| line.starts_with("native ")))
    };
    sources(path).iter().any(native)
}

/// The files a module is made of.
fn sources(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_path_buf()];
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mt"))
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('_')))
        .collect();
    found.sort();
    found
}
