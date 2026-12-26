//! `monty guide`

use crate::out::{complain, say};

/// Each card and what it is called, in the order to read them.
pub const CARDS: &[(&str, &str)] = &[
    ("types", include_str!("guide/types.md")),
    ("tables", include_str!("guide/tables.md")),
    ("units", include_str!("guide/units.md")),
    ("uncertainty", include_str!("guide/uncertainty.md")),
    ("services", include_str!("guide/services.md")),
    ("derives", include_str!("guide/derives.md")),
    ("testing", include_str!("guide/testing.md")),
    ("stats", include_str!("guide/stats.md")),
    ("solve", include_str!("guide/solve.md")),
    ("fit", include_str!("guide/fit.md")),
    ("infer", include_str!("guide/infer.md")),
    ("cause", include_str!("guide/cause.md")),
    ("bio", include_str!("guide/bio.md")),
    ("imaging", include_str!("guide/imaging.md")),
    ("http", include_str!("guide/http.md")),
    ("sqlite", include_str!("guide/sqlite.md")),
];

pub fn run(topic: Option<&str>) -> i32 {
    let Some(topic) = topic else {
        CARDS.iter().for_each(|(name, _)| say!("{name}"));
        return 0;
    };
    if let Some((_, card)) = CARDS.iter().find(|(name, _)| *name == topic) {
        say!("{}", card.trim_end());
        return 0;
    }
    let names: Vec<&str> = CARDS.iter().map(|(name, _)| *name).collect();
    complain!("error: there is no card about '{topic}'");
    complain!("  try: {}", names.join(", "));
    2
}
