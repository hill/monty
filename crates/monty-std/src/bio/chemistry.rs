//! Melting temperature, mass and charge.

use super::codes::Code;
use super::seq::{complement, Nuc, A, C, G, T};
use monty_vm::{Error, Result};

/// Allawi and SantaLucia 1997, Biochemistry 36, 10581, in kcal/mol and
/// cal/(mol K), for the top strand read 5' to 3'.
const STACKS: [(&[u8; 2], f64, f64); 10] = [
    (&[A, A], -7.9, -22.2),
    (&[A, T], -7.2, -20.4),
    (&[T, A], -7.2, -21.3),
    (&[C, A], -8.5, -22.7),
    (&[G, T], -8.4, -22.4),
    (&[C, T], -7.8, -21.0),
    (&[G, A], -8.2, -22.2),
    (&[C, G], -10.6, -27.2),
    (&[G, C], -9.8, -24.4),
    (&[G, G], -8.0, -19.9),
];

pub struct Salt {
    /// Millimolar.
    pub sodium: f64,
    pub magnesium: f64,
    pub dntp: f64,
}

impl Salt {
    /// The sodium that would steady a duplex as much, in molar. Von Ahsen et
    /// al. 2001. dNTPs take magnesium out of solution one for one.
    fn equivalent(&self) -> f64 {
        let free = (self.magnesium - self.dntp).max(0.0);
        (self.sodium + 120.0 * free.sqrt()) / 1000.0
    }
}

fn plain(seq: &Nuc) -> Result<Vec<u8>> {
    let codes = seq.codes();
    if codes.len() < 2 {
        return Err(Error::new("a melting temperature wants at least two bases", 0));
    }
    if codes.iter().any(|c| !c.is_power_of_two()) {
        return Err(Error::new("a melting temperature wants only A, C, G and T", 0));
    }
    Ok(codes)
}

/// Nearest-neighbour melting temperature in Celsius, with SantaLucia's 1998
/// entropy correction for salt. Strand concentrations are nanomolar. A
/// palindrome pairs with itself, so for one the template is not counted.
pub fn melting(seq: &Nuc, salt: &Salt, primer: f64, template: f64) -> Result<f64> {
    let codes = plain(seq)?;
    let sodium = salt.equivalent();
    if sodium <= 0.0 {
        return Err(Error::new("a duplex needs some salt, so give sodium or magnesium above zero", 0));
    }
    let (mut heat, mut entropy) = (0.0, 0.0);
    for pair in codes.windows(2) {
        let other = [complement(pair[1]), complement(pair[0])];
        for (stack, h, s) in &STACKS {
            if stack[..] == *pair || stack[..] == other {
                heat += h;
                entropy += s;
                break;
            }
        }
    }
    for end in [codes[0], codes[codes.len() - 1]] {
        let (h, s) = if end == A || end == T { (2.3, 4.1) } else { (0.1, -2.8) };
        heat += h;
        entropy += s;
    }
    let palindrome = codes.iter().zip(codes.iter().rev()).all(|(a, b)| *a == complement(*b));
    let strands = if palindrome {
        entropy -= 1.4;
        primer
    } else {
        primer - template / 2.0
    };
    if strands <= 0.0 {
        return Err(Error::new("the primer has to outnumber half the template", 0));
    }
    entropy += 0.368 * (codes.len() - 1) as f64 * sodium.ln();
    Ok(1000.0 * heat / (entropy + 1.987 * (strands * 1e-9).ln()) - 273.15)
}

/// The Wallace rule, 2 for each A or T and 4 for each G or C.
pub fn wallace(seq: &Nuc) -> Result<f64> {
    Ok(plain(seq)?.iter().map(|c| if *c == G || *c == C { 4.0 } else { 2.0 }).sum())
}

/// The composition formula of von Ahsen et al. 2001, for a duplex longer than
/// the nearest-neighbour model was fitted to.
pub fn melting_by_gc(seq: &Nuc, salt: &Salt) -> Result<f64> {
    let n = plain(seq)?.len() as f64;
    let sodium = salt.equivalent();
    if sodium <= 0.0 {
        return Err(Error::new("a duplex needs some salt, so give sodium or magnesium above zero", 0));
    }
    Ok(81.5 + 16.6 * (sodium / (1.0 + 0.7 * sodium)).log10() + 41.0 * seq.gc() - 500.0 / n)
}

const WATER: f64 = 18.0153;

/// Daltons for one strand carrying a 5' phosphate. An ambiguous base has no
/// single mass and is refused.
pub fn nucleotide_mass(seq: &Nuc, ribose: bool) -> Result<f64> {
    let weights = if ribose {
        [347.2212, 323.1965, 363.2206, 324.1813]
    } else {
        [331.2218, 307.1971, 347.2212, 322.2085]
    };
    let mut total = 0.0;
    for code in seq.codes() {
        let i = super::seq::two_bit(code)
            .ok_or_else(|| Error::new("an ambiguous base has no single mass", 0))?;
        total += weights[i as usize];
    }
    Ok(total - seq.len().saturating_sub(1) as f64 * WATER)
}

fn residue_mass(aa: u8) -> Option<f64> {
    Some(match aa {
        b'A' => 89.0932,
        b'C' => 121.1582,
        b'D' => 133.1027,
        b'E' => 147.1293,
        b'F' => 165.1891,
        b'G' => 75.0666,
        b'H' => 155.1546,
        b'I' | b'L' | b'J' => 131.1729,
        b'K' => 146.1876,
        b'M' => 149.2113,
        b'N' => 132.1179,
        b'O' => 255.3134,
        b'P' => 115.1305,
        b'Q' => 146.1445,
        b'R' => 174.201,
        b'S' => 105.0926,
        b'T' => 119.1192,
        b'U' => 168.0532,
        b'V' => 117.1463,
        b'W' => 204.2252,
        b'Y' => 181.1885,
        _ => return None,
    })
}

pub fn protein_mass(letters: &[u8]) -> Result<f64> {
    let mut total = 0.0;
    for aa in letters {
        total += residue_mass(*aa)
            .ok_or_else(|| Error::new(format!("'{}' has no single mass", *aa as char), 0))?;
    }
    Ok(total - letters.len().saturating_sub(1) as f64 * WATER)
}

/// Kyte and Doolittle 1982, averaged over the residues it scores.
pub fn hydropathy(letters: &[u8]) -> f64 {
    let scores: Vec<f64> = letters
        .iter()
        .filter_map(|aa| {
            Some(match aa {
                b'A' => 1.8,
                b'R' => -4.5,
                b'N' | b'D' | b'Q' | b'E' => -3.5,
                b'C' => 2.5,
                b'G' => -0.4,
                b'H' => -3.2,
                b'I' => 4.5,
                b'L' => 3.8,
                b'K' => -3.9,
                b'M' => 1.9,
                b'F' => 2.8,
                b'P' => -1.6,
                b'S' => -0.8,
                b'T' => -0.7,
                b'W' => -0.9,
                b'Y' => -1.3,
                b'V' => 4.2,
                _ => return None,
            })
        })
        .collect();
    if scores.is_empty() { 0.0 } else { scores.iter().sum::<f64>() / scores.len() as f64 }
}

/// Net charge at a pH, with the pK values of Bjellqvist et al. 1993 and 1994.
/// The residue at each end shifts the pK of the terminus.
pub fn charge(letters: &[u8], ph: f64) -> f64 {
    let (Some(first), Some(last)) = (letters.first(), letters.last()) else { return 0.0 };
    let n_term = match first {
        b'A' => 7.59,
        b'M' => 7.0,
        b'S' => 6.93,
        b'P' => 8.36,
        b'T' => 6.82,
        b'V' => 7.44,
        b'E' => 7.7,
        _ => 7.5,
    };
    let c_term = match last {
        b'D' => 4.55,
        b'E' => 4.75,
        _ => 3.55,
    };
    let positive = |pk: f64| 1.0 / (10f64.powf(ph - pk) + 1.0);
    let negative = |pk: f64| -1.0 / (10f64.powf(pk - ph) + 1.0);
    letters
        .iter()
        .map(|aa| match aa {
            b'K' => positive(10.0),
            b'R' => positive(12.0),
            b'H' => positive(5.98),
            b'D' => negative(4.05),
            b'E' => negative(4.45),
            b'C' => negative(9.0),
            b'Y' => negative(10.0),
            _ => 0.0,
        })
        .sum::<f64>()
        + positive(n_term)
        + negative(c_term)
}

pub fn isoelectric_point(letters: &[u8]) -> f64 {
    let (mut low, mut high) = (0.0, 14.0);
    for _ in 0..60 {
        let middle = (low + high) / 2.0;
        if charge(letters, middle) > 0.0 { low = middle } else { high = middle }
    }
    (low + high) / 2.0
}

/// Kimura's 1980 split of a base change: within the purines or pyrimidines,
/// or across.
pub fn is_transition(a: u8, b: u8) -> bool {
    matches!((a.min(b), a.max(b)), (A, G) | (C, T))
}

/// Each codon that a coding sequence uses, its amino acid and its count.
pub fn codon_usage(seq: &Nuc, code: &Code) -> Vec<(String, u8, usize)> {
    let mut counts = [0usize; 64];
    for c in seq.codes().chunks_exact(3) {
        if let (Some(x), Some(y), Some(z)) =
            (super::seq::two_bit(c[0]), super::seq::two_bit(c[1]), super::seq::two_bit(c[2]))
        {
            counts[usize::from(x) << 4 | usize::from(y) << 2 | usize::from(z)] += 1;
        }
    }
    let base = |i: usize| 1u8 << (i & 3);
    (0..64)
        .filter(|i| counts[*i] > 0)
        .map(|i| {
            let amino = code.amino(base(i >> 4), base(i >> 2), base(i));
            (super::kmers::text(i as u64, 3), amino, counts[i])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::seq::dna;
    use super::*;

    const SALT: Salt = Salt { sodium: 50.0, magnesium: 0.0, dntp: 0.0 };

    fn close(a: f64, b: f64, within: f64) {
        assert!((a - b).abs() <= within, "{a} is not within {within} of {b}");
    }

    // Biopython 1.89, Bio.SeqUtils.MeltingTemp. The first is its docstring's
    // example.
    #[test]
    fn melting_temperatures_match_biopython() {
        let seq = dna("CGTTCCAAAGATGTGGGCATGAGCTTAC").unwrap();
        close(melting(&seq, &SALT, 25.0, 25.0).unwrap(), 60.32091949919129, 1e-9);
        let pcr = Salt { sodium: 50.0, magnesium: 1.5, dntp: 0.6 };
        close(melting(&seq, &pcr, 250.0, 0.0).unwrap(), 69.41536102502187, 1e-9);
        close(melting(&dna("GGGCCC").unwrap(), &SALT, 25.0, 25.0).unwrap(), 1.8124779145609864, 1e-9);
        close(wallace(&dna("ACGTTGCAATGCCGTA").unwrap()).unwrap(), 48.0, 0.0);
        close(melting_by_gc(&seq, &SALT).unwrap(), 62.29774940827231, 1e-9);
    }

    // Biopython 1.89, Bio.SeqUtils.molecular_weight and ProtParam, on the
    // FGF1 sequence of the ProtParam tutorial.
    #[test]
    fn masses_and_charge_match_biopython() {
        close(nucleotide_mass(&dna("AGC").unwrap(), false).unwrap(), 949.6095, 1e-6);
        close(nucleotide_mass(&dna("AGC").unwrap(), true).unwrap(), 997.6077, 1e-6);
        let fgf1 = b"MAEGEITTFTALTEKFNLPPGNYKKPKLLYCSNGGHFLRILPDGTVDGTRDRSDQHIQLQLSAESVGEVYIKSTETGQYLAMDTSGLLYGSQTPNEECLFLERLEENHYNTYTSKKHAEKNWFVGLKKNGSCKRGPRTHYGQKAILFLPLPV";
        close(protein_mass(fgf1).unwrap(), 17130.187, 1e-3);
        close(hydropathy(fgf1), -0.6151315789473685, 1e-12);
        close(isoelectric_point(fgf1), 7.7224523544311525, 1e-3);
        close(charge(fgf1, 7.0), 0.9258119875149688, 1e-12);
        assert!(protein_mass(b"MKX").is_err());
    }
}
