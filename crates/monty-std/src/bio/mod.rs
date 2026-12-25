//! Genomics: sequences and the files that hold them, alignment, intervals,
//! variants and expression.

mod align;
mod chemistry;
mod codes;
mod expression;
mod fasta;
mod intervals;
mod io;
mod kmers;
mod mapper;
mod msa;
mod native;
mod pileup;
mod popgen;
mod sam;
mod search;
mod seq;
mod tables;
#[cfg(test)]
mod throughput;
mod transcripts;
mod tree;

use monty_vm::native::Package;

pub static PACKAGE: Package =
    Package { name: "bio", source: include_str!("../../packages/bio.mt"), through: &[], natives: &native::NATIVES };

#[cfg(test)]
mod tests {
    use super::PACKAGE;
    use monty_syntax::ast::StmtKind;
    use std::collections::BTreeSet;

    #[test]
    fn every_native_has_both_halves() {
        let tree = monty_syntax::parse(PACKAGE.source).unwrap();
        let declared: BTreeSet<&str> = tree
            .iter()
            .filter_map(|s| match &s.kind {
                StmtKind::NativeFn(sig) => Some(sig.name.as_str()),
                _ => None,
            })
            .collect();
        let written: BTreeSet<&str> = PACKAGE.natives.iter().map(|n| n.0).collect();
        assert_eq!(declared.symmetric_difference(&written).collect::<Vec<_>>(), Vec::<&&str>::new());
        assert_eq!(written.len(), PACKAGE.natives.len());
    }
}
