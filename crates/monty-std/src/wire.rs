//! Values on their way out of a program and text on its way in, shared by the
//! packages that talk to files, databases and sockets.

use monty_vm::value::{Json, Key, List, Shape};
use monty_vm::{Error, Result, Value};
use serde_json::Number;

/// Past this a float stops holding every whole number.
pub const SAFE_INTEGER: f64 = 9_007_199_254_740_992.0;

pub fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

/// Text folded to a single line and a bounded length, for quoting in a message.
pub fn brief(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(80) {
        Some((cut, _)) => format!("{}...", &line[..cut]),
        None => line,
    }
}

pub fn json_num(n: f64) -> Result<Json> {
    if n.fract() == 0.0 && n.abs() <= SAFE_INTEGER {
        return Ok(Json::from(n as i64));
    }
    match Number::from_f64(n) {
        Some(n) => Ok(Json::Number(n)),
        None => fail(format!("{n} has no JSON spelling")),
    }
}

/// A value as JSON. A closure, a handle or a distribution has none.
pub fn to_json(value: &Value) -> Result<Json> {
    Ok(match value {
        Value::Nil | Value::Missing => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Num(n) | Value::Dur(n) => json_num(*n)?,
        Value::Str(s) => Json::String(s.as_str().to_string()),
        Value::Json(j) => (**j).clone(),
        Value::Tuple(parts) => Json::Array(parts.iter().map(to_json).collect::<Result<_>>()?),
        Value::List(items) => match &*items.borrow() {
            List::Nums(v) => Json::Array(v.iter().map(|n| json_num(*n)).collect::<Result<_>>()?),
            List::Any(v) => Json::Array(v.iter().map(to_json).collect::<Result<_>>()?),
        },
        Value::Set(items) => Json::Array(items.borrow().iter().map(|k| to_json(&k.0)).collect::<Result<_>>()?),
        Value::Record(_) | Value::Map(_) => Json::Object(
            entries(value)?.into_iter().map(|(name, v)| Ok((name, to_json(&v)?))).collect::<Result<_>>()?,
        ),
        _ => return fail("this value cannot be written as JSON"),
    })
}

/// The named parts of a record, a map with text keys, or a JSON object.
pub fn entries(value: &Value) -> Result<Vec<(String, Value)>> {
    match value {
        Value::Record(r) => {
            let values = r.values.borrow();
            Ok(r.shape.names.iter().map(|n| n.to_string()).zip(values.iter().cloned()).collect())
        }
        Value::Map(m) => m
            .borrow()
            .iter()
            .map(|(Key(k), v)| match k {
                Value::Str(s) => Ok((s.as_str().to_string(), v.clone())),
                _ => fail("a map needs text keys here"),
            })
            .collect(),
        Value::Json(j) => match &**j {
            Json::Object(o) => Ok(o.iter().map(|(k, v)| (k.clone(), Value::Json(v.clone().into()))).collect()),
            Json::Null => Ok(vec![]),
            _ => fail("expected named values"),
        },
        Value::Missing | Value::Nil => Ok(vec![]),
        _ => fail("expected a record"),
    }
}

/// One field of a record, by name.
pub fn field(record: &Value, name: &str) -> Result<Value> {
    match record {
        Value::Record(r) => r.get(name).ok_or_else(|| Error::new(format!("this record has no {name}"), 0)),
        _ => fail("expected a record"),
    }
}

pub fn text_field(record: &Value, name: &str) -> Result<String> {
    Ok(field(record, name)?.as_str()?.to_string())
}

pub fn json(value: Json) -> Value {
    Value::Json(value.into())
}

pub fn record<const N: usize>(parts: [(&str, Value); N]) -> Value {
    let names: Vec<&str> = parts.iter().map(|(n, _)| *n).collect();
    Value::record(&Shape::new(&names), parts.into_iter().map(|(_, v)| v).collect())
}

/// How text turns into JSON: a base kind, `?` when absence is fine and `[]`
/// when it repeats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Base {
    Str,
    Num,
    Bool,
    Dur,
    Json,
    /// The JSON body of a request.
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kind {
    pub base: Base,
    pub optional: bool,
    pub many: bool,
}

impl Kind {
    pub const TEXT: Kind = Kind { base: Base::Str, optional: false, many: false };

    pub fn parse(source: &str) -> Result<Kind> {
        let rest = source.trim_end_matches('?');
        let optional = rest.len() < source.len();
        let name = rest.trim_end_matches("[]");
        let base = match name {
            "str" => Base::Str,
            "num" => Base::Num,
            "bool" => Base::Bool,
            "dur" => Base::Dur,
            "json" => Base::Json,
            "body" => Base::Body,
            _ => {
                return Err(Error::new(format!("'{source}' is not a kind of text"), 0)
                    .hint("str, num, bool, dur or json, with [] for many and ? for optional"))
            }
        };
        Ok(Kind { base, optional, many: name.len() < rest.len() })
    }

    /// The kinds a record such as `{total: "num"}` names.
    pub fn table(kinds: &Value) -> Result<Vec<(String, Kind)>> {
        entries(kinds)?.into_iter().map(|(name, kind)| Ok((name, Kind::parse(kind_name(&kind)?.as_str())?))).collect()
    }

    /// Text that does not read as its kind stays text, so the `as` that
    /// follows reports it beside every other issue.
    pub fn read(self, text: &str) -> Json {
        if text.is_empty() && (self.optional || self.base != Base::Str) {
            return Json::Null;
        }
        let kept = || Json::String(text.to_string());
        let trimmed = text.trim();
        match self.base {
            Base::Str => kept(),
            Base::Num => read_num(trimmed).unwrap_or_else(kept),
            Base::Dur => read_num(trimmed.strip_suffix('s').unwrap_or(trimmed)).unwrap_or_else(kept),
            Base::Bool if trimmed.eq_ignore_ascii_case("true") => Json::Bool(true),
            Base::Bool if trimmed.eq_ignore_ascii_case("false") => Json::Bool(false),
            Base::Bool => kept(),
            Base::Json | Base::Body => serde_json::from_str(text).unwrap_or_else(|_| kept()),
        }
    }
}

fn kind_name(value: &Value) -> Result<String> {
    match value {
        Value::Str(s) => Ok(s.as_str().to_string()),
        Value::Json(j) => match &**j {
            Json::String(s) => Ok(s.clone()),
            _ => fail("a kind is text, as in \"num\""),
        },
        _ => fail("a kind is text, as in \"num\""),
    }
}

/// A plain decimal. A whole number a float cannot hold exactly is refused, so
/// a long account number never arrives rounded.
fn read_num(text: &str) -> Option<Json> {
    let plain = text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'));
    let n: f64 = plain.then(|| text.parse().ok()).flatten()?;
    let whole = !text.contains(['.', 'e', 'E']);
    let exact = |i: i128| i.unsigned_abs() <= SAFE_INTEGER as u128;
    if !n.is_finite() || (whole && !text.parse().is_ok_and(exact)) {
        return None;
    }
    json_num(n).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use monty_vm::native::Host;

    type Fake = Box<dyn FnMut(&Value, &[Value]) -> Result<Value>>;

    /// Stands in for the machine where a native calls back into a program.
    pub struct TestHost {
        pub printed: String,
        pub on_call: Fake,
    }

    impl TestHost {
        pub fn new() -> Self {
            Self::calling(|_, _| fail("nothing to call"))
        }

        pub fn calling(f: impl FnMut(&Value, &[Value]) -> Result<Value> + 'static) -> Self {
            TestHost { printed: String::new(), on_call: Box::new(f) }
        }
    }

    impl Host for TestHost {
        fn call(&mut self, f: &Value, args: &[Value]) -> Result<Value> {
            (self.on_call)(f, args)
        }
        fn random(&mut self) -> f64 {
            0.5
        }
        fn samples(&self) -> usize {
            10
        }
        fn print(&mut self, text: &str) {
            self.printed.push_str(text);
        }
    }

    pub fn as_json(value: &Value) -> Json {
        to_json(value).unwrap()
    }

    #[test]
    fn text_reads_by_kind_and_stays_text_when_it_does_not_fit() {
        let read = |kind: &str, text: &str| Kind::parse(kind).unwrap().read(text).to_string();
        assert_eq!(read("num", " 12 "), "12");
        assert_eq!(read("num", "1.5e3"), "1500");
        assert_eq!(read("num", "twelve"), "\"twelve\"");
        assert_eq!(read("num", "inf"), "\"inf\"");
        assert_eq!(read("num", "9007199254740993"), "\"9007199254740993\"");
        assert_eq!(read("num", ""), "null");
        assert_eq!(read("str", ""), "\"\"");
        assert_eq!(read("str?", ""), "null");
        assert_eq!(read("bool", "TRUE"), "true");
        assert_eq!(read("bool", "1"), "\"1\"");
        assert_eq!(read("dur", "2.5s"), "2.5");
        assert_eq!(read("json", "[1,2]"), "[1,2]");
        assert!(Kind::parse("int").is_err());
        assert!(Kind::parse("str[]?").unwrap().many);
    }

    #[test]
    fn whole_numbers_print_without_a_point() {
        assert_eq!(json_num(3.0).unwrap().to_string(), "3");
        assert_eq!(json_num(0.5).unwrap().to_string(), "0.5");
        assert!(json_num(f64::NAN).is_err());
    }
}
