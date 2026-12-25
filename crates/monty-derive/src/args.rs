use crate::module::{doc, kebab, list, Module, Notes};
use crate::types::{kind_of, literal, Types};
use crate::On;
use monty_syntax::ast::{Lit, TypeExpr};
use monty_syntax::format::string;
use monty_syntax::Result;

/// One `sys.Option`, as a record on its own line.
pub fn option(types: &Types, name: &str, ty: &TypeExpr, default: Option<&Lit>, help: &str, line: u32) -> Result<String> {
    let mut help = help.trim_end_matches('.').to_string();
    if let Some(default) = default.filter(|d| **d != Lit::Bool(false)) {
        let shown = match default {
            Lit::Str(s) => s.clone(),
            other => literal(other),
        };
        help = format!("{help} (default {shown})").trim_start().to_string();
    }
    let kind = kind_of(types, ty, default.is_some(), line)?;
    Ok(format!("{{help: {}, kind: \"{kind}\", name: \"{name}\"}}", string(&help)))
}

pub fn derive(on: &On, module: &mut Module) -> Result<()> {
    let (name, line) = (on.name, on.ask.line);
    let fields = on.fields()?;
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    let notes = Notes::read(on.doc, &names);
    let options = fields
        .iter()
        .map(|f| option(on.types, &f.name, &f.ty, f.default.as_ref(), notes.of(&f.name), line))
        .collect::<Result<Vec<_>>>()?;
    let command = on.ask.setting("name").map_or_else(|| kebab(name), str::to_string);
    module.uses("sys", "sys");
    for public in ["parse", "usage"] {
        module.claim(public, line)?;
    }
    module.add(format!("let _OPTIONS = {}", list(&options)));
    module.add(format!("let _COMMAND = {{about: {}, name: {}, options: _OPTIONS}}", string(&notes.about), string(&command)));
    module.add(format!(
        "{}\nfn parse(args: str[] = sys.args()) -> {name} {{\n  let found, issues = sys.flags(_COMMAND, args) as {name}\n  \
         if found == missing {{\n    fail(sys.misuse(_COMMAND, issues))\n  }}\n  return found\n}}",
        doc(&format!("The {name} a command line describes. A line that does not fit stops the program and says how to use it."))
    ));
    module.add(format!("{}\nfn usage() -> str {{\n  return sys.usage(_COMMAND)\n}}", doc("What --help prints.")));
    Ok(())
}
