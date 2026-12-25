//! Trees from distances, by UPGMA and neighbour joining.

use monty_vm::{Error, Result};
use std::fmt::Write;

#[derive(Clone)]
pub struct Node {
    /// Each child and the length of the branch to it.
    pub children: Vec<(usize, f64)>,
    /// The leaf's number, for a node with no children.
    pub leaf: usize,
}

#[derive(Clone)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub root: usize,
    pub names: Vec<String>,
}

pub fn check(names: &[String], d: &[Vec<f64>]) -> Result<()> {
    let n = names.len();
    if n < 2 {
        return Err(Error::new("a tree wants at least two names", 0));
    }
    if d.len() != n || d.iter().any(|r| r.len() != n) {
        return Err(Error::new(format!("{n} names want a {n} by {n} table of distances"), 0));
    }
    for i in 0..n {
        for j in 0..n {
            if !(d[i][j] >= 0.0 && d[i][j].is_finite()) || (d[i][j] - d[j][i]).abs() > 1e-9 {
                return Err(Error::new(
                    format!("the distance from '{}' to '{}' has to be 0 or more and the same both ways", names[i], names[j]),
                    0,
                ));
            }
        }
    }
    Ok(())
}

fn leaves(names: &[String]) -> Vec<Node> {
    (0..names.len()).map(|leaf| Node { children: Vec::new(), leaf }).collect()
}

/// Sokal and Michener 1958. Every leaf ends up as far from the root as every
/// other.
pub fn upgma(names: &[String], distances: &[Vec<f64>]) -> Tree {
    let mut d = distances.to_vec();
    let mut nodes = leaves(names);
    // The node each row stands for, how many leaves are under it, its height.
    let mut live: Vec<(usize, f64, f64)> = (0..names.len()).map(|i| (i, 1.0, 0.0)).collect();
    while live.len() > 1 {
        let (mut a, mut b) = (0, 1);
        for i in 0..live.len() {
            for j in i + 1..live.len() {
                if d[i][j] < d[a][b] {
                    (a, b) = (i, j);
                }
            }
        }
        let height = d[a][b] / 2.0;
        let (x, y) = (live[a], live[b]);
        nodes.push(Node { children: vec![(x.0, height - x.2), (y.0, height - y.2)], leaf: 0 });
        for k in 0..live.len() {
            let mean = (d[a][k] * x.1 + d[b][k] * y.1) / (x.1 + y.1);
            (d[a][k], d[k][a]) = (mean, mean);
        }
        d[a][a] = 0.0;
        live[a] = (nodes.len() - 1, x.1 + y.1, height);
        live.remove(b);
        d.remove(b);
        d.iter_mut().for_each(|r| {
            r.remove(b);
        });
    }
    Tree { root: nodes.len() - 1, nodes, names: names.to_vec() }
}

/// Saitou and Nei 1987, in the form of Studier and Keppler 1988. The tree has
/// no root, so the last three nodes meet at one.
pub fn neighbour_joining(names: &[String], distances: &[Vec<f64>]) -> Tree {
    let mut d = distances.to_vec();
    let mut nodes = leaves(names);
    let mut live: Vec<usize> = (0..names.len()).collect();
    while live.len() > 3 {
        let n = live.len() as f64;
        let sums: Vec<f64> = d.iter().map(|r| r.iter().sum()).collect();
        let (mut a, mut b, mut best) = (0, 1, f64::INFINITY);
        for i in 0..live.len() {
            for j in i + 1..live.len() {
                let q = (n - 2.0) * d[i][j] - sums[i] - sums[j];
                if q < best {
                    (a, b, best) = (i, j, q);
                }
            }
        }
        let to_a = d[a][b] / 2.0 + (sums[a] - sums[b]) / (2.0 * (n - 2.0));
        nodes.push(Node { children: vec![(live[a], to_a), (live[b], d[a][b] - to_a)], leaf: 0 });
        let joined = d[a][b];
        for k in 0..live.len() {
            let away = (d[a][k] + d[b][k] - joined) / 2.0;
            (d[a][k], d[k][a]) = (away, away);
        }
        d[a][a] = 0.0;
        live[a] = nodes.len() - 1;
        live.remove(b);
        d.remove(b);
        d.iter_mut().for_each(|r| {
            r.remove(b);
        });
    }
    let children = if let [a, b, c] = live[..] {
        let (ab, ac, bc) = (d[0][1], d[0][2], d[1][2]);
        vec![(a, (ab + ac - bc) / 2.0), (b, (ab + bc - ac) / 2.0), (c, (ac + bc - ab) / 2.0)]
    } else {
        vec![(live[0], d[0][1] / 2.0), (live[1], d[0][1] / 2.0)]
    };
    nodes.push(Node { children, leaf: 0 });
    Tree { root: nodes.len() - 1, nodes, names: names.to_vec() }
}

/// Six significant figures, which is as many as a distance can support.
fn short(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return "0".to_string();
    }
    let places = (5 - x.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let text = format!("{x:.places$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

impl Tree {
    /// Leaf numbers, left to right.
    pub fn order(&self) -> Vec<usize> {
        let (mut out, mut stack) = (Vec::new(), vec![self.root]);
        while let Some(at) = stack.pop() {
            let node = &self.nodes[at];
            if node.children.is_empty() {
                out.push(node.leaf);
            }
            stack.extend(node.children.iter().rev().map(|c| c.0));
        }
        out
    }

    /// Children always come before their parent in `nodes`, so one pass in
    /// order writes every subtree with no recursion to overflow.
    pub fn newick(&self) -> String {
        let mut text: Vec<String> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if node.children.is_empty() {
                let name = &self.names[node.leaf];
                let plain = !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || "()[]{}:;,'\"".contains(c));
                text.push(if plain { name.clone() } else { format!("'{}'", name.replace('\'', "''")) });
                continue;
            }
            let mut out = String::from("(");
            for (i, (child, length)) in node.children.iter().enumerate() {
                let comma = if i > 0 { "," } else { "" };
                let _ = write!(out, "{comma}{}:{}", std::mem::take(&mut text[*child]), short(*length));
            }
            out.push(')');
            text.push(out);
        }
        text.pop().unwrap_or_default() + ";"
    }

    /// The length of the path between two leaves.
    pub fn distance(&self, a: &str, b: &str) -> Result<f64> {
        let find = |name: &str| {
            self.names.iter().position(|n| n == name).ok_or_else(|| Error::new(format!("the tree has no '{name}'"), 0))
        };
        let mut parent = vec![None; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            node.children.iter().for_each(|(c, length)| parent[*c] = Some((i, *length)));
        }
        let climb = |mut at: usize| {
            let (mut out, mut far) = (vec![(at, 0.0)], 0.0);
            while let Some((up, length)) = parent[at] {
                far += length;
                out.push((up, far));
                at = up;
            }
            out
        };
        let (left, right) = (climb(find(a)?), climb(find(b)?));
        let meeting = left.iter().find_map(|(n, x)| right.iter().find(|(m, _)| m == n).map(|(_, y)| x + y));
        Ok(meeting.unwrap_or(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        text.chars().map(|c| c.to_string()).collect()
    }

    fn table(rows: &[&[f64]]) -> Vec<Vec<f64>> {
        rows.iter().map(|r| r.to_vec()).collect()
    }

    // The worked example of the Wikipedia article "Neighbor joining", whose
    // branches are a 2, b 3, c 4, d 2, e 1, u-v 3 and v-w 2.
    #[test]
    fn neighbour_joining_recovers_an_additive_tree() {
        let d = table(&[
            &[0.0, 5.0, 9.0, 9.0, 8.0],
            &[5.0, 0.0, 10.0, 10.0, 9.0],
            &[9.0, 10.0, 0.0, 8.0, 7.0],
            &[9.0, 10.0, 8.0, 0.0, 3.0],
            &[8.0, 9.0, 7.0, 3.0, 0.0],
        ]);
        let tree = neighbour_joining(&names("abcde"), &d);
        assert_eq!(tree.newick(), "(((a:2,b:3):3,c:4):2,d:2,e:1);");
        for (i, row) in d.iter().enumerate() {
            for (j, want) in row.iter().enumerate() {
                let (x, y) = (names("abcde")[i].clone(), names("abcde")[j].clone());
                assert!((tree.distance(&x, &y).unwrap() - want).abs() < 1e-9);
            }
        }
    }

    // The 5S ribosomal RNA example of the Wikipedia article "UPGMA", with
    // heights 8.5, 11, 14 and 16.5.
    #[test]
    fn upgma_gives_the_published_heights() {
        let d = table(&[
            &[0.0, 17.0, 21.0, 31.0, 23.0],
            &[17.0, 0.0, 30.0, 34.0, 21.0],
            &[21.0, 30.0, 0.0, 28.0, 39.0],
            &[31.0, 34.0, 28.0, 0.0, 43.0],
            &[23.0, 21.0, 39.0, 43.0, 0.0],
        ]);
        let tree = upgma(&names("abcde"), &d);
        assert_eq!(tree.newick(), "(((a:8.5,b:8.5):2.5,e:11):5.5,(c:14,d:14):2.5);");
        assert_eq!(tree.order(), [0, 1, 4, 2, 3]);
    }

    #[test]
    fn odd_names_are_quoted_and_bad_tables_refused() {
        let two = ["Homo sapiens".to_string(), "it's".to_string()];
        let d = table(&[&[0.0, 0.5], &[0.5, 0.0]]);
        assert_eq!(neighbour_joining(&two, &d).newick(), "('Homo sapiens':0.25,'it''s':0.25);");
        assert!(check(&two, &table(&[&[0.0, 0.5], &[0.4, 0.0]])).is_err());
        assert!(check(&two, &table(&[&[0.0, f64::NAN], &[0.4, 0.0]])).is_err());
        assert_eq!(short(0.1234567), "0.123457");
    }
}
