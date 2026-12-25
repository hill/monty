//! The module a set of derives writes, and the words that go into one.

use crate::types::{packages, Types};
use monty_syntax::ast::{Doc, ServiceDef};
use monty_syntax::format::{format_source, string};
use monty_syntax::{Error, Result};

#[derive(Default)]
pub struct Module {
    derives: Vec<&'static str>,
    uses: Vec<(String, String)>,
    items: Vec<String>,
    /// Every public name so far, and the derive it came from.
    names: Vec<(String, &'static str)>,
}

impl Module {
    pub fn begin(&mut self, derive: &'static str) {
        self.derives.push(derive);
    }

    pub fn uses(&mut self, path: &str, alias: &str) {
        let entry = (path.to_string(), alias.to_string());
        if !self.uses.contains(&entry) {
            self.uses.push(entry);
        }
    }

    /// The packages the types of a service come from, under the names the
    /// file knows them by.
    pub fn uses_of(&mut self, types: &Types, service: &ServiceDef) {
        let mut found = Vec::new();
        for op in &service.ops {
            op.params.iter().filter_map(|p| p.ty.as_ref()).chain(&op.ret).for_each(|t| packages(t, &mut found));
        }
        for alias in found {
            if let Some(path) = types.uses.get(alias) {
                self.uses(path, alias);
            }
        }
    }

    /// Adds a declaration, unless an earlier derive already wrote the same.
    pub fn add(&mut self, item: impl Into<String>) {
        let item = item.into();
        if !self.items.contains(&item) {
            self.items.push(item);
        }
    }

    /// Claims a public name, which two derives cannot both have.
    pub fn claim(&mut self, name: &str, line: u32) -> Result<()> {
        let derive = self.derives.last().copied().unwrap_or_default();
        if let Some((_, other)) = self.names.iter().find(|(n, _)| n == name) {
            return Err(Error::new(format!("{other} and {derive} both write a function named {name}"), line));
        }
        self.names.push((name.to_string(), derive));
        Ok(())
    }

    pub fn source(&self, name: &str) -> Result<String> {
        let mut out = format!("# What @derive({}) gives {name}.\n\n", self.derives.join(", "));
        for (path, alias) in &self.uses {
            out += &if alias == path { format!("use {}\n", string(path)) } else { format!("use {} as {alias}\n", string(path)) };
        }
        for item in &self.items {
            out += &format!("\n{item}\n");
        }
        // The layout is the formatter's, so expanding a type reads like a file
        // somebody wrote and formatted.
        format_source(&out).map_err(|e| Error::new(format!("a derive on {name} wrote monty that does not parse: {}", e.message), 0))
    }
}

/// `OrderLine` as `order_line`.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let starts = c.is_uppercase()
            && i > 0
            && (!chars[i - 1].is_uppercase() || chars.get(i + 1).is_some_and(|n| n.is_lowercase()));
        if starts && !out.ends_with('_') {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

pub fn kebab(name: &str) -> String {
    snake(name).replace('_', "-")
}

/// Words as a doc comment, wrapped where a line of code would be.
pub fn doc(text: &str) -> String {
    let mut lines = vec![String::from("##")];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("there is always a line");
        if line.chars().count() + word.chars().count() > 76 {
            lines.push(format!("## {word}"));
        } else {
            line.push(' ');
            line.push_str(word);
        }
    }
    lines.join("\n")
}

/// A doc comment split into what it says of the whole and what it says of
/// each name. A line such as `times: how often to say it` is about `times`.
pub struct Notes {
    pub about: String,
    notes: Vec<(String, String)>,
}

impl Notes {
    pub fn read(doc: Option<&Doc>, names: &[&str]) -> Notes {
        let (mut about, mut notes) = (Vec::new(), Vec::<(String, String)>::new());
        let mut inside = false;
        for line in doc.map(|d| d.text.lines()).into_iter().flatten() {
            let text = line.trim();
            let bare = text.strip_prefix("- ").unwrap_or(text);
            let named = bare.split_once(':').filter(|(name, _)| names.contains(name));
            match named {
                Some((name, rest)) => {
                    notes.push((name.to_string(), rest.trim().to_string()));
                    inside = true;
                }
                None if inside && !text.is_empty() => {
                    let last = &mut notes.last_mut().expect("a note was just opened").1;
                    last.push(' ');
                    last.push_str(text);
                }
                None => {
                    inside = false;
                    about.push(text);
                }
            }
        }
        // Only the opening paragraph. The rest is for whoever reads the code.
        let first: Vec<&str> = about.iter().skip_while(|l| l.is_empty()).take_while(|l| !l.is_empty()).copied().collect();
        Notes { about: first.join(" "), notes }
    }

    pub fn of(&self, name: &str) -> &str {
        self.notes.iter().find(|(n, _)| n == name).map_or("", |(_, note)| note)
    }
}

/// `items` one to a line, as a list the formatter leaves broken.
pub fn list(items: &[String]) -> String {
    match items {
        [] => "[]".into(),
        _ => format!("[\n{},\n]", items.join(",\n")),
    }
}

/// A name for something generated that no name in `taken` hides.
pub fn fresh(wanted: &str, taken: &[&str]) -> String {
    let mut name = wanted.to_string();
    while taken.contains(&name.as_str()) {
        name.push('_');
    }
    name
}

/// `A`, `an Order`: the article a type's name takes.
pub fn article(name: &str) -> String {
    let vowel = name.starts_with(['A', 'E', 'I', 'O', 'a', 'e', 'i', 'o']);
    format!("{} {name}", if vowel { "an" } else { "a" })
}
