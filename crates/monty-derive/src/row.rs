use crate::module::{article, doc, list, snake, Module};
use crate::types::Shape;
use crate::On;
use monty_syntax::ast::{Lit, TypeField};
use monty_syntax::format::{number, string};
use monty_syntax::{Error, Result};

/// Words SQLite reads as its own, from <https://sqlite.org/lang_keywords.html>.
const RESERVED: &str = " abort action add after all alter always analyze and as asc attach autoincrement before begin \
between by cascade case cast check collate column commit conflict constraint create cross current current_date \
current_time current_timestamp database default deferrable deferred delete desc detach distinct do drop each else end \
escape except exclude exclusive exists explain fail filter first following for foreign from full generated glob group \
groups having if ignore immediate in index indexed initially inner insert instead intersect into is isnull join key \
last left like limit match materialized natural no not nothing notnull null nulls of offset on or order others outer \
over partition plan pragma preceding primary query raise range recursive references regexp reindex release rename \
replace restrict returning right rollback row rows savepoint select set table temp temporary then ties to transaction \
trigger unbounded union unique update using vacuum values view virtual when where window with without ";

/// An identifier, in quotes only when SQL would read it as something else.
fn sql(name: &str) -> String {
    let plain = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !RESERVED.contains(&format!(" {name} "));
    if plain { name.to_string() } else { format!("\"{}\"", name.replace('"', "\"\"")) }
}

/// An English plural, near enough for the name of a table.
fn plural(name: &str) -> String {
    let before_y = name.strip_suffix('y').filter(|s| !s.ends_with(['a', 'e', 'i', 'o', 'u']));
    match before_y {
        Some(stem) => format!("{stem}ies"),
        None if ["s", "x", "z", "ch", "sh"].iter().any(|e| name.ends_with(e)) => format!("{name}es"),
        None => format!("{name}s"),
    }
}

struct Column {
    name: String,
    declared: String,
    /// JSON the driver would otherwise store as the plain text inside it.
    sealed: bool,
}

fn column(on: &On, field: &TypeField, is_key: bool) -> Result<Column> {
    let mut shape = on.types.shape(&field.ty, on.ask.line)?;
    let optional = matches!(shape, Shape::Opt(_));
    if let Shape::Opt(inner) = &shape {
        shape = on.types.shape(inner, on.ask.line)?;
    }
    let sort = match shape.kind() {
        "num" if is_key => "integer",
        "num" | "dur" => "real",
        "bool" => "boolean",
        "str" => "text",
        _ => "json text",
    };
    if is_key && !matches!(sort, "integer" | "text") {
        return Err(Error::new(format!("{} cannot be the key, because it is not a num or a str", field.name), on.ask.line));
    }
    let mut declared = format!("{} {sort}", sql(&field.name));
    if is_key {
        declared += " primary key";
    }
    // SQLite gives an integer key its number when none is supplied.
    if !(optional || is_key && sort == "integer") {
        declared += " not null";
    }
    if let Some(default) = &field.default {
        declared += &match default {
            Lit::Str(s) => format!(" default '{}'", s.replace('\'', "''")),
            Lit::Num(n) | Lit::Dur(n) => format!(" default {}", number(*n)),
            Lit::Bool(b) => format!(" default {}", u8::from(*b)),
        };
    }
    let sealed = matches!(shape.base(), Shape::Json | Shape::Foreign(_));
    Ok(Column { name: field.name.clone(), declared, sealed })
}

pub fn derive(on: &On, module: &mut Module) -> Result<()> {
    let (name, line) = (on.name, on.ask.line);
    let fields = on.fields()?;
    let wanted = on.ask.setting("key");
    let key = fields.iter().find(|f| f.name == wanted.unwrap_or("id"));
    if let (Some(wanted), None) = (wanted, key) {
        return Err(Error::new(format!("{name} has no field {wanted} to be its key"), line));
    }
    let columns = fields
        .iter()
        .map(|f| column(on, f, key.is_some_and(|k| k.name == f.name)))
        .collect::<Result<Vec<_>>>()?;
    let table = on.ask.setting("table").map_or_else(|| plural(&snake(name)), str::to_string);
    let target = sql(&table);
    let named = columns.iter().map(|c| sql(&c.name)).collect::<Vec<_>>().join(", ");
    let places = columns.iter().map(|c| format!(":{}", c.name)).collect::<Vec<_>>().join(", ");
    let sealed: Vec<String> =
        columns.iter().filter(|c| c.sealed).map(|c| format!("{0}: json_of(row.{0}).text()", c.name)).collect();
    let stored = if sealed.is_empty() { "row".to_string() } else { format!("{{...row, {}}}", sealed.join(", ")) };
    let select = format!("select {named} from {target}");
    let one = article(name);

    module.uses("sqlite", "sqlite");
    let mut add = |public: &str, about: &str, body: String| -> Result<()> {
        module.claim(public, line)?;
        module.add(format!("{}\nfn {public}{body}", doc(about)));
        Ok(())
    };
    let declared: Vec<String> = columns.iter().map(|c| string(&c.declared)).collect();
    add(
        "create",
        &format!("Make the {table} table, unless it is already there."),
        format!(
            "(db: sqlite.Db) -> nil {{\n  let columns = {}\n  db.run(\"create table if not exists {} (${{columns.join(\", \")}})\")\n}}",
            list(&declared),
            inner(&target)
        ),
    )?;
    add(
        "insert",
        &format!("Store {one} and give it back as the table now holds it, with any key the database chose."),
        format!(
            "(db: sqlite.Db, row: {name}) -> {name} {{\n  db.execute({}, {stored})\n  return db.first({}) as {name}\n}}",
            string(&format!("insert into {target} ({named}) values ({places})")),
            string(&format!("{select} where rowid = last_insert_rowid()"))
        ),
    )?;
    let batch = if sealed.is_empty() { "rows".to_string() } else { format!("rows.map(fn(row: {name}) => {stored})") };
    add(
        "insert_all",
        "Store many at once and return how many that was. Either all of them land or none do.",
        format!("(db: sqlite.Db, rows: {name}[]) -> num {{\n  return db.insert_all({}, {batch})\n}}", string(&table)),
    )?;
    add(
        "all",
        &format!("Every {name} in the table."),
        format!("(db: sqlite.Db) -> {name}[] {{\n  return db.all({}) as {name}[]\n}}", string(&select)),
    )?;
    if let Some(key) = key {
        let k = &key.name;
        // A key that breaks its constraint is on no row, so any text or number
        // may be looked for.
        let shape = on.types.shape(&key.ty, line)?;
        let bare = match &shape {
            Shape::Opt(inner) => on.types.shape(inner, line)?.kind(),
            shape => shape.kind(),
        };
        let is = format!("where {} = :{k}", sql(k));
        add(
            "find",
            &format!("The {name} with this {k}, or missing when there is none."),
            format!(
                "(db: sqlite.Db, {k}: {bare}) -> {name}? {{\n  return db.one({}, {{{k}: {k}}}) as {name}?\n}}",
                string(&format!("{select} {is}"))
            ),
        )?;
        let sets: Vec<String> =
            columns.iter().filter(|c| c.name != *k).map(|c| format!("{} = :{}", sql(&c.name), c.name)).collect();
        if !sets.is_empty() {
            add(
                "update",
                &format!("Replace the {name} that has this one's {k}, and say whether there was one."),
                format!(
                    "(db: sqlite.Db, row: {name}) -> bool {{\n  return db.execute({}, {stored}) > 0\n}}",
                    string(&format!("update {target} set {} {is}", sets.join(", ")))
                ),
            )?;
        }
        add(
            "delete",
            &format!("Remove the {name} with this {k}, and say whether there was one."),
            format!(
                "(db: sqlite.Db, {k}: {bare}) -> bool {{\n  return db.execute({}, {{{k}: {k}}}) > 0\n}}",
                string(&format!("delete from {target} {is}"))
            ),
        )?;
    }
    add(
        "where",
        &format!("Every {name} a condition holds for. Values go in the parameters, as in `{name}.where(db, \"{} = :v\", {{v: 1}})`, and never into the text.", columns[0].name),
        format!(
            "[P](db: sqlite.Db, condition: str, params: P) -> {name}[] {{\n  return db.query(\"{} where ${{condition}}\", params) as {name}[]\n}}",
            inner(&select)
        ),
    )
}

/// Text for the inside of a longer string literal.
fn inner(text: &str) -> String {
    let quoted = string(text);
    quoted[1..quoted.len() - 1].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_take_a_plural_name() {
        let all: Vec<_> = ["user", "category", "day", "box", "branch", "order_line"].map(plural).into();
        assert_eq!(all, ["users", "categories", "days", "boxes", "branches", "order_lines"]);
        assert_eq!(snake("OrderLine"), "order_line");
        assert_eq!(snake("HTTPCall"), "http_call");
    }

    #[test]
    fn only_an_awkward_name_is_quoted() {
        assert_eq!(sql("total"), "total");
        assert_eq!(sql("order"), "\"order\"");
        assert_eq!(sql("Total"), "\"Total\"");
        assert_eq!(sql("a\"; drop"), "\"a\"\"; drop\"");
    }
}
