//! Markup built out of values. Text is escaped on its way in, so the only
//! markup in a page is the markup a program wrote.

use crate::wire::{entries, fail};
use monty_vm::native::Host;
use monty_vm::value::{Json, Object};
use monty_vm::{Error, Result, Value};
use std::any::Any;

const VOID: &[&str] =
    &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];

/// Attributes a browser follows or loads.
const LINKS: &[&str] = &["href", "src", "action", "formaction", "poster", "data", "xlink:href"];

pub struct Html(String);

impl Object for Html {
    fn type_name(&self) -> &str {
        "Html"
    }
    fn present(&self) -> String {
        self.0.clone()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c => out.push(c),
        }
    }
    out
}

fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

fn attribute(name: &str, value: &Value) -> Result<String> {
    // `data_id` is how a record spells data-id.
    let name = name.replace('_', "-").to_ascii_lowercase();
    if !is_name(&name) {
        return fail(format!("'{name}' is not an attribute name"));
    }
    if name.starts_with("on") {
        return Err(Error::new(format!("{name} would run its value as a script"), 0)
            .hint("listen for the event in a script of your own"));
    }
    if name == "srcdoc" {
        return Err(Error::new("srcdoc is a page of its own, so escaping does not work inside it", 0)
            .hint("src, with a route that answers with that page"));
    }
    let text = match value {
        Value::Missing | Value::Bool(false) => return Ok(String::new()),
        Value::Bool(true) => return Ok(format!(" {name}")),
        Value::Str(s) => s.as_str().to_string(),
        Value::Num(_) => crate::wire::to_json(value)?.to_string(),
        Value::Json(j) => match &**j {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        },
        _ => return fail(format!("{name} wants text, a number or a bool")),
    };
    if LINKS.contains(&name.as_str()) && !is_safe_link(&text) {
        return Err(Error::new(format!("{name} would run a script"), 0).hint("a link is relative, or http, https, mailto or tel"));
    }
    Ok(format!(" {name}=\"{}\"", escaped(&text)))
}

/// Browsers drop whitespace and control characters before they read a scheme,
/// so this does too.
fn is_safe_link(link: &str) -> bool {
    let bare: String = link.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect::<String>().to_ascii_lowercase();
    let Some((scheme, _)) = bare.split_once(':') else { return true };
    scheme.contains(['/', '?', '#']) || matches!(scheme, "http" | "https" | "mailto" | "tel") || bare.starts_with("data:image/") && !bare.starts_with("data:image/svg")
}

fn children(value: &Value, out: &mut String) -> Result<()> {
    match value {
        Value::Missing | Value::Nil => Ok(()),
        Value::Str(s) => {
            *out += &escaped(s.as_str());
            Ok(())
        }
        Value::Num(_) => {
            *out += &crate::wire::to_json(value)?.to_string();
            Ok(())
        }
        Value::List(_) => value.to_values()?.iter().try_for_each(|v| children(v, out)),
        Value::Object(_) => {
            *out += &value.downcast::<Html>()?.0;
            Ok(())
        }
        _ => fail("an element holds text, numbers, elements or a list of them"),
    }
}

pub fn el(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let tag = args[0].as_str()?.to_ascii_lowercase();
    if !is_name(&tag) {
        return fail(format!("'{tag}' is not a tag name"));
    }
    let mut out = format!("<{tag}");
    for (name, value) in entries(&args[1])? {
        out += &attribute(&name, &value)?;
    }
    out.push('>');
    let mut inner = String::new();
    children(&args[2], &mut inner)?;
    if VOID.contains(&tag.as_str()) {
        if !inner.is_empty() {
            return fail(format!("<{tag}> holds nothing"));
        }
        return Ok(Value::object(Html(out)));
    }
    if matches!(tag.as_str(), "script" | "style") && !inner.is_empty() {
        return Err(Error::new(format!("escaping does not work inside <{tag}>"), 0)
            .hint(format!("http.raw(\"<{tag}>...</{tag}>\") with text you wrote yourself")));
    }
    Ok(Value::object(Html(format!("{out}{inner}</{tag}>"))))
}

pub fn escape(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::object(Html(escaped(args[0].as_str()?))))
}

pub fn raw(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::object(Html(args[0].as_str()?.to_string())))
}

pub fn markup(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::str(args[0].downcast::<Html>()?.0.as_str()))
}

pub fn document(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let title = escaped(args[0].as_str()?);
    let (mut body, mut head) = (String::new(), String::new());
    children(&args[1], &mut body)?;
    children(&args[2], &mut head)?;
    Ok(Value::object(Html(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n{head}</head>\n<body>\n{body}\n</body>\n</html>\n"
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::record;
    use crate::wire::tests::TestHost;

    fn make(tag: &str, attrs: Value, inner: Value) -> Result<String> {
        let node = el(&mut TestHost::new(), &[Value::str(tag), attrs, inner])?;
        Ok(node.downcast::<Html>()?.0.clone())
    }

    #[test]
    fn text_and_attributes_are_escaped() {
        let attrs = record([("class", Value::str("a\"b")), ("data_id", Value::Num(7.0)), ("hidden", Value::Bool(true)), ("title", Value::Missing)]);
        let inner = Value::list(vec![Value::str("<script>&'"), Value::Num(2.0), Value::object(Html("<b>x</b>".into()))]);
        assert_eq!(
            make("P", attrs, inner).unwrap(),
            "<p class=\"a&quot;b\" data-id=\"7\" hidden>&lt;script&gt;&amp;&#39;2<b>x</b></p>"
        );
        assert_eq!(make("br", Value::Missing, Value::Missing).unwrap(), "<br>");
    }

    #[test]
    fn a_value_cannot_become_a_script() {
        let link = |to: &str| make("a", record([("href", Value::str(to))]), Value::str("x"));
        for bad in ["javascript:alert(1)", " java\nscript:alert(1)", "JAVASCRIPT:x", "vbscript:x", "data:text/html,x"] {
            assert!(link(bad).is_err(), "{bad}");
        }
        for good in ["/a:b", "https://x.example/?q=a:b", "#a:b", "page", "mailto:a@b.example", "?at=1:2"] {
            assert!(link(good).is_ok(), "{good}");
        }
        assert!(make("p", record([("onclick", Value::str("x"))]), Value::Missing).is_err());
        assert!(make("iframe", record([("srcdoc", Value::str("<b>x</b>"))]), Value::Missing).is_err());
        assert!(make("script", Value::Missing, Value::str("x")).is_err());
        assert!(make("p onclick=x", Value::Missing, Value::Missing).is_err());
        assert!(make("img", Value::Missing, Value::str("x")).is_err());
    }
}
