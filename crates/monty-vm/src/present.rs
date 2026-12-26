//! What a value looks like in print.

use crate::machine::Machine;
use crate::text;
use crate::value::{Col, Json, List, Table};
use crate::Value;

/// A column prints whole up to this many values. A reader can use none of
/// the ten thousandth, so a longer one shows its first few and a count.
const SHOWN: usize = 12;
const HEAD: usize = 6;
const WIDTH: usize = 60;
/// How far in a value still gets lines of its own.
const DEEP: usize = 32;

impl Machine {
    /// A value on one line, a string in quotes.
    pub fn pretty(&mut self, v: &Value) -> String {
        let mut out = String::new();
        self.write(v, &mut out);
        out
    }

    fn join(&mut self, items: impl IntoIterator<Item = Value>, out: &mut String) {
        for (i, v) in items.into_iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            self.write(&v, out);
        }
    }

    fn write(&mut self, v: &Value, out: &mut String) {
        if self.within(v, |m| m.spell(v, out)).is_none() {
            out.push_str("...");
        }
    }

    fn spell(&mut self, v: &Value, out: &mut String) {
        match v {
            Value::Nil | Value::Unset => out.push_str("()"),
            Value::Sym(_) => crate::trace::spoil(),
            Value::Missing => out.push_str("missing"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Num(n) => out.push_str(&text::number(*n)),
            Value::Dur(s) => out.push_str(&text::duration(*s)),
            Value::Str(s) => out.push_str(&text::string_source(s.as_str())),
            Value::List(l) => {
                out.push('[');
                let items = l.borrow().to_values();
                self.join(items, out);
                out.push(']');
            }
            Value::Tuple(items) => {
                out.push('(');
                self.join(items.iter().cloned(), out);
                out.push(')');
            }
            Value::Record(r) => {
                out.push('{');
                let values = r.values.borrow().clone();
                for (i, (name, v)) in r.shape.names.iter().zip(&values).enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(name);
                    out.push_str(": ");
                    self.write(v, out);
                }
                out.push('}');
            }
            Value::Map(m) => {
                out.push_str("Map{");
                let items: Vec<_> = m.borrow().iter().map(|(k, v)| (k.0.clone(), v.clone())).collect();
                for (i, (k, v)) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    self.write(k, out);
                    out.push_str(": ");
                    self.write(v, out);
                }
                out.push('}');
            }
            Value::Set(s) => {
                out.push_str("Set{");
                let items: Vec<_> = s.borrow().iter().map(|k| k.0.clone()).collect();
                self.join(items, out);
                out.push('}');
            }
            Value::Json(j) => out.push_str(&match &**j {
                Json::Object(o) => format!("<json object, {} fields>", o.len()),
                Json::Array(a) => format!("<json list, {} items>", a.len()),
                other => format!("<json {}>", kind(other)),
            }),
            Value::Dist(d) => {
                let text = self.dist_text(d);
                out.push_str(&text);
            }
            Value::Col(c) => {
                out.push_str("Column");
                self.preview(c, out);
            }
            Value::Table(t) => {
                out.push_str("Table{");
                let t = t.borrow();
                let Table { shape, cols } = &*t;
                for (i, (name, col)) in shape.names.iter().zip(cols).enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(name);
                    out.push_str(": ");
                    self.preview(col, out);
                }
                out.push('}');
            }
            Value::Native(f) => out.push_str(&format!("<builtin {}>", f.name)),
            Value::Builtin(f) => out.push_str(&format!("<builtin {}>", f.name)),
            Value::Fn(f) => out.push_str(&f.present()),
            Value::Object(o) => match o.as_any().downcast_ref::<crate::builtins::View>() {
                Some(view) => {
                    let text = self.view_text(view);
                    out.push_str(&text);
                }
                None => out.push_str(&o.present()),
            },
            Value::Cell(c) => {
                let inner = c.borrow().clone();
                self.write(&inner, out);
            }
        }
    }

    fn preview(&mut self, c: &Col, out: &mut String) {
        out.push('[');
        if c.len() <= SHOWN {
            self.join(c.iter(), out);
        } else {
            self.join(c.iter().take(HEAD), out);
            out.push_str(&format!(", ... {} more", c.len() - HEAD));
        }
        out.push(']');
    }

    /// A value over as many lines as it needs, one entry to a line once it
    /// is too wide for one. A string stands as it is.
    pub fn present(&mut self, v: &Value) -> String {
        self.block(v, 0)
    }

    /// The same, with a string standing for itself, as `print` shows one.
    pub fn display(&mut self, v: &Value) -> String {
        match v {
            Value::Str(s) => s.as_str().to_string(),
            v => self.block(v, 0),
        }
    }

    fn block(&mut self, v: &Value, depth: usize) -> String {
        if let Value::Json(j) = v {
            return text::json_block(j).replace('\n', &format!("\n{}", "  ".repeat(depth)));
        }
        let inline = self.pretty(v);
        if depth > DEEP || inline.chars().take(WIDTH + 1).count() <= WIDTH {
            return inline;
        }
        self.within(v, |m| m.entries(v, depth)).flatten().unwrap_or(inline)
    }

    /// One entry to a line, for a value that has entries.
    fn entries(&mut self, v: &Value, depth: usize) -> Option<String> {
        let pad = "  ".repeat(depth + 1);
        let (open, close, entries): (&str, &str, Vec<String>) = match v {
            Value::Record(r) => {
                let values = r.values.borrow().clone();
                let entries = r.shape.names.iter().zip(&values);
                ("{", "}", entries.map(|(k, v)| format!("{pad}{k}: {}", self.block(v, depth + 1))).collect())
            }
            Value::Map(m) => {
                let items: Vec<_> = m.borrow().iter().map(|(k, v)| (k.0.clone(), v.clone())).collect();
                let line = |(k, v): &(Value, Value)| format!("{pad}{}: {}", self.pretty(k), self.block(v, depth + 1));
                ("Map{", "}", items.iter().map(line).collect())
            }
            Value::Set(s) => {
                let items: Vec<_> = s.borrow().iter().map(|k| k.0.clone()).collect();
                ("Set{", "}", items.iter().map(|v| format!("{pad}{}", self.block(v, depth + 1))).collect())
            }
            Value::List(l) => {
                let items = match &*l.borrow() {
                    List::Any(v) => v.clone(),
                    nums => nums.to_values(),
                };
                ("[", "]", items.iter().map(|v| format!("{pad}{}", self.block(v, depth + 1))).collect())
            }
            _ => return None,
        };
        Some(format!("{open}\n{},\n{}{close}", entries.join(",\n"), "  ".repeat(depth)))
    }
}

pub fn kind(j: &Json) -> &'static str {
    match j {
        Json::Null => "null",
        Json::Bool(_) => "bool",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}
