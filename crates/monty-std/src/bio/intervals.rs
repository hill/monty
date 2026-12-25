//! Sets of ranges on named sequences, each from a start up to but not
//! including an end.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub chrom: String,
    pub start: usize,
    pub end: usize,
    pub name: String,
}

#[derive(Clone, Copy)]
struct Item {
    start: usize,
    end: usize,
    /// Where the range was in the list the set was built from.
    index: usize,
}

/// One sequence's ranges in order of start, read as a balanced binary tree
/// whose node for a stretch of the list is its middle. `reach` holds the
/// furthest end under each node.
#[derive(Default)]
struct Chrom {
    items: Vec<Item>,
    reach: Vec<usize>,
}

impl Chrom {
    fn build(mut items: Vec<Item>) -> Chrom {
        items.sort_unstable_by_key(|i| (i.start, i.end, i.index));
        let mut reach = vec![0; items.len()];
        fn fill(items: &[Item], reach: &mut [usize]) -> usize {
            if items.is_empty() {
                return 0;
            }
            let middle = items.len() / 2;
            let (left, right) = reach.split_at_mut(middle);
            let below = fill(&items[..middle], left).max(fill(&items[middle + 1..], &mut right[1..]));
            right[0] = below.max(items[middle].end);
            right[0]
        }
        fill(&items, &mut reach);
        Chrom { items, reach }
    }

    fn each_overlap(&self, start: usize, end: usize, visit: &mut impl FnMut(&Item)) {
        fn walk(items: &[Item], reach: &[usize], start: usize, end: usize, visit: &mut impl FnMut(&Item)) {
            if items.is_empty() {
                return;
            }
            let middle = items.len() / 2;
            if reach[middle] <= start {
                return;
            }
            walk(&items[..middle], &reach[..middle], start, end, visit);
            let item = &items[middle];
            if item.start < end {
                if item.end > start {
                    visit(item);
                }
                walk(&items[middle + 1..], &reach[middle + 1..], start, end, visit);
            }
        }
        walk(&self.items, &self.reach, start, end, visit);
    }

    /// The item that ends last among those ending at or before `start`. A
    /// branch is passed over once nothing in it could end later than the best
    /// so far.
    fn before(&self, start: usize) -> Option<&Item> {
        fn walk<'a>(items: &'a [Item], reach: &[usize], start: usize, best: &mut Option<&'a Item>) {
            let middle = items.len() / 2;
            if items.is_empty() || best.is_some_and(|b| reach[middle] <= b.end) {
                return;
            }
            let item = &items[middle];
            if item.start <= start {
                walk(&items[middle + 1..], &reach[middle + 1..], start, best);
                if item.end <= start && best.is_none_or(|b| item.end > b.end) {
                    *best = Some(item);
                }
            }
            walk(&items[..middle], &reach[..middle], start, best);
        }
        let mut best = None;
        walk(&self.items, &self.reach, start, &mut best);
        best
    }

    fn after(&self, end: usize) -> Option<&Item> {
        self.items.get(self.items.partition_point(|i| i.start < end))
    }
}

pub struct Intervals {
    pub regions: Vec<Region>,
    chroms: HashMap<String, Chrom>,
    /// Sequence names in the order they first came up.
    order: Vec<String>,
}

impl Intervals {
    pub fn new(regions: Vec<Region>) -> Intervals {
        let mut order = Vec::new();
        let mut lists: HashMap<String, Vec<Item>> = HashMap::new();
        for (index, r) in regions.iter().enumerate() {
            if !lists.contains_key(&r.chrom) {
                order.push(r.chrom.clone());
                lists.insert(r.chrom.clone(), Vec::new());
            }
            if let Some(list) = lists.get_mut(&r.chrom) {
                list.push(Item { start: r.start, end: r.end, index });
            }
        }
        let chroms = lists.into_iter().map(|(name, items)| (name, Chrom::build(items))).collect();
        Intervals { regions, chroms, order }
    }

    /// Where in `regions` the ranges are that share a base with this one, in
    /// order of start.
    pub fn overlaps(&self, chrom: &str, start: usize, end: usize) -> Vec<usize> {
        let mut out = Vec::new();
        if let Some(c) = self.chroms.get(chrom) {
            c.each_overlap(start, end, &mut |i| out.push(i.index));
        }
        out
    }

    /// The closest range and the bases between. 0 when it overlaps or touches.
    pub fn nearest(&self, chrom: &str, start: usize, end: usize) -> Option<(usize, usize)> {
        let c = self.chroms.get(chrom)?;
        let mut hit = None;
        c.each_overlap(start, end, &mut |i| hit = hit.or(Some(i.index)));
        if let Some(index) = hit {
            return Some((index, 0));
        }
        let before = c.before(start).map(|i| (i.index, start - i.end));
        let after = c.after(end).map(|i| (i.index, i.start - end));
        match (before, after) {
            (Some(b), Some(a)) => Some(if b.1 <= a.1 { b } else { a }),
            (b, a) => b.or(a),
        }
    }

    /// Ranges that overlap, touch, or lie within `gap` bases, run together.
    pub fn merge(&self, gap: usize) -> Vec<Region> {
        let mut out: Vec<Region> = Vec::new();
        for chrom in &self.order {
            let from = out.len();
            for i in &self.chroms[chrom].items {
                match out[from..].last_mut() {
                    Some(last) if i.start <= last.end + gap => last.end = last.end.max(i.end),
                    _ => out.push(Region { chrom: chrom.clone(), start: i.start, end: i.end, name: String::new() }),
                }
            }
        }
        out
    }

    /// The parts of each range here that nothing in `other` covers.
    pub fn subtract(&self, other: &Intervals) -> Vec<Region> {
        let cover = Intervals::new(other.merge(0));
        let mut out = Vec::new();
        for r in &self.regions {
            let mut at = r.start;
            for k in cover.overlaps(&r.chrom, r.start, r.end) {
                let hole = &cover.regions[k];
                if hole.start > at {
                    out.push(Region { start: at, end: hole.start, ..r.clone() });
                }
                at = at.max(hole.end);
            }
            if at < r.end {
                out.push(Region { start: at, ..r.clone() });
            }
        }
        out
    }

    /// The shared part of every pair that overlaps, one from each set.
    pub fn intersect(&self, other: &Intervals) -> Vec<Region> {
        let mut out = Vec::new();
        for r in &self.regions {
            for k in other.overlaps(&r.chrom, r.start, r.end) {
                let o = &other.regions[k];
                out.push(Region { start: r.start.max(o.start), end: r.end.min(o.end), ..r.clone() });
            }
        }
        out
    }

    /// For each range here, how many of `other` overlap it and how many of its
    /// bases they cover.
    pub fn coverage(&self, other: &Intervals) -> Vec<(usize, usize)> {
        let merged = Intervals::new(other.merge(0));
        self.regions
            .iter()
            .map(|r| {
                let covered = merged
                    .overlaps(&r.chrom, r.start, r.end)
                    .iter()
                    .map(|k| merged.regions[*k].end.min(r.end) - merged.regions[*k].start.max(r.start))
                    .sum();
                (other.overlaps(&r.chrom, r.start, r.end).len(), covered)
            })
            .collect()
    }

    /// Stretches of even depth, as a bedGraph holds them. Bases that nothing
    /// covers are left out.
    pub fn depth(&self) -> Vec<(Region, usize)> {
        let mut out: Vec<(Region, usize)> = Vec::new();
        for chrom in &self.order {
            let mut edges: Vec<(usize, i64)> =
                self.chroms[chrom].items.iter().flat_map(|i| [(i.start, 1), (i.end, -1)]).collect();
            edges.sort_unstable();
            let (mut depth, mut from) = (0i64, 0);
            let mut k = 0;
            while k < edges.len() {
                let at = edges[k].0;
                let before = depth;
                while k < edges.len() && edges[k].0 == at {
                    depth += edges[k].1;
                    k += 1;
                }
                if depth == before {
                    continue;
                }
                if before > 0 {
                    let region = Region { chrom: chrom.clone(), start: from, end: at, name: String::new() };
                    out.push((region, before as usize));
                }
                from = at;
            }
        }
        out
    }

    /// Bases covered at least once.
    pub fn bases(&self) -> usize {
        self.merge(0).iter().map(|r| r.end - r.start).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[(usize, usize)]) -> Intervals {
        Intervals::new(items.iter().map(|(a, b)| region("chr1", *a, *b)).collect())
    }

    fn region(chrom: &str, start: usize, end: usize) -> Region {
        Region { chrom: chrom.into(), start, end, name: String::new() }
    }

    fn spans(regions: &[Region]) -> Vec<(usize, usize)> {
        regions.iter().map(|r| (r.start, r.end)).collect()
    }

    // testdata/intervals.tsv, from bioframe on random ranges.
    #[test]
    fn set_operations_match_bioframe() {
        let rows: Vec<Vec<&str>> =
            include_str!("testdata/intervals.tsv").lines().map(|l| l.split('\t').collect()).collect();
        let of = |kind: &str| rows.iter().filter(|r| r[0] == kind).map(|r| r[1..].join(" ")).collect::<Vec<_>>();
        let load = |kind: &str| {
            let range = |r: &Vec<&str>| Region { name: r[4].into(), ..region(r[1], r[2].parse().unwrap(), r[3].parse().unwrap()) };
            Intervals::new(rows.iter().filter(|r| r[0] == kind).map(range).collect())
        };
        let same = |mut got: Vec<String>, kind: &str| {
            let mut want = of(kind);
            got.sort();
            want.sort();
            assert_eq!(got, want, "{kind}");
        };
        let plain = |r: &Region| format!("{} {} {}", r.chrom, r.start, r.end);
        let (a, b) = (load("a"), load("b"));
        same(a.merge(0).iter().map(plain).collect(), "merge");
        same(a.merge(25).iter().map(plain).collect(), "gap");
        same(a.subtract(&b).iter().map(|r| format!("{} {}", plain(r), r.name)).collect(), "subtract");
        let mut pairs = Vec::new();
        for r in &a.regions {
            for k in b.overlaps(&r.chrom, r.start, r.end) {
                let o = &b.regions[k];
                pairs.push(format!("{} {} {} {}", r.name, o.name, r.start.max(o.start), r.end.min(o.end)));
            }
        }
        same(pairs.clone(), "overlap");
        assert_eq!(a.intersect(&b).len(), pairs.len());
        same(a.regions.iter().zip(a.coverage(&b)).map(|(r, c)| format!("{} {}", r.name, c.1)).collect(), "coverage");
        let far = |r: &Region| format!("{} {}", r.name, b.nearest(&r.chrom, r.start, r.end).unwrap().1);
        same(a.regions.iter().map(far).collect(), "closest");
    }

    // Worked by hand.
    #[test]
    fn small_sets_combine_as_drawn() {
        let a = set(&[(100, 200), (180, 250), (250, 500), (501, 1000)]);
        assert_eq!(spans(&a.merge(0)), [(100, 500), (501, 1000)]);
        assert_eq!(spans(&a.merge(1000)), [(100, 1000)]);

        let (a, b) = (set(&[(10, 20), (100, 200)]), set(&[(0, 30), (180, 300)]));
        assert_eq!(spans(&a.subtract(&b)), [(100, 180)]);

        let (a, b) = (set(&[(10, 20), (30, 40)]), set(&[(15, 20)]));
        assert_eq!(spans(&a.intersect(&b)), [(15, 20)]);

        let b = set(&[(500, 1000), (1300, 2000)]);
        assert_eq!(b.nearest("chr1", 100, 200), Some((0, 300)));

        let a = set(&[(0, 100), (100, 200)]);
        let b = Intervals::new(vec![region("chr1", 10, 20), region("chr1", 20, 30), region("chr1", 30, 40), region("chr1", 100, 200)]);
        assert_eq!(a.coverage(&b), [(3, 30), (1, 100)]);

        let depths: Vec<(usize, usize, usize)> =
            set(&[(10, 20), (20, 30), (0, 500)]).depth().iter().map(|(r, d)| (r.start, r.end, *d)).collect();
        assert_eq!(depths, [(0, 10, 1), (10, 30, 2), (30, 500, 1)]);
    }

    #[test]
    fn the_tree_agrees_with_a_scan() {
        let mut seed = 5u64;
        let mut next = |n: u64| {
            seed = super::super::kmers::scramble(seed);
            (seed % n) as usize
        };
        for round in 0..200 {
            let items: Vec<(usize, usize)> = (0..next(40))
                .map(|_| {
                    let a = next(300);
                    (a, a + next(if round % 2 == 0 { 10 } else { 120 }))
                })
                .collect();
            let tree = set(&items);
            for _ in 0..20 {
                let a = next(330);
                let b = a + 1 + next(20);
                let mut got = tree.overlaps("chr1", a, b);
                got.sort_unstable();
                let want: Vec<usize> = (0..items.len()).filter(|i| items[*i].0 < b && items[*i].1 > a).collect();
                assert_eq!(got, want);
                let gap = |(s, e): (usize, usize)| if s < b && e > a { 0 } else { s.saturating_sub(b).max(a.saturating_sub(e)) };
                let nearest = items.iter().map(|i| gap(*i)).min();
                assert_eq!(tree.nearest("chr1", a, b).map(|n| n.1), nearest, "{items:?} {a} {b}");
            }
        }
        assert!(set(&[]).nearest("chr1", 0, 1).is_none());
        assert!(set(&[(1, 2)]).overlaps("chr2", 0, 9).is_empty());
    }
}
