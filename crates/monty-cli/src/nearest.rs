//! The closest word to a mistyped one.

/// The best of `candidates`, if any is at least 0.6 alike.
pub fn nearest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    candidates
        .map(|c| (likeness(c, word), c))
        .filter(|(score, _)| *score >= 0.6)
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, c)| c)
}

/// Twice the characters two words share in order, over the characters they
/// have.
fn likeness(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    2.0 * shared(&a, &b) as f64 / (a.len() + b.len()).max(1) as f64
}

/// The longest common run, then the same on each side of it.
fn shared(a: &[char], b: &[char]) -> usize {
    let (mut start_a, mut start_b, mut best) = (0, 0, 0);
    for i in 0..a.len() {
        for j in 0..b.len() {
            let run = a[i..].iter().zip(&b[j..]).take_while(|(x, y)| x == y).count();
            if run > best {
                (start_a, start_b, best) = (i, j, run);
            }
        }
    }
    if best == 0 {
        return 0;
    }
    best + shared(&a[..start_a], &b[..start_b]) + shared(&a[start_a + best..], &b[start_b + best..])
}

#[test]
fn a_slip_finds_its_word_and_noise_does_not() {
    let words = || ["repl", "run", "fmt", "lint", "test", "doc", "session"].into_iter();
    assert_eq!(nearest("tets", words()), Some("test"));
    assert_eq!(nearest("sesion", words()), Some("session"));
    assert_eq!(nearest("zzzz", words()), None);
}
