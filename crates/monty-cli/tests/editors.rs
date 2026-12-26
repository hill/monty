//! The word lists the editor grammars carry. Vim, Emacs, TextMate and the
//! tree-sitter queries cannot ask Monty for its words, so each keeps a copy
//! in a marked region, and this holds every copy to the lists the checker
//! uses. `just editor-words` writes them.

use monty_check::{builtins, signatures};
use monty_syntax::lexer::KEYWORDS;
use monty_syntax::parser::BUILTIN_TYPES;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Words the parser knows by where they stand, so a variable may still be
/// called `to`. An editor marks them everywhere.
const SOFT: &[&str] = &["fails", "near", "to", "where", "within", "struct"];

/// Every keyword, split the way a highlighter wants it.
const CONDITIONAL: &[&str] = &["if", "else", "match"];
const REPEAT: &[&str] = &["for", "while", "break", "continue"];
const JUMP: &[&str] = &["return", "yield"];
const STATEMENT: &[&str] = &["let", "test", "assert"];
const STORAGE: &[&str] = &["fn", "type", "use", "native", "foreign", "struct"];
const OPERATOR: &[&str] = &["and", "or", "not", "in", "as", "fails", "near", "to", "where", "within"];
const BOOLEAN: &[&str] = &["true", "false"];
const CONSTANT: &[&str] = &["missing"];

/// The types that take other types, and the ones only a `foreign` block has.
/// `out` is left out, because it is far too ordinary a name to mark.
const MORE_TYPES: &[&str] = &["Dist", "Stream", "Map", "Set", "Table", "Column", "list", "cstr", "f64", "i32", "i64"];

struct Words {
    types: Vec<&'static str>,
    builtins: Vec<&'static str>,
    methods: Vec<&'static str>,
}

fn sorted(words: impl IntoIterator<Item = &'static str>) -> Vec<&'static str> {
    words.into_iter().collect::<BTreeSet<_>>().into_iter().collect()
}

fn words() -> Words {
    Words {
        types: sorted(BUILTIN_TYPES.iter().chain(MORE_TYPES).copied()),
        builtins: sorted(builtins::NAMES.iter().copied()),
        methods: sorted(signatures::table().all().iter().map(|s| s.name)),
    }
}

/// Lines that each open with `prefix`, none longer than an editor's file has.
fn wrap(words: &[&str], prefix: &str) -> String {
    let (mut lines, mut line) = (Vec::new(), prefix.to_string());
    for word in words {
        if line.len() + 1 + word.len() > 88 && line != prefix {
            lines.push(std::mem::replace(&mut line, prefix.to_string()));
        }
        line += &if line == prefix { word.to_string() } else { format!(" {word}") };
    }
    lines.push(line);
    lines.join("\n")
}

fn quoted(words: &[&str]) -> String {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in words {
        if !line.is_empty() && 4 + line.len() + 3 + word.len() > 76 {
            lines.push(format!("    {}", std::mem::take(&mut line)));
        }
        line += &format!("{}\"{word}\"", if line.is_empty() { "" } else { " " });
    }
    lines.push(format!("    {line}"));
    lines.join("\n")
}

fn vim(w: &Words) -> Vec<(&'static str, String)> {
    let groups = [
        ("Conditional", CONDITIONAL),
        ("Repeat", REPEAT),
        ("Statement", JUMP),
        ("Keyword", STATEMENT),
        ("Storage", STORAGE),
        ("Operator", OPERATOR),
        ("Boolean", BOOLEAN),
        ("Constant", CONSTANT),
    ];
    let line = |(name, words): &(&str, &[&str])| wrap(words, &format!("syn keyword monty{name} "));
    vec![
        ("keywords", groups.iter().map(line).collect::<Vec<_>>().join("\n")),
        ("types", wrap(&w.types, "syn keyword montyType ")),
        ("builtins", wrap(&w.builtins, "syn keyword montyBuiltin ")),
    ]
}

fn emacs(w: &Words) -> Vec<(&'static str, String)> {
    let list = |name: &str, words: &[&str], doc: &str| {
        format!("(defconst monty--{name}\n  '({})\n  \"{doc}\")", quoted(words).trim_start())
    };
    let keywords = [
        list("keywords", &[JUMP, STATEMENT].concat(), "Words that introduce a statement."),
        list("storage", STORAGE, "Words that declare a name."),
        list("control", &[CONDITIONAL, REPEAT].concat(), "Words that branch or loop."),
        list("operators", OPERATOR, "Words that operate on values."),
        list("constants", &[BOOLEAN, CONSTANT].concat(), "Literal values written as words."),
    ];
    vec![
        ("keywords", keywords.join("\n\n")),
        ("types", list("types", &w.types, "Types the language supplies.")),
        ("builtins", list("builtins", &w.builtins, "Functions available without an import.")),
    ]
}

fn queries(w: &Words) -> Vec<(&'static str, String)> {
    let any = |head: &str, capture: &str, words: &[&str]| {
        format!("({head} @{capture}\n  (#any-of? @{capture}\n{}))", quoted(words))
    };
    vec![
        ("builtins", any("call\n  function: (identifier)", "function.builtin", &w.builtins)),
        ("types", any("(type_identifier)", "type.builtin", &w.types)),
        // The grammar tells a method call from an attribute, so only a
        // program's own method of the same name is marked wrongly.
        ("methods", any("method_call\n  method: (identifier)", "function.builtin", &w.methods)),
    ]
}

fn splice(mut text: String, mark: &str, regions: Vec<(&str, String)>) -> String {
    for (name, body) in regions {
        let open = format!("{mark} >>> generated: {name}\n");
        let from = text.find(&open).unwrap_or_else(|| panic!("no region called {name}")) + open.len();
        let to = from + text[from..].find(&format!("\n{mark} <<< generated")).expect("the region ends");
        text.replace_range(from..to, &body);
    }
    text
}

/// JSON has no comments, so the marker is the key each list belongs to.
fn textmate(text: &str, w: &Words) -> String {
    let mut data: serde_json::Value = serde_json::from_str(text).expect("the grammar is JSON");
    let repo = &mut data["repository"];
    let any = |words: &[&str]| format!(r"\b({})\b", words.join("|"));
    let logical: Vec<&str> = OPERATOR.iter().copied().filter(|w| *w != "in").collect();
    for pattern in repo["keyword"]["patterns"].as_array_mut().expect("the keyword patterns") {
        let words = match pattern["name"].as_str() {
            Some("keyword.control.monty") => [CONDITIONAL, REPEAT, JUMP, &["in", "assert"]].concat(),
            Some("storage.type.monty") => [STORAGE, &["let", "test"]].concat(),
            Some("keyword.operator.logical.monty") => logical.clone(),
            other => panic!("nothing fills {other:?}"),
        };
        pattern["match"] = any(&words).into();
    }
    repo["constant"]["match"] = any(&[BOOLEAN, CONSTANT].concat()).into();
    repo["type"]["match"] = any(&w.types).into();
    repo["builtin"]["match"] = format!(r"{}(?=\s*\()", any(&w.builtins).trim_end_matches(r"\b")).into();
    serde_json::to_string_pretty(&data).expect("JSON prints") + "\n"
}

#[test]
fn every_keyword_is_in_one_group() {
    let groups = [CONDITIONAL, REPEAT, JUMP, STATEMENT, STORAGE, OPERATOR, BOOLEAN, CONSTANT].concat();
    let hard: Vec<&str> = groups.iter().copied().filter(|w| !SOFT.contains(w)).collect();
    assert_eq!(hard.len(), KEYWORDS.len());
    assert_eq!(sorted(hard), sorted(KEYWORDS.iter().copied()));
}

#[test]
fn the_editors_carry_the_words_of_the_language() {
    let editors = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../editors");
    let write = std::env::var_os("MONTY_WRITE_EDITORS").is_some();
    let w = words();
    for file in [
        "vim/syntax/monty.vim",
        "emacs/monty-mode.el",
        "tree-sitter-monty/queries/highlights.scm",
        "vscode/syntaxes/monty.tmLanguage.json",
    ] {
        let path = editors.join(file);
        let held = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
        let wanted = match file.rsplit('.').next() {
            Some("vim") => splice(held.clone(), "\"", vim(&w)),
            Some("el") => splice(held.clone(), ";;", emacs(&w)),
            Some("scm") => splice(held.clone(), ";", queries(&w)),
            _ => textmate(&held, &w),
        };
        if write {
            std::fs::write(&path, wanted).unwrap_or_else(|e| panic!("{file}: {e}"));
        } else {
            assert!(held == wanted, "editors/{file} is out of step with the language, so run `just editor-words`");
        }
    }
}
