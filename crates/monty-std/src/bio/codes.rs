//! The genetic codes NCBI numbers, amino acids in its TCAG codon order.

use super::seq::{A, C, G, T};
use std::sync::OnceLock;

pub struct Code {
    pub id: u32,
    pub name: &'static str,
    aminos: &'static [u8; 64],
    starts: &'static [u8; 64],
    /// The amino acid of every codon of base sets, worked out on first use.
    table: OnceLock<Box<[u8; 4096]>>,
}

const fn entry(id: u32, name: &'static str, aminos: &'static [u8; 64], starts: &'static [u8; 64]) -> Code {
    Code { id, name, aminos, starts, table: OnceLock::new() }
}

const ORDER: [u8; 4] = [T, C, A, G];

/// The codons a triple of base sets may be, as indices into the NCBI strings.
fn readings(a: u8, b: u8, c: u8) -> impl Iterator<Item = usize> {
    (0..64).filter(move |i| a & ORDER[i >> 4] != 0 && b & ORDER[i >> 2 & 3] != 0 && c & ORDER[i & 3] != 0)
}

impl Code {
    pub fn amino(&self, a: u8, b: u8, c: u8) -> u8 {
        let table = self.table.get_or_init(|| {
            let mut out = Box::new([b'X'; 4096]);
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = self.consensus((i >> 8) as u8, (i >> 4 & 15) as u8, (i & 15) as u8);
            }
            out
        });
        table[usize::from(a) << 8 | usize::from(b) << 4 | usize::from(c)]
    }

    /// One letter when every reading of an ambiguous codon agrees, and the
    /// IUPAC letter for a pair that has one.
    fn consensus(&self, a: u8, b: u8, c: u8) -> u8 {
        let mut seen: Vec<u8> = readings(a, b, c).map(|i| self.aminos[i]).collect();
        seen.sort_unstable();
        seen.dedup();
        match seen.as_slice() {
            [one] => *one,
            b"DN" => b'B',
            b"EQ" => b'Z',
            b"IL" => b'J',
            _ => b'X',
        }
    }

    /// Whether every reading of a codon starts a protein under this code.
    pub fn is_start(&self, codon: &[u8]) -> bool {
        let mut any = false;
        readings(codon[0], codon[1], codon[2]).all(|i| {
            any = true;
            self.starts[i] == b'M'
        }) && any
    }
}

/// The code with an NCBI number.
pub fn code(id: u32) -> Option<&'static Code> {
    CODES.iter().find(|c| c.id == id)
}

pub static CODES: [Code; 27] = [
    entry(1, "Standard",
        b"FFLLSSSSYY**CC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"---M---------------M---------------M----------------------------"),
    entry(2, "Vertebrate Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIMMTTTTNNKKSS**VVVVAAAADDEEGGGG",
        b"--------------------------------MMMM---------------M------------"),
    entry(3, "Yeast Mitochondrial",
        b"FFLLSSSSYY**CCWWTTTTPPPPHHQQRRRRIIMMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"----------------------------------MM---------------M------------"),
    entry(4, "Mold Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"--MM---------------M------------MMMM---------------M------------"),
    entry(5, "Invertebrate Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIMMTTTTNNKKSSSSVVVVAAAADDEEGGGG",
        b"---M----------------------------MMMM---------------M------------"),
    entry(6, "Ciliate Nuclear",
        b"FFLLSSSSYYQQCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(9, "Echinoderm Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIIMTTTTNNNKSSSSVVVVAAAADDEEGGGG",
        b"-----------------------------------M---------------M------------"),
    entry(10, "Euplotid Nuclear",
        b"FFLLSSSSYY**CCCWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(11, "Bacterial",
        b"FFLLSSSSYY**CC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"---M---------------M------------MMMM---------------M------------"),
    entry(12, "Alternative Yeast Nuclear",
        b"FFLLSSSSYY**CC*WLLLSPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-------------------M---------------M----------------------------"),
    entry(13, "Ascidian Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIMMTTTTNNKKSSGGVVVVAAAADDEEGGGG",
        b"---M------------------------------MM---------------M------------"),
    entry(14, "Alternative Flatworm Mitochondrial",
        b"FFLLSSSSYYY*CCWWLLLLPPPPHHQQRRRRIIIMTTTTNNNKSSSSVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(15, "Blepharisma Macronuclear",
        b"FFLLSSSSYY*QCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(16, "Chlorophycean Mitochondrial",
        b"FFLLSSSSYY*LCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(21, "Trematode Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIMMTTTTNNNKSSSSVVVVAAAADDEEGGGG",
        b"-----------------------------------M---------------M------------"),
    entry(22, "Scenedesmus obliquus Mitochondrial",
        b"FFLLSS*SYY*LCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(23, "Thraustochytrium Mitochondrial",
        b"FF*LSSSSYY**CC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"--------------------------------M--M---------------M------------"),
    entry(24, "Pterobranchia Mitochondrial",
        b"FFLLSSSSYY**CCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSSKVVVVAAAADDEEGGGG",
        b"---M---------------M---------------M---------------M------------"),
    entry(25, "Candidate Division SR1",
        b"FFLLSSSSYY**CCGWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"---M-------------------------------M---------------M------------"),
    entry(26, "Pachysolen tannophilus Nuclear",
        b"FFLLSSSSYY**CC*WLLLAPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-------------------M---------------M----------------------------"),
    entry(27, "Karyorelict Nuclear",
        b"FFLLSSSSYYQQCCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(28, "Condylostoma Nuclear",
        b"FFLLSSSSYYQQCCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(29, "Mesodinium Nuclear",
        b"FFLLSSSSYYYYCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(30, "Peritrich Nuclear",
        b"FFLLSSSSYYEECC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(31, "Blastocrithidia Nuclear",
        b"FFLLSSSSYYEECCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"-----------------------------------M----------------------------"),
    entry(32, "Balanophoraceae Plastid",
        b"FFLLSSSSYY*WCC*WLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSRRVVVVAAAADDEEGGGG",
        b"---M---------------M------------MMMM---------------M------------"),
    entry(33, "Cephalodiscidae Mitochondrial",
        b"FFLLSSSSYYY*CCWWLLLLPPPPHHQQRRRRIIIMTTTTNNKKSSSKVVVVAAAADDEEGGGG",
        b"---M---------------M---------------M---------------M------------"),
];
