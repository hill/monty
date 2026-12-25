//! Every package that ships has to read, and to have a Rust half for each
//! native it declares.

use monty_std::{csv, http, robot, sqlite, sys, web};
use monty_syntax::ast::StmtKind;
use std::collections::BTreeSet;

#[test]
fn each_package_parses_and_its_natives_are_all_there() {
    for package in [&http::PACKAGE, &sqlite::PACKAGE, &csv::PACKAGE, &robot::PACKAGE, &sys::PACKAGE, &web::PACKAGE] {
        let tree = monty_syntax::parse(package.source).unwrap_or_else(|e| panic!("{}: {e}", package.name));
        let mut declared = BTreeSet::new();
        for stmt in &tree {
            let name = match &stmt.kind {
                StmtKind::NativeFn(sig) => {
                    declared.insert(sig.name.as_str());
                    &sig.name
                }
                StmtKind::NativeType { name } | StmtKind::Type { name, .. } => name,
                StmtKind::Fn(f) => &f.sig.name,
                _ => continue,
            };
            assert!(name.starts_with('_') || stmt.doc.is_some(), "{}.{name} has no doc", package.name);
        }
        let given: BTreeSet<_> = package.natives.iter().map(|(n, _)| *n).collect();
        assert_eq!(declared, given, "{}", package.name);
    }
}
