//! Groups and directions in rows of numbers.

use super::fail;
use crate::linalg::svd;
use faer::Mat;
use monty_vm::Result;

pub fn distance_squared(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

pub struct KMeans {
    pub labels: Vec<f64>,
    pub centres: Vec<Vec<f64>>,
    pub inertia: f64,
    pub iterations: usize,
}

/// Lloyd's algorithm from k-means++ starts, keeping the best of several.
pub fn kmeans(rows: &[Vec<f64>], k: usize, starts: usize, random: &mut dyn FnMut() -> f64) -> Result<KMeans> {
    if k == 0 || k > rows.len() {
        return fail(format!("k-means wants between 1 and {} clusters, not {k}", rows.len()));
    }
    if starts > 10_000 {
        return fail(format!("k-means runs from up to 10000 starts, not {starts}"));
    }
    let mut best: Option<KMeans> = None;
    for _ in 0..starts.max(1) {
        let found = lloyd(rows, spread_out(rows, k, random));
        if best.as_ref().is_none_or(|b| found.inertia < b.inertia) {
            best = Some(found);
        }
    }
    let mut best = best.expect("at least one start ran");
    // Numbering clusters by first appearance makes labels comparable from
    // one run to the next.
    let mut order: Vec<usize> = Vec::new();
    for l in &mut best.labels {
        let old = *l as usize;
        let new = order.iter().position(|o| *o == old).unwrap_or_else(|| {
            order.push(old);
            order.len() - 1
        });
        *l = new as f64;
    }
    order.extend((0..k).filter(|c| !order.contains(c)).collect::<Vec<_>>());
    best.centres = order.iter().map(|&o| best.centres[o].clone()).collect();
    Ok(best)
}

fn spread_out(rows: &[Vec<f64>], k: usize, random: &mut dyn FnMut() -> f64) -> Vec<Vec<f64>> {
    let mut centres = vec![rows[(random() * rows.len() as f64) as usize].clone()];
    let mut nearest: Vec<f64> = rows.iter().map(|r| distance_squared(r, &centres[0])).collect();
    while centres.len() < k {
        let mut left = random() * nearest.iter().sum::<f64>();
        let pick = nearest.iter().position(|d| {
            left -= d;
            left < 0.0
        });
        // Every row sits on a centre already when there are fewer distinct
        // rows than clusters.
        let centre = rows[pick.unwrap_or(centres.len())].clone();
        nearest.iter_mut().zip(rows).for_each(|(d, r)| *d = d.min(distance_squared(r, &centre)));
        centres.push(centre);
    }
    centres
}

fn lloyd(rows: &[Vec<f64>], mut centres: Vec<Vec<f64>>) -> KMeans {
    let mut labels = vec![usize::MAX; rows.len()];
    let mut iterations = 0;
    loop {
        let mut moved = false;
        let mut gaps = vec![0.0; rows.len()];
        for (i, r) in rows.iter().enumerate() {
            let (label, gap) = centres
                .iter()
                .map(|c| distance_squared(r, c))
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("there is at least one centre");
            moved |= labels[i] != label;
            labels[i] = label;
            gaps[i] = gap;
        }
        if !moved || iterations == 300 {
            return KMeans {
                labels: labels.iter().map(|&l| l as f64).collect(),
                centres,
                inertia: gaps.iter().sum(),
                iterations,
            };
        }
        iterations += 1;
        let width = rows[0].len();
        let mut sums = vec![vec![0.0; width]; centres.len()];
        let mut sizes = vec![0.0; centres.len()];
        for (r, &l) in rows.iter().zip(&labels) {
            sizes[l] += 1.0;
            sums[l].iter_mut().zip(r).for_each(|(s, x)| *s += x);
        }
        for (c, (sum, size)) in centres.iter_mut().zip(sums.iter().zip(&sizes)) {
            // An empty cluster keeps its centre and may win rows back.
            if *size > 0.0 {
                *c = sum.iter().map(|s| s / size).collect();
            }
        }
    }
}

/// Clusters below the number of rows are single rows. The merge at place i
/// makes cluster rows + i.
pub struct Merge {
    pub a: usize,
    pub b: usize,
    pub height: f64,
    pub size: usize,
}

/// Agglomerative clustering by the nearest-neighbour chain, which takes n^2
/// steps for every linkage here.
pub fn hierarchical(rows: &[Vec<f64>], linkage: &str) -> Result<Vec<Merge>> {
    let n = rows.len();
    if !["single", "complete", "average", "ward"].contains(&linkage) {
        return fail(format!("unknown linkage '{linkage}', use single, complete, average or ward"));
    }
    if n > 30_000 {
        return fail(format!("hierarchical clustering holds every pair of rows, and {n} rows are too many"));
    }
    let ward = linkage == "ward";
    let at = |i: usize, j: usize| {
        let (i, j) = if i < j { (i, j) } else { (j, i) };
        i * (2 * n - i - 1) / 2 + j - i - 1
    };
    let mut gaps = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in i + 1..n {
            let d = distance_squared(&rows[i], &rows[j]);
            // Ward's update is linear in squared distances.
            gaps.push(if ward { d } else { d.sqrt() });
        }
    }
    let mut size = vec![1.0; n];
    let mut alive = vec![true; n];
    let mut chain: Vec<usize> = Vec::new();
    let mut found: Vec<(usize, usize, f64)> = Vec::with_capacity(n - 1);
    while found.len() + 1 < n {
        if chain.is_empty() {
            chain.push(alive.iter().position(|a| *a).expect("clusters remain to merge"));
        }
        let (a, b, height) = loop {
            let top = chain[chain.len() - 1];
            let before = chain.len().checked_sub(2).map(|i| chain[i]);
            // A tie goes to the previous link, or the chain could circle.
            let (mut near, mut least) = before.map_or((usize::MAX, f64::INFINITY), |b| (b, gaps[at(top, b)]));
            for (j, _) in alive.iter().enumerate().filter(|(j, live)| **live && *j != top) {
                let gap = gaps[at(top, j)];
                if gap < least {
                    (near, least) = (j, gap);
                }
            }
            if before == Some(near) {
                break (top, near, least);
            }
            chain.push(near);
        };
        chain.truncate(chain.len() - 2);
        found.push((a, b, if ward { height.sqrt() } else { height }));
        let (na, nb) = (size[a], size[b]);
        for j in 0..n {
            if !alive[j] || j == a || j == b {
                continue;
            }
            let (da, db) = (gaps[at(a, j)], gaps[at(b, j)]);
            gaps[at(b, j)] = match linkage {
                "single" => da.min(db),
                "complete" => da.max(db),
                "average" => (na * da + nb * db) / (na + nb),
                _ => ((na + size[j]) * da + (nb + size[j]) * db - size[j] * height) / (na + nb + size[j]),
            };
        }
        alive[a] = false;
        size[b] = na + nb;
    }
    // The chain finds merges out of order, each named by one of its rows.
    found.sort_by(|x, y| x.2.total_cmp(&y.2));
    let mut parent: Vec<usize> = (0..2 * n - 1).collect();
    let mut sizes = vec![1; 2 * n - 1];
    let root = |parent: &mut Vec<usize>, mut i: usize| {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    };
    let mut merges = Vec::with_capacity(n - 1);
    for (step, (a, b, height)) in found.into_iter().enumerate() {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        let made = n + step;
        parent[a] = made;
        parent[b] = made;
        sizes[made] = sizes[a] + sizes[b];
        merges.push(Merge { a: a.min(b), b: a.max(b), height, size: sizes[made] });
    }
    Ok(merges)
}

/// The rows in the order that lets a dendrogram draw without crossings.
pub fn leaf_order(merges: &[Merge]) -> Vec<usize> {
    let n = merges.len() + 1;
    let mut stack = vec![2 * n - 2];
    let mut out = Vec::with_capacity(n);
    while let Some(c) = stack.pop() {
        if c < n {
            out.push(c);
        } else {
            stack.push(merges[c - n].b);
            stack.push(merges[c - n].a);
        }
    }
    out
}

/// Labels from undoing the last k - 1 merges, numbered by first appearance.
pub fn cut(pairs: &[(usize, usize)], k: usize) -> Result<Vec<f64>> {
    let n = pairs.len() + 1;
    if k == 0 || k > n {
        return fail(format!("a tree of {n} rows cuts into 1 to {n} clusters, not {k}"));
    }
    let mut parent: Vec<usize> = (0..2 * n - 1).collect();
    for (step, &(a, b)) in pairs.iter().take(n - k).enumerate() {
        if a >= n + step || b >= n + step {
            return fail("a merge names a cluster that does not exist yet");
        }
        parent[a] = n + step;
        parent[b] = n + step;
    }
    let mut seen: Vec<usize> = Vec::new();
    Ok((0..n)
        .map(|mut i| {
            while parent[i] != i {
                i = parent[i];
            }
            let label = seen.iter().position(|s| *s == i).unwrap_or_else(|| {
                seen.push(i);
                seen.len() - 1
            });
            label as f64
        })
        .collect())
}

pub struct Pca {
    pub scores: Vec<Vec<f64>>,
    pub loadings: Vec<Vec<f64>>,
    pub variance: Vec<f64>,
    pub explained: Vec<f64>,
    pub centre: Vec<f64>,
    pub scale: Vec<f64>,
}

pub fn pca(rows: &[Vec<f64>], components: Option<usize>, scaled: bool) -> Result<Pca> {
    let (n, p) = (rows.len(), rows[0].len());
    if n < 2 {
        return fail("principal components need at least 2 rows");
    }
    let columns: Vec<Vec<f64>> = (0..p).map(|j| rows.iter().map(|r| r[j]).collect()).collect();
    let centre: Vec<f64> = columns.iter().map(|c| super::describe::mean(c)).collect();
    let mut scale = vec![1.0; p];
    if scaled {
        for (j, c) in columns.iter().enumerate() {
            scale[j] = super::describe::sd(c);
            if scale[j] == 0.0 {
                return fail(format!("column {j} never varies, so it cannot be scaled"));
            }
        }
    }
    let m = Mat::from_fn(n, p, |i, j| (rows[i][j] - centre[j]) / scale[j]);
    let (u, s, v) = svd(&m)?;
    let total: f64 = s.iter().map(|x| x * x).sum();
    if total == 0.0 {
        return fail("every row is the same, so there are no components");
    }
    let most = s.len().min(n - 1);
    let k = components.unwrap_or(most);
    if k == 0 || k > most {
        return fail(format!("{n} rows of {p} columns have 1 to {most} components, not {k}"));
    }
    Ok(Pca {
        scores: (0..n).map(|i| (0..k).map(|c| u[(i, c)] * s[c]).collect()).collect(),
        loadings: (0..p).map(|j| (0..k).map(|c| v[(j, c)]).collect()).collect(),
        variance: s[..k].iter().map(|x| x * x / (n as f64 - 1.0)).collect(),
        explained: s[..k].iter().map(|x| x * x / total).collect(),
        centre,
        scale,
    })
}
