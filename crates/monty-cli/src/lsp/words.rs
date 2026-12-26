//! What the words and symbols of the language mean, for a hover.

use super::members::{declarations, Kind, Member};
use std::collections::HashMap;

pub const BUILTINS: &str = include_str!("builtins.mt");

/// The builtins that take an argument by name.
const NAMED: &[(&str, &[&str])] =
    &[("slider", &["value", "step", "label"]), ("observe", &["sd"]), ("connect", &["timeout", "tls"])];

pub fn builtins() -> Vec<Member> {
    let tree = monty_syntax::parse(BUILTINS).unwrap_or_default();
    let mut all = declarations(&tree, None, &HashMap::new());
    for m in &mut all {
        m.home = None;
        if let Some(call) = &mut m.call {
            let named = NAMED.iter().find(|(name, _)| *name == m.name).map_or(&[][..], |(_, n)| n);
            call.nameable = named.iter().map(|n| n.to_string()).collect();
        }
    }
    all
}

/// The services the host answers.
pub fn host() -> Vec<Member> {
    let tree = monty_syntax::parse(monty_check::services::PRELUDE_SOURCE).unwrap_or_default();
    let mut all = declarations(&tree, None, &HashMap::new());
    all.retain(|m| m.kind == Kind::Service);
    all.iter_mut().for_each(|m| m.home = None);
    all
}

pub const WORDS: &[(&str, &str, &str)] = &[
    ("~", "media ~ \"text\" -> num", "How alike they are, from 0 to about 1."),
    ("@", "evidence @ 0.9 -> bool", "Whether the evidence holds with that much confidence. On a list of regions it keeps the ones that do."),
    ("??", "value ?? fallback", "The fallback when the value is `missing`. It runs only then."),
    ("?.", "value?.name", "The field or method when there is a value, and `missing` when there is not."),
    ("**", "base ** power -> num", "The base raised to a power."),
    ("&", "type Seen = Receipt & {at: dur}", "The fields of both records."),
    ("|", "prior | evidence", "The distribution once the evidence is known to hold."),
    ("|>", "x |> f(a)", "Calls `f(x, a)`."),
    ("to", "20 to 40 -> Dist[num]", "An estimate whose 90% interval is that range. It is lognormal when both ends are positive."),
    ("near", "a near b -> bool", "Equal to within one part in a million, or to within the tolerance after `within`."),
    ("within", "a near b within 0.2", "The largest difference `near` accepts."),
    ("as", "raw as T", "The value as a `T`, or an error that lists every part that does not fit. `as?` gives `missing` instead."),
    ("where", "num where it >= 0", "The values of a type that pass a test. `it` is the value."),
    ("match", "match value { pattern => result }", "The arm whose pattern fits. Every case has to have one."),
    ("yield", "yield value", "The next element of the stream this function returns."),
    ("service", "service Name { fn op() -> T }", "Something a program reaches outside itself. A layer answers it."),
    ("layer", "layer Name: Service { fn op() -> T { ... } }", "One way to answer a service."),
    ("provide", "provide Layer { ... }", "Runs a block with services answered by those layers."),
    ("needs", "fn f() -> T needs { Fs }", "The most a function may reach. `needs {}` says it reaches nothing."),
];

pub const ATTRIBUTES: &[(&str, &str, &str)] = &[
    ("derive", "@derive(Row, Csv)", "Writes functions from the declaration below. `monty expand` prints them."),
    ("get", "@get(\"/users/{id}\")", "The route that reads through this operation."),
    ("post", "@post(\"/users\")", "The route that creates through this operation. A record argument is the body."),
    ("put", "@put(\"/users/{id}\")", "The route that replaces through this operation. A record argument is the body."),
    ("delete", "@delete(\"/users/{id}\")", "The route that removes through this operation."),
];

/// Each derive, whether it goes on a type or on a service, and what it writes.
pub const DERIVES: &[(&str, bool, &str)] = &[
    ("Row", true, "Keeps the record in SQLite, with `create`, `insert`, `find`, `where`, `update` and `delete`."),
    ("Csv", true, "Reads and writes files with a header, with `read_csv`, `stream_csv` and `write_csv`."),
    ("Args", true, "Reads a command line, with `parse` and `usage`."),
    ("Gen", true, "Makes values up, with `gen` for a test's cases and `draw` for one value."),
    ("Http", false, "Serves the operations, with `handle`, `serve`, `client` and `openapi`."),
    ("Cli", false, "Gives each operation a command, with `cli`."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_is_described() {
        let described = builtins();
        for name in monty_check::builtins::NAMES {
            let found = described.iter().find(|m| m.name == *name);
            assert!(found.is_some_and(|m| !m.doc.is_empty()), "{name}");
        }
        assert_eq!(described.len(), monty_check::builtins::NAMES.len());
    }

    #[test]
    fn every_derive_exists() {
        for (name, on_type, doc) in DERIVES {
            let source = match on_type {
                true => format!("@derive({name})\ntype T = {{id: num?, sku: str}}\n"),
                false => format!("@derive({name})\nservice T {{\n  @get(\"/\")\n  fn get() -> str\n}}\n"),
            };
            let tree = monty_syntax::parse(&source).expect("the declaration parses");
            let written = monty_derive::expand(&tree).expect("the derive applies");
            for function in doc.split('`').skip(1).step_by(2) {
                let declares = |word: &str, open: char| written[0].1.contains(&format!("{word} {function}{open}"));
                assert!(declares("fn", '(') || declares("fn", '[') || declares("layer", '('), "{name}.{function}");
            }
        }
    }
}
