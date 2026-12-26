//! Directed graphs and what follows from their shape. A set of nodes is the
//! bits of a `u128`.

pub type Set = u128;

pub const MOST: usize = 128;
/// Beyond this many candidates one smallest set is looked for, not all.
const ALL_OF: usize = 16;

#[derive(Clone)]
pub struct Graph {
    pub names: Vec<String>,
    parents: Vec<Set>,
    children: Vec<Set>,
    pub hidden: Set,
}

pub fn bit(i: usize) -> Set {
    1 << i
}

pub fn members(s: Set) -> impl Iterator<Item = usize> {
    (0..MOST).filter(move |i| s & bit(*i) != 0)
}

impl Graph {
    pub fn new(names: Vec<String>, arrows: &[(usize, usize)], hidden: Set) -> Graph {
        let n = names.len();
        let (mut parents, mut children) = (vec![0; n], vec![0; n]);
        for &(a, b) in arrows {
            children[a] |= bit(b);
            parents[b] |= bit(a);
        }
        Graph { names, parents, children, hidden }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// Some node that is its own cause.
    pub fn cycle(&self) -> Option<usize> {
        (0..self.names.len()).find(|i| self.reach(self.children[*i], &self.children) & bit(*i) != 0)
    }

    fn reach(&self, from: Set, along: &[Set]) -> Set {
        let (mut seen, mut next) = (from, from);
        while next != 0 {
            let more = members(next).fold(0, |s, i| s | along[i]);
            next = more & !seen;
            seen |= more;
        }
        seen
    }

    /// The set with everything it leads to.
    fn descendants(&self, s: Set) -> Set {
        self.reach(s, &self.children)
    }

    fn ancestors(&self, s: Set) -> Set {
        self.reach(s, &self.parents)
    }

    /// What lies on a causal path from a to b, with b and without a.
    pub fn carriers(&self, a: usize, b: usize) -> Set {
        self.reach(self.children[a], &self.children) & self.ancestors(bit(b))
    }

    fn without(&self, cut: impl Fn(usize, usize) -> bool) -> Graph {
        let arrows: Vec<(usize, usize)> = (0..self.names.len())
            .flat_map(|a| members(self.children[a]).map(move |b| (a, b)))
            .filter(|(a, b)| !cut(*a, *b))
            .collect();
        Graph::new(self.names.clone(), &arrows, self.hidden)
    }

    /// Whether every path from a to b is blocked by `given`, by following the
    /// ways that information can take through the graph.
    pub fn separated(&self, a: Set, b: Set, given: Set) -> bool {
        let opens = self.ancestors(given);
        // Nodes reached against an arrow, and nodes reached along one.
        let (mut up, mut down) = (0, 0);
        let mut next: Vec<(usize, bool)> = members(a & !given).map(|i| (i, true)).collect();
        while let Some((i, upwards)) = next.pop() {
            let seen = if upwards { &mut up } else { &mut down };
            if *seen & bit(i) != 0 {
                continue;
            }
            *seen |= bit(i);
            let known = given & bit(i) != 0;
            if !known {
                if b & bit(i) != 0 {
                    return false;
                }
                next.extend(members(self.children[i]).map(|c| (c, false)));
            }
            if if upwards { !known } else { opens & bit(i) != 0 } {
                next.extend(members(self.parents[i]).map(|p| (p, true)));
            }
        }
        true
    }

    /// The graph without the first step of each causal path, whose open paths
    /// are the ones that mislead.
    fn back_doors(&self, a: usize, b: usize) -> Graph {
        let on = self.carriers(a, b);
        self.without(|from, to| from == a && on & bit(to) != 0)
    }

    /// The adjustment criterion of Shpitser, VanderWeele and Robins, which is
    /// complete where the back-door criterion is only sufficient.
    pub fn enough(&self, a: usize, b: usize, given: Set) -> bool {
        given & (self.descendants(self.carriers(a, b)) | bit(a) | bit(b)) == 0
            && self.back_doors(a, b).separated(bit(a), bit(b), given)
    }

    pub fn adjustments(&self, a: usize, b: usize) -> Vec<Set> {
        let doors = self.back_doors(a, b);
        let barred = self.descendants(self.carriers(a, b)) | self.hidden | bit(a) | bit(b);
        let from = self.ancestors(bit(a) | bit(b)) & !barred;
        smallest(from, |s| doors.separated(bit(a), bit(b), s))
    }

    pub fn separators(&self, a: usize, b: usize) -> Vec<Set> {
        if (self.children[a] | self.parents[a]) & bit(b) != 0 {
            return vec![];
        }
        let from = self.ancestors(bit(a) | bit(b)) & !(self.hidden | bit(a) | bit(b));
        smallest(from, |s| self.separated(bit(a), bit(b), s))
    }

    /// Pearl's front-door criterion.
    pub fn front_door(&self, a: usize, b: usize) -> Option<Set> {
        let from = self.carriers(a, b) & !(bit(b) | self.hidden);
        let no_way_out = self.without(|x, _| x == a);
        let works = |s: Set| {
            let past = self.without(|x, y| s & (bit(x) | bit(y)) != 0);
            s != 0
                && past.carriers(a, b) == 0
                && no_way_out.separated(bit(a), s, 0)
                && self.without(|x, _| s & bit(x) != 0).separated(s, bit(b), bit(a))
        };
        smallest(from, works).into_iter().next()
    }
}

/// The sets from `from` that work and hold no smaller set that does, smallest
/// first.
fn smallest(from: Set, works: impl Fn(Set) -> bool) -> Vec<Set> {
    let items: Vec<usize> = members(from).collect();
    let n = items.len();
    if n > ALL_OF {
        // Some set works only if all of the candidates together do, and then
        // leaving them out one by one ends at a set with nothing to spare.
        if !works(from) {
            return vec![];
        }
        let mut s = from;
        for i in items {
            if works(s & !bit(i)) {
                s &= !bit(i);
            }
        }
        return vec![s];
    }
    let mut masks: Vec<u32> = (0..1_u32 << n).collect();
    masks.sort_by(|a, b| {
        let names = |m: u32| (0..n).filter(move |i| m & (1 << i) != 0);
        a.count_ones().cmp(&b.count_ones()).then_with(|| names(*a).cmp(names(*b)))
    });
    let mut found: Vec<Set> = Vec::new();
    for m in masks {
        let s = (0..n).filter(|i| m & (1 << i) != 0).fold(0, |s, i| s | bit(items[i]));
        if !found.iter().any(|f| f & s == *f) && works(s) {
            found.push(s);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lauritzen's way to the same answer. Two sets are separated when they
    /// fall apart in the graph of their ancestors, with every pair of parents
    /// joined and the known nodes taken out.
    fn moral(g: &Graph, a: Set, b: Set, given: Set) -> bool {
        let keep = g.ancestors(a | b | given);
        let mut near = vec![0; g.names.len()];
        for i in members(keep) {
            let family = g.parents[i] | bit(i);
            for j in members(family) {
                near[j] |= family;
            }
        }
        near.iter_mut().for_each(|n| *n &= !given);
        g.reach(a, &near) & b == 0
    }

    #[test]
    fn two_ways_to_separation_agree() {
        let mut state = 7_u64;
        let mut random = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / (1_u64 << 31) as f64
        };
        for _ in 0..200 {
            let n = 6;
            let arrows: Vec<(usize, usize)> =
                (0..n).flat_map(|a| (a + 1..n).map(move |b| (a, b))).filter(|_| random() < 0.35).collect();
            let g = Graph::new((0..n).map(|i| i.to_string()).collect(), &arrows, 0);
            for given in 0..1_u128 << n {
                for a in 0..n {
                    for b in a + 1..n {
                        if given & (bit(a) | bit(b)) == 0 {
                            assert_eq!(
                                g.separated(bit(a), bit(b), given),
                                moral(&g, bit(a), bit(b), given),
                                "{arrows:?} {a} {b} {given:b}"
                            );
                        }
                    }
                }
            }
        }
    }
}
