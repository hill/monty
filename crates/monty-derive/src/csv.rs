use crate::module::{doc, Module};
use crate::types::kind_of;
use crate::On;
use monty_syntax::Result;

pub fn derive(on: &On, module: &mut Module) -> Result<()> {
    let (name, line) = (on.name, on.ask.line);
    let mut kinds = Vec::new();
    for f in on.fields()? {
        let kind = kind_of(on.types, &f.ty, f.default.is_some(), line)?;
        // A cell holds one value, so a list travels inside it as JSON.
        let kind = if kind.contains("[]") { format!("json{}", if kind.ends_with('?') { "?" } else { "" }) } else { kind };
        kinds.push(format!("{}: \"{kind}\"", f.name));
    }
    module.uses("csv", "csv");
    for public in ["read_csv", "stream_csv", "write_csv"] {
        module.claim(public, line)?;
    }
    let kinds = kinds.join(", ");
    module.add(format!("let _CELLS = {{{kinds}}}"));
    module.add(format!(
        "{}\nfn read_csv(path: str) -> {name}[] {{\n  return csv.typed(path, _CELLS) as {name}[]\n}}",
        doc(&format!("Every {name} in a file with a header. A cell that does not fit stops the program and lists every row that has one."))
    ));
    module.add(format!(
        "{}\nfn stream_csv(path: str) -> Stream[{name}] {{\n  return csv.typed_rows(path, _CELLS).map(fn(row: Json) => row as {name})\n}}",
        doc(&format!("Each {name} as it is read, for a file larger than memory."))
    ));
    module.add(format!(
        "{}\nfn write_csv(path: str, rows: {name}[]) -> num {{\n  return csv.write(path, rows)\n}}",
        doc("Write a file with a header, replacing what was there, and return how many rows went in.")
    ));
    Ok(())
}
