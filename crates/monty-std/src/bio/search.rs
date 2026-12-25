//! Finding one sequence in another, and measuring how far apart two are.
//! Everything here runs over one symbol a byte.

/// The symbols a pattern symbol accepts, as a test over text symbols.
pub type Accepts = fn(pattern: u8, text: u8) -> bool;

/// A base matches when everything it may be is allowed by the pattern, so an N
/// in a genome does not match a primer but an N in a primer matches any base.
pub fn accepts_base(pattern: u8, text: u8) -> bool {
    text != 0 && text & !pattern == 0
}

pub fn accepts_amino(pattern: u8, text: u8) -> bool {
    match pattern {
        b'X' => text != b'*',
        b'B' => matches!(text, b'B' | b'D' | b'N'),
        b'Z' => matches!(text, b'Z' | b'E' | b'Q'),
        b'J' => matches!(text, b'J' | b'I' | b'L'),
        _ => pattern == text,
    }
}

/// Every place `pattern` sits in `text` with at most `allowed` substitutions,
/// as (start, mismatches).
pub fn find(text: &[u8], pattern: &[u8], allowed: usize, accepts: Accepts) -> Vec<(usize, usize)> {
    let m = pattern.len();
    if m == 0 || m > text.len() {
        return Vec::new();
    }
    if m > 64 {
        return find_long(text, pattern, allowed, accepts);
    }
    // Wu and Manber's shift-and. Row j holds the prefixes that end here with
    // at most j mismatches.
    let mut masks = [0u64; 256];
    for (c, mask) in masks.iter_mut().enumerate() {
        for (i, p) in pattern.iter().enumerate() {
            *mask |= u64::from(accepts(*p, c as u8)) << i;
        }
    }
    let last = 1u64 << (m - 1);
    let mut out = Vec::new();
    if allowed == 0 {
        let mut row = 0u64;
        for (i, c) in text.iter().enumerate() {
            row = (row << 1 | 1) & masks[*c as usize];
            if row & last != 0 {
                out.push((i + 1 - m, 0));
            }
        }
        return out;
    }
    let mut rows = vec![0u64; allowed.min(m) + 1];
    for (i, c) in text.iter().enumerate() {
        let mask = masks[*c as usize];
        let mut below = 0u64;
        for row in &mut rows {
            let shifted = *row << 1 | 1;
            let next = shifted & mask | below;
            below = shifted;
            *row = next;
        }
        if i + 1 >= m {
            if let Some(j) = rows.iter().position(|r| r & last != 0) {
                out.push((i + 1 - m, j));
            }
        }
    }
    out
}

fn find_long(text: &[u8], pattern: &[u8], allowed: usize, accepts: Accepts) -> Vec<(usize, usize)> {
    text.windows(pattern.len())
        .enumerate()
        .filter_map(|(at, window)| {
            let mut wrong = 0;
            for (p, c) in pattern.iter().zip(window) {
                wrong += usize::from(!accepts(*p, *c));
                if wrong > allowed {
                    return None;
                }
            }
            Some((at, wrong))
        })
        .collect()
}

/// Levenshtein distance by Myers' bit vectors, 64 cells of the matrix a step.
pub fn edit_distance(a: &[u8], b: &[u8]) -> usize {
    let (pattern, text) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if pattern.is_empty() {
        return text.len();
    }
    let blocks = pattern.len().div_ceil(64);
    let mut masks = vec![0u64; 256 * blocks];
    for (i, p) in pattern.iter().enumerate() {
        masks[*p as usize * blocks + i / 64] |= 1 << (i % 64);
    }
    let mut state = vec![(u64::MAX, 0u64); blocks];
    let last = 1u64 << ((pattern.len() - 1) % 64);
    let mut distance = pattern.len();
    for c in text {
        let row = &masks[*c as usize * blocks..][..blocks];
        // The matrix grows by one along its top edge, which is what makes the
        // distance global.
        let (mut plus_in, mut minus_in) = (1u64, 0u64);
        for (k, ((plus, minus), eq)) in state.iter_mut().zip(row).enumerate() {
            let vertical = eq | *minus;
            let eq = eq | minus_in;
            let horizontal = ((eq & *plus).wrapping_add(*plus) ^ *plus) | eq;
            let up = *minus | !(horizontal | *plus);
            let down = *plus & horizontal;
            if k == blocks - 1 {
                distance += usize::from(up & last != 0);
                distance -= usize::from(down & last != 0);
            }
            let up_shifted = up << 1 | plus_in;
            let down_shifted = down << 1 | minus_in;
            (plus_in, minus_in) = (up >> 63, down >> 63);
            *plus = down_shifted | !(vertical | up_shifted);
            *minus = up_shifted & vertical;
        }
    }
    distance
}

/// Positions where two sequences of one length differ.
pub fn hamming(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[cfg(test)]
mod tests {
    use super::super::seq::dna;
    use super::*;

    fn codes(s: &str) -> Vec<u8> {
        dna(s).unwrap().codes()
    }

    fn slow_distance(a: &[u8], b: &[u8]) -> usize {
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let best = (diagonal + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
                diagonal = std::mem::replace(&mut row[j + 1], best);
            }
        }
        row[b.len()]
    }

    // The worked pair in Levenshtein's Wikipedia article and in Gusfield 1997.
    #[test]
    fn edit_distance_of_the_textbook_pairs() {
        assert_eq!(edit_distance(b"KITTEN", b"SITTING"), 3);
        assert_eq!(edit_distance(b"VINTNER", b"WRITERS"), 5);
        assert_eq!(edit_distance(b"", b"ACGT"), 4);
    }

    #[test]
    fn edit_distance_agrees_with_the_full_matrix_across_block_edges() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for len in [1usize, 63, 64, 65, 127, 128, 129, 300] {
            for _ in 0..6 {
                let a: Vec<u8> = (0..len).map(|_| next(4) as u8).collect();
                let mut b = a.clone();
                for _ in 0..next(20) {
                    let at = next(b.len() as u64 + 1) as usize;
                    if next(2) == 0 { b.insert(at, next(4) as u8) } else if at < b.len() && b.len() > 1 { b.remove(at); }
                }
                assert_eq!(edit_distance(&a, &b), slow_distance(&a, &b), "length {len}");
            }
        }
    }

    // EcoRI's site, GAATTC, and a degenerate site, HincII's GTYRAC (REBASE).
    #[test]
    fn restriction_sites_are_found() {
        let text = codes("AAGAATTCGGGTCAACTTGTTAACNNNNNN");
        assert_eq!(find(&text, &codes("GAATTC"), 0, accepts_base), [(2, 0)]);
        assert_eq!(find(&text, &codes("GTYRAC"), 0, accepts_base), [(10, 0), (18, 0)]);
    }

    #[test]
    fn mismatches_are_counted_the_same_way_for_short_and_long_patterns() {
        let text = codes(&"ACGTTGCAAC".repeat(20));
        let short = codes("CGTAGCAACA");
        assert_eq!(find(&text, &short, 2, accepts_base), find_long(&text, &short, 2, accepts_base));
        assert_eq!(find(&text, &short, 1, accepts_base)[0], (1, 1));
        let long = codes(&"ACGTTGCAAC".repeat(7));
        assert_eq!(find(&text, &long, 0, accepts_base).len(), 14);
    }
}
