//! Multiple alignment by joining profiles up a guide tree, and distances
//! between its rows.

use super::align::{align, around_corners, path, Gap, Matrix, Mode};
use super::tree::{upgma, Tree};
use monty_vm::{Error, Result};
use rayon::prelude::*;

/// A gap in a row. No alphabet here uses it as a symbol.
pub const GAP: u8 = 0;

pub struct Msa {
    pub names: Vec<String>,
    /// All of one length, in the order the sequences were given.
    pub rows: Vec<Vec<u8>>,
    pub guide: Option<Tree>,
}

/// An alignment part way up the tree.
struct Profile {
    members: Vec<usize>,
    rows: Vec<Vec<u8>>,
}

impl Profile {
    fn len(&self) -> usize {
        self.rows[0].len()
    }

    /// For each column, how much of it is each symbol. What is left over from
    /// one is gaps.
    fn columns(&self, matrix: &Matrix) -> Vec<Vec<f32>> {
        let share = 1.0 / self.rows.len() as f32;
        let mut out = vec![vec![0.0; matrix.scores.len()]; self.len()];
        for row in &self.rows {
            for (slot, c) in out.iter_mut().zip(row) {
                if *c != GAP {
                    slot[matrix.index[*c as usize] as usize] += share;
                }
            }
        }
        out
    }
}

/// A gap costs less where the profile already has gaps, so gaps gather in
/// columns, as in CLUSTAL W (Thompson et al. 1994).
fn costs(columns: &[Vec<f32>], gap: Gap) -> Vec<Gap> {
    columns
        .iter()
        .map(|c| {
            let filled: f32 = c.iter().sum();
            Gap { open: gap.open * filled, extend: gap.extend * filled }
        })
        .collect()
}

fn join(a: Profile, b: Profile, matrix: &Matrix, gap: Gap) -> Result<Profile> {
    let (left, right) = (a.columns(matrix), b.columns(matrix));
    let band = if a.len().saturating_mul(b.len()) > 1 << 28 {
        around_corners(a.len(), b.len(), 1000)
    } else {
        None
    };
    // What each symbol scores on average against each column of the right.
    let expected: Vec<Vec<f32>> = matrix
        .scores
        .iter()
        .map(|scores| right.iter().map(|c| c.iter().zip(scores).map(|(f, s)| f * s).sum()).collect())
        .collect();
    let found = path(&costs(&left, gap), &costs(&right, gap), Mode::Global, band, |i, row| {
        row.fill(0.0);
        for (share, scores) in left[i].iter().zip(&expected).filter(|(f, _)| **f > 0.0) {
            row.iter_mut().zip(scores).for_each(|(slot, s)| *slot += share * s);
        }
    })?;
    let spread = |rows: Vec<Vec<u8>>, skip: u8| -> Vec<Vec<u8>> {
        rows.into_iter()
            .map(|row| {
                let (mut out, mut at) = (Vec::with_capacity(row.len()), 0);
                for (op, n) in &found.ops {
                    let n = *n as usize;
                    if *op == skip {
                        out.resize(out.len() + n, GAP);
                    } else {
                        out.extend_from_slice(&row[at..at + n]);
                        at += n;
                    }
                }
                out
            })
            .collect()
    };
    let mut rows = spread(a.rows, b'D');
    rows.extend(spread(b.rows, b'I'));
    Ok(Profile { members: [a.members, b.members].concat(), rows })
}

/// One minus the identity of every pair, each aligned end to end.
fn pair_distances(seqs: &[Vec<u8>], matrix: &Matrix, gap: Gap) -> Result<Vec<Vec<f64>>> {
    let n = seqs.len();
    let pairs: Vec<(usize, usize)> = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).collect();
    let found: Vec<f64> = pairs
        .par_iter()
        .map(|(i, j)| {
            let (a, b) = (&seqs[*i], &seqs[*j]);
            let band = (a.len().max(b.len()) > 2000).then(|| around_corners(a.len(), b.len(), 200)).flatten();
            let p = align(a, b, matrix, gap, Mode::Global, band)?;
            let (mut x, mut y, mut same, mut pairs) = (0, 0, 0, 0);
            for (op, n) in &p.ops {
                let n = *n as usize;
                if *op == b'M' {
                    same += (0..n).filter(|k| a[x + k] == b[y + k]).count();
                    pairs += n;
                }
                x += if *op == b'D' { 0 } else { n };
                y += if *op == b'I' { 0 } else { n };
            }
            Ok(if pairs == 0 { 1.0 } else { 1.0 - same as f64 / pairs as f64 })
        })
        .collect::<Result<_>>()?;
    let mut out = vec![vec![0.0; n]; n];
    for ((i, j), d) in pairs.into_iter().zip(found) {
        (out[i][j], out[j][i]) = (d, d);
    }
    Ok(out)
}

pub fn progressive(names: Vec<String>, seqs: &[Vec<u8>], matrix: &Matrix, gap: Gap) -> Result<Msa> {
    if names.len() != seqs.len() {
        return Err(Error::new(format!("{} names do not go with {} sequences", names.len(), seqs.len()), 0));
    }
    if seqs.is_empty() || seqs.iter().any(Vec::is_empty) {
        return Err(Error::new("a multiple alignment wants sequences, none of them empty", 0));
    }
    if seqs.len() == 1 {
        return Ok(Msa { names, rows: seqs.to_vec(), guide: None });
    }
    let guide = upgma(&names, &pair_distances(seqs, matrix, gap)?);
    let mut parts: Vec<Option<Profile>> = Vec::with_capacity(guide.nodes.len());
    for node in &guide.nodes {
        let mut children = node.children.iter().filter_map(|c| parts[c.0].take()).collect::<Vec<_>>().into_iter();
        let profile = match (children.next(), children.next()) {
            (Some(a), Some(b)) => join(a, b, matrix, gap)?,
            _ => Profile { members: vec![node.leaf], rows: vec![seqs[node.leaf].clone()] },
        };
        parts.push(Some(profile));
    }
    let mut rows = vec![Vec::new(); seqs.len()];
    if let Some(Some(top)) = parts.pop() {
        for (member, row) in top.members.into_iter().zip(top.rows) {
            rows[member] = row;
        }
    }
    Ok(Msa { names, rows, guide: Some(guide) })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Model {
    /// The share of columns that differ.
    Raw,
    /// Jukes and Cantor 1969.
    JukesCantor,
    /// Kimura 1980 for bases, which weighs transitions apart, and Kimura 1983
    /// for amino acids.
    Kimura,
}

impl Msa {
    /// Distances between rows over the columns where neither has a gap.
    pub fn distances(&self, model: Model, protein: bool) -> Result<Vec<Vec<f64>>> {
        let n = self.rows.len();
        let mut out = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in i + 1..n {
                let d = distance(&self.rows[i], &self.rows[j], model, protein).ok_or_else(|| {
                    Error::new(
                        format!("'{}' and '{}' are too far apart for this model", self.names[i], self.names[j]),
                        0,
                    )
                    .hint("model: \"raw\" always has an answer")
                })?;
                (out[i][j], out[j][i]) = (d, d);
            }
        }
        Ok(out)
    }

    /// The commonest symbol of each column, None where most rows have a gap.
    pub fn consensus(&self) -> Vec<Option<u8>> {
        let mut out = Vec::new();
        for c in 0..self.rows[0].len() {
            let mut counts = [0usize; 256];
            self.rows.iter().for_each(|r| counts[r[c] as usize] += 1);
            let best = (1..256).max_by_key(|s| (counts[*s], std::cmp::Reverse(*s))).unwrap_or(0);
            out.push((counts[GAP as usize] * 2 <= self.rows.len()).then_some(best as u8));
        }
        out
    }
}

fn distance(a: &[u8], b: &[u8], model: Model, protein: bool) -> Option<f64> {
    let (mut columns, mut transitions, mut others) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b).filter(|(x, y)| **x != GAP && **y != GAP) {
        columns += 1.0;
        if x != y {
            if !protein && super::chemistry::is_transition(*x, *y) { transitions += 1.0 } else { others += 1.0 }
        }
    }
    if columns == 0.0 {
        return None;
    }
    let (p, q) = (transitions / columns, others / columns);
    let raw = p + q;
    let d = match (model, protein) {
        (Model::Raw, _) => raw,
        (Model::JukesCantor, _) => {
            let b = if protein { 19.0 / 20.0 } else { 0.75 };
            -b * (1.0 - raw / b).ln()
        }
        (Model::Kimura, true) => -(1.0 - raw - 0.2 * raw * raw).ln(),
        (Model::Kimura, false) => -0.5 * (1.0 - 2.0 * p - q).ln() - 0.25 * (1.0 - 2.0 * q).ln(),
    };
    // A log of zero or less is a pair past the point the model saturates.
    d.is_finite().then_some(d.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::super::align::tests::{HBA, HBB};
    use super::super::seq::{dna, DNA_LETTERS};
    use super::*;

    const GAPS: Gap = Gap { open: 10.0, extend: 0.5 };

    fn text(row: &[u8]) -> String {
        row.iter().map(|b| if *b == GAP { '-' } else { *b as char }).collect()
    }

    fn numbered(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("s{i}")).collect()
    }

    #[test]
    fn two_sequences_align_as_the_pairwise_aligner_aligns_them() {
        let m = Matrix::blosum62();
        let msa = progressive(numbered(2), &[HBA.to_vec(), HBB.to_vec()], &m, GAPS).unwrap();
        let pair = align(HBA, HBB, &m, GAPS, Mode::Global, None).unwrap();
        let rows = super::super::align::rows(&pair, HBA, HBB, &m, |b| b as char);
        assert_eq!([text(&msa.rows[0]), text(&msa.rows[1])], [rows.top, rows.bottom]);
    }

    // The structural alignment of the globins (Lesk and Chothia 1980) puts the
    // distal and the proximal histidine of every chain in one column.
    #[test]
    fn the_haem_histidines_of_the_globins_share_a_column() {
        let myoglobin = b"MGLSDGEWQLVLNVWGKVEADIPGHGQEVLIRLFKGHPETLEKFDKFKHLKSEDEMKASEDLKKHGATVLTALGGILKKKGHHEAEIKPLAQSHATKHKIPVKYLEFISECIIQVLQSKHPGDFGADAQGAMNKALELFRKDMASNYKELGFQG";
        let seqs = [HBA.to_vec(), HBB.to_vec(), myoglobin.to_vec()];
        let msa = progressive(numbered(3), &seqs, &Matrix::blosum62(), GAPS).unwrap();
        let column = |row: usize, residue: usize| {
            msa.rows[row].iter().enumerate().filter(|c| *c.1 != GAP).nth(residue).unwrap().0
        };
        for (row, seq) in seqs.iter().enumerate() {
            let back: Vec<u8> = msa.rows[row].iter().copied().filter(|b| *b != GAP).collect();
            assert_eq!(&back, seq);
        }
        // Counted with the initiator methionine: E7 then F8.
        for places in [[58, 63, 64], [87, 92, 93]] {
            assert!(places.iter().zip(&seqs).all(|(p, s)| s[*p] == b'H'));
            assert_eq!(column(0, places[0]), column(1, places[1]));
            assert_eq!(column(1, places[1]), column(2, places[2]));
        }
        assert_eq!(msa.guide.unwrap().order(), [0, 1, 2]);
    }

    // The formulas of Jukes and Cantor 1969 and Kimura 1980, worked by hand
    // for p = 2/10 with one transition and one transversion.
    #[test]
    fn corrected_distances_follow_the_models() {
        let row = |s: &str| dna(s).unwrap().codes();
        let msa = Msa { names: numbered(2), rows: vec![row("ACGTACGTAC"), row("GCGTACGTAA")], guide: None };
        let at = |m| msa.distances(m, false).unwrap()[0][1];
        assert_eq!(at(Model::Raw), 0.2);
        assert!((at(Model::JukesCantor) - 0.232_616_196_227_879_6).abs() < 1e-12);
        let k80 = -0.5 * (1.0f64 - 0.2 - 0.1).ln() - 0.25 * (1.0f64 - 0.2).ln();
        assert!((at(Model::Kimura) - k80).abs() < 1e-12);
        let far = Msa { names: numbered(2), rows: vec![row("ACGT"), row("CATG")], guide: None };
        assert!(far.distances(Model::JukesCantor, false).is_err());
    }

    #[test]
    fn consensus_takes_the_majority() {
        let row = |s: &str| s.bytes().map(|b| if b == b'-' { GAP } else { b }).collect::<Vec<_>>();
        let msa = Msa { names: numbered(3), rows: vec![row("AC-T"), row("AC-G"), row("ATAG")], guide: None };
        assert_eq!(msa.consensus(), [Some(b'A'), Some(b'C'), None, Some(b'G')]);
        assert_eq!(DNA_LETTERS[GAP as usize], b'=');
    }
}
