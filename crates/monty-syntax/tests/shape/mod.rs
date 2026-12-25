//! A tree as text without ids and positions, since formatting moves both.

use monty_syntax::parse;

pub fn shape(src: &str) -> Result<String, String> {
    let tree = format!("{:?}", parse(src).map_err(|e| e.to_string())?);
    let mut out = String::with_capacity(tree.len());
    let mut rest = tree.as_str();
    while let Some(at) = rest.find("Pos { line: ") {
        out += &rest[..at];
        rest = &rest[at..];
        rest = &rest[rest.find('}').map_or(rest.len(), |i| i + 1)..];
    }
    out += rest;
    for field in ["id: ", "second_col: ", ", line: "] {
        let mut kept = String::new();
        let mut rest = out.as_str();
        while let Some(at) = rest.find(field) {
            kept += &rest[..at];
            rest = rest[at + field.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
        }
        out = kept + rest;
    }
    Ok(out)
}
