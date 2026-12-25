//! Matching a request to the pattern that answers it.

use super::message::{decode, Pairs};

#[derive(Debug, PartialEq)]
pub enum Found {
    At(usize, Pairs),
    /// The path is known under these other methods.
    WrongMethod(Vec<String>),
    Nothing,
}

enum Part<'a> {
    Word(&'a str),
    One(&'a str),
    Rest(&'a str),
}

fn part(segment: &str) -> Part<'_> {
    match segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        Some(name) => name.strip_suffix("...").map_or(Part::One(name), Part::Rest),
        None => Part::Word(segment),
    }
}

/// Splits `GET /users/{id}`, and says what is wrong with one that is not.
pub fn split(pattern: &str) -> Result<(&str, &str), String> {
    let (method, path) = pattern.split_once(' ').ok_or(format!("'{pattern}' needs a method and a path"))?;
    if !path.starts_with('/') {
        return Err(format!("the path in '{pattern}' does not start with /"));
    }
    let segments: Vec<&str> = path[1..].split('/').collect();
    for (i, segment) in segments.iter().enumerate() {
        match part(segment) {
            Part::Rest(_) if i + 1 < segments.len() => return Err(format!("{segment} takes the rest of '{pattern}', so it comes last")),
            Part::One("") | Part::Rest("") => return Err(format!("a parameter in '{pattern}' has no name")),
            Part::Word(w) if w.contains(['{', '}']) => return Err(format!("a parameter fills a whole segment in '{pattern}'")),
            _ => {}
        }
    }
    Ok((method, path))
}

/// The parameters a path fills in, and how exact the fit is. A written
/// segment beats a parameter, and a parameter beats the rest of the path.
fn fit(pattern: &str, path: &str) -> Option<(Vec<u8>, Pairs)> {
    let mut score = Vec::new();
    let mut params = Pairs::new();
    let mut given = path[1..].split('/');
    for segment in pattern[1..].split('/') {
        match part(segment) {
            Part::Word(word) => {
                given.next().filter(|g| decode(g) == word)?;
                score.push(2);
            }
            Part::One(name) => {
                let value = given.next().filter(|g| !g.is_empty())?;
                params.push((name.to_string(), decode(value)));
                score.push(1);
            }
            Part::Rest(name) => {
                let rest: Vec<String> = given.by_ref().map(decode).collect();
                params.push((name.to_string(), rest.join("/")));
                score.push(0);
            }
        }
    }
    given.next().is_none().then_some((score, params))
}

pub fn find(method: &str, path: &str, patterns: &[&str]) -> Result<Found, String> {
    let mut best: Option<(Vec<u8>, usize, Pairs)> = None;
    let mut allowed = Vec::new();
    for (i, pattern) in patterns.iter().enumerate() {
        let (wants, shape) = split(pattern)?;
        let Some((score, params)) = fit(shape, path) else { continue };
        if wants != "*" && wants != method && !(wants == "GET" && method == "HEAD") {
            allowed.push(wants.to_string());
        } else if best.as_ref().is_none_or(|(s, ..)| score > *s) {
            best = Some((score, i, params));
        }
    }
    Ok(match best {
        Some((_, i, params)) => Found::At(i, params),
        None if !allowed.is_empty() => Found::WrongMethod(allowed),
        None => Found::Nothing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &[&str] = &["GET /users/{id}", "GET /users/me", "POST /users", "GET /files/{path...}", "* /api/{rest...}", "GET /"];

    fn at(method: &str, path: &str) -> Found {
        find(method, path, TABLE).unwrap()
    }

    fn hit(i: usize, params: &[(&str, &str)]) -> Found {
        Found::At(i, params.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
    }

    #[test]
    fn the_most_exact_route_wins() {
        assert_eq!(at("GET", "/users/7"), hit(0, &[("id", "7")]));
        assert_eq!(at("GET", "/users/me"), hit(1, &[]));
        assert_eq!(at("HEAD", "/users/me"), hit(1, &[]));
        assert_eq!(at("GET", "/users/a%2Fb"), hit(0, &[("id", "a/b")]));
        assert_eq!(at("GET", "/files/a/b.css"), hit(3, &[("path", "a/b.css")]));
        assert_eq!(at("PUT", "/api/x"), hit(4, &[("rest", "x")]));
        assert_eq!(at("GET", "/"), hit(5, &[]));
    }

    #[test]
    fn a_known_path_and_an_unknown_one_differ() {
        assert_eq!(at("DELETE", "/users"), Found::WrongMethod(vec!["POST".into()]));
        assert_eq!(at("GET", "/users/"), Found::Nothing);
        assert_eq!(at("GET", "/nope"), Found::Nothing);
    }

    #[test]
    fn a_pattern_that_cannot_match_is_an_error() {
        for bad in ["/users", "GET users", "GET /{a...}/b", "GET /{}", "GET /x{id}"] {
            assert!(find("GET", "/", &[bad]).is_err(), "{bad}");
        }
    }
}
