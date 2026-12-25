//! Untyped data, for a program that learns its shape as it runs.

use crate::machine::Machine;
use crate::value::{Json, Shape};
use crate::{sym, text, Error, Result, Value};
use std::rc::Rc;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::new(message, 0))
}

fn number(n: f64) -> Json {
    // Whole numbers keep an integer's spelling. JSON has none for infinity.
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        return Json::from(n as i64);
    }
    serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
}

/// The data as plain monty values, which is how a message shows it.
pub fn plain(j: &Json) -> Value {
    match j {
        Json::Null => Value::Nil,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => Value::Num(n.as_f64().unwrap_or(f64::NAN)),
        Json::String(s) => Value::str(s.as_str()),
        Json::Array(a) => Value::list(a.iter().map(plain).collect()),
        Json::Object(o) => {
            let names: Vec<&String> = o.keys().collect();
            Value::record(&Shape::new(&names), o.values().map(plain).collect())
        }
    }
}

pub fn parse(source: &str, path: Option<&str>) -> Result<Value> {
    match serde_json::from_str::<Json>(source) {
        Ok(j) => Ok(Value::Json(Rc::new(j))),
        Err(e) => {
            let start = path.map(|p| format!("{p} ")).unwrap_or_default();
            err(format!("{start}is not valid JSON: {e}"))
        }
    }
}

impl Machine {
    fn json_list(&mut self, items: impl IntoIterator<Item = Value>) -> Result<Json> {
        items.into_iter().map(|v| self.json_of(&v)).collect::<Result<_>>().map(Json::Array)
    }

    /// The inverse of `as`: monty data as Json.
    pub(crate) fn json_of(&mut self, v: &Value) -> Result<Json> {
        let made = self.within(v, |m| m.json_inside(v));
        made.unwrap_or_else(|| err("a value that holds itself has no end as Json"))
    }

    fn json_inside(&mut self, v: &Value) -> Result<Json> {
        match v {
            Value::Nil | Value::Missing => Ok(Json::Null),
            Value::Bool(b) => Ok(Json::Bool(*b)),
            Value::Num(n) | Value::Dur(n) => Ok(number(*n)),
            Value::Str(s) => Ok(Json::String(s.as_str().into())),
            Value::Json(j) => Ok((**j).clone()),
            Value::List(l) => {
                let items = l.borrow().to_values();
                self.json_list(items)
            }
            Value::Tuple(t) => self.json_list(t.iter().cloned()),
            Value::Set(s) => {
                let items: Vec<Value> = s.borrow().iter().map(|k| k.0.clone()).collect();
                self.json_list(items)
            }
            Value::Col(c) => self.json_list(c.iter()),
            Value::Table(t) => {
                let t = t.borrow();
                self.json_list((0..t.len()).map(|i| t.row(i)))
            }
            Value::Record(r) => {
                let values = r.values.borrow().clone();
                let fields = r.shape.names.iter().zip(&values);
                fields.map(|(n, v)| Ok((n.to_string(), self.json_of(v)?))).collect::<Result<_>>().map(Json::Object)
            }
            Value::Map(m) => {
                let items: Vec<_> = m.borrow().iter().map(|(k, v)| (k.0.clone(), v.clone())).collect();
                let mut out = serde_json::Map::new();
                for (k, item) in items {
                    let Value::Str(k) = k else {
                        let shown = self.pretty(v);
                        return Err(Error::new(format!("cannot turn {shown} into Json"), 0)
                            .hint("a JSON object's names are strings"));
                    };
                    out.insert(k.as_str().into(), self.json_of(&item)?);
                }
                Ok(Json::Object(out))
            }
            v => {
                let shown = self.pretty(v);
                err(format!("cannot turn {shown} into Json"))
            }
        }
    }

    /// A method of a Json value, or None when it has no such method.
    pub(crate) fn json_method(&mut self, target: &Value, name: u16, args: &[Value]) -> Result<Option<Value>> {
        let Value::Json(j) = target else { return Ok(None) };
        let wrap = |v: &Json| Value::Json(Rc::new(v.clone()));
        Ok(Some(match (name, args) {
            (sym::KIND, []) => Value::str(crate::present::kind(j)),
            (sym::NAMES_, []) => match &**j {
                Json::Object(o) => Value::list(o.keys().map(|k| Value::str(k.as_str())).collect()),
                _ => return err(format!("names wants a JSON object, got {}", self.pretty(target))),
            },
            (sym::AT, [key]) => match &**j {
                Json::Object(o) => Value::opt(o.get(key.as_str()?).map(wrap)),
                _ => return err(format!("at wants a JSON object, got {}", self.pretty(target))),
            },
            (sym::ITEMS, []) => match &**j {
                Json::Array(a) => Value::list(a.iter().map(wrap).collect()),
                _ => return err(format!("items wants a JSON array, got {}", self.pretty(target))),
            },
            (sym::TEXT, []) => Value::str(text::json_line(j)),
            _ => return Ok(None),
        }))
    }
}
