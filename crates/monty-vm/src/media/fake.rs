//! Models that give the same answer every time, for a test or a demo on a
//! machine with none. `MONTY_FAKE=1` asks for them.

use super::cache::hash;
use crate::value::Json;
use serde_json::json;

pub const ID: &str = "fake-1";

pub fn asked() -> bool {
    std::env::var_os("MONTY_FAKE").is_some_and(|v| !v.is_empty())
}

pub fn read(stem: &str) -> Json {
    json!({"text": format!("text of {stem}")})
}

pub fn detect(query: &str) -> Json {
    if query == "nothing" {
        return json!([]);
    }
    json!([{"box": [10, 20, 110, 220], "conf": 0.9}, {"box": [200, 40, 320, 260], "conf": 0.6}])
}

pub fn embed(text: &str) -> Json {
    let digest = hash(text.as_bytes());
    let byte = |i: usize| f64::from(u8::from_str_radix(&digest[i..i + 2], 16).unwrap_or(0));
    (0..32).step_by(2).map(|i| byte(i) / 255.0 - 0.5).collect()
}

pub fn transcribe() -> Json {
    let words = ["hello", "world", "the", "budget", "is", "fine"];
    let timed = |(i, w): (usize, &&str)| json!({"word": w, "start": i as f64, "end": i as f64 + 0.8});
    json!({"text": words.join(" "), "words": words.iter().enumerate().map(timed).collect::<Json>()})
}

pub fn describe(count: usize) -> Json {
    format!("a fake description of {count} image(s)").into()
}

pub fn answer(question: &str) -> Json {
    format!("fake answer to: {question}").into()
}

/// The least that fits a schema.
pub fn fill(schema: &Json, field: &str) -> Json {
    if let Some(first) = schema["enum"].get(0) {
        return first.clone();
    }
    if let Some(only) = schema.get("const") {
        return only.clone();
    }
    match schema["type"].as_str() {
        Some("number") => match schema["exclusiveMinimum"].as_f64() {
            Some(low) => json!(low + 1.0),
            None => json!(schema["minimum"].as_f64().unwrap_or(42.0).max(42.0)),
        },
        Some("boolean") => json!(true),
        Some("object") => {
            let fields = schema["properties"].as_object().into_iter().flatten();
            Json::Object(fields.map(|(name, s)| (name.clone(), fill(s, name))).collect())
        }
        Some("array") => schema.get("items").map(|one| fill(one, field)).into_iter().collect(),
        _ => format!("fake {field}").into(),
    }
}
