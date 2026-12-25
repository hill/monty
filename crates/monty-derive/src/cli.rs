use crate::args::option;
use crate::http::field;
use crate::module::{doc, kebab, list, Module, Notes};
use crate::types::{unwritable, Shape, Types};
use crate::Ask;
use monty_syntax::ast::*;
use monty_syntax::format::{string, type_source};
use monty_syntax::{Error, Result};

struct Command {
    options: Vec<String>,
    declared: Vec<String>,
    given: Vec<String>,
    names: Vec<String>,
}

impl Command {
    fn claim(&mut self, name: &str, op: &Signature) -> Result<()> {
        if self.names.iter().any(|n| n == name) {
            return Err(Error::new(format!("{} would have two flags called --{}", op.name, name.replace('_', "-")), op.pos.line));
        }
        self.names.push(name.to_string());
        Ok(())
    }
}

/// The flags of one operation. A record argument gives a flag for each of
/// its fields, since nobody wants to type JSON into a shell.
fn command(types: &Types, op: &Signature, notes: &Notes) -> Result<Command> {
    let line = op.pos.line;
    let mut out = Command { options: vec![], declared: vec![], given: vec![], names: vec![] };
    for p in &op.params {
        let Some(ty) = &p.ty else { continue };
        if let Some(bad) = unwritable(types, ty, line)? {
            return Err(Error::new(format!("Cli cannot read {}, because {bad} has no written form", p.name), line));
        }
        if let (Shape::Record(fields), None) = (types.shape(ty, line)?.base(), &p.default) {
            for f in fields {
                out.claim(&f.name, op)?;
                out.options.push(option(types, &f.name, &f.ty, f.default.as_ref(), notes.of(&f.name), line)?);
                let default = f.default.as_ref().map(|d| format!(" = {}", crate::types::literal(d))).unwrap_or_default();
                out.declared.push(format!("{}: {}{default}", f.name, type_source(&f.ty)));
            }
            let inside: Vec<String> = fields.iter().map(|f| format!("{0}: found.{0}", f.name)).collect();
            out.given.push(format!("{{{}}} as {}", inside.join(", "), type_source(ty)));
            continue;
        }
        out.claim(&p.name, op)?;
        let f = field(types, &p.name, ty, p.default.as_ref(), line)?;
        let seen = match f.optional && f.default.is_none() && !matches!(types.shape(ty, line)?, Shape::Opt(_)) {
            true => TypeExpr::Opt(Box::new(ty.clone())),
            false => ty.clone(),
        };
        out.options.push(option(types, &p.name, &seen, f.default.as_ref(), notes.of(&p.name), line)?);
        out.declared.push(f.declared);
        out.given.push(f.read);
    }
    Ok(out)
}

pub fn derive(types: &Types, service: &ServiceDef, about: Option<&Doc>, ask: &Ask, module: &mut Module) -> Result<()> {
    let name = &service.name;
    if let Some(op) = service.ops.iter().find(|o| o.name == "cli") {
        return Err(Error::new(format!("Cli writes {name}.cli, so an operation cannot be called cli"), op.pos.line));
    }
    let program = ask.setting("name").map_or_else(|| kebab(name), str::to_string);
    module.uses("sys", "sys");
    module.uses_of(types, service);
    module.claim("cli", ask.line)?;
    let (mut choices, mut branches, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for op in &service.ops {
        let flags = op.params.iter().filter_map(|p| Some((p, types.shape(p.ty.as_ref()?, op.pos.line).ok()?)));
        let mut names: Vec<String> = Vec::new();
        for (p, shape) in flags {
            names.push(p.name.clone());
            if let Shape::Record(fields) = shape.base() {
                names.extend(fields.iter().map(|f| f.name.clone()));
            }
        }
        let notes = Notes::read(op.doc.as_ref(), &names.iter().map(String::as_str).collect::<Vec<_>>());
        let made = command(types, op, &notes)?;
        let (word, help) = (kebab(&op.name), notes.about.trim_end_matches('.'));
        choices.push(format!("{{help: {}, name: \"{word}\"}}", string(help)));
        branches.push(format!("  if chosen == \"{word}\" {{\n    _run_{}(args[1:])\n  }}", op.name));
        let constant = format!("_{}", op.name.to_uppercase());
        module.add(format!(
            "let {constant} = {{about: {}, name: {}, options: {}}}",
            string(&notes.about),
            string(&format!("{program} {word}")),
            if made.options.is_empty() { "[] as sys.Option[]".to_string() } else { list(&made.options) }
        ));
        let call = format!("{name}.{}({})", op.name, made.given.join(", "));
        let reply = match op.ret.as_ref().map(|t| types.shape(t, op.pos.line)).transpose()? {
            None | Some(Shape::Nil) => format!("  {call}"),
            Some(Shape::Stream(_)) => format!("  for item in {call} {{\n    print(item)\n  }}"),
            Some(_) => format!("  print({call})"),
        };
        runs.push(if made.names.is_empty() {
            format!("fn _run_{}(args: str[]) -> nil {{\n  sys.flags({constant}, args)\n{reply}\n}}", op.name)
        } else {
            format!(
                "fn _run_{}(args: str[]) -> nil {{\n  let found, issues = sys.flags({constant}, args) as {{{}}}\n  \
                 if found == missing {{\n    fail(sys.misuse({constant}, issues))\n  }}\n{reply}\n}}",
                op.name,
                made.declared.join(", ")
            )
        });
    }
    let about = Notes::read(about, &[]).about;
    module.add(format!("let _COMMANDS = {}", list(&choices)));
    module.add(format!(
        "{}\nfn cli(args: str[] = sys.args()) -> nil {{\n  let chosen = sys.choose({}, {}, _COMMANDS, args)\n{}\n}}",
        doc(&format!("Run the operation a command line names against the {name} that is provided, and print what it gives back.")),
        string(&program),
        string(&about),
        branches.join("\n")
    ));
    runs.into_iter().for_each(|r| module.add(r));
    Ok(())
}
