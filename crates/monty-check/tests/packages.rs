//! Files that use each other, and package functions called as methods.

mod common;

use common::{check, check_with, errors, loader, render};
use monty_check::{Callee, Type};
use std::fs;
use std::path::PathBuf;

/// A folder of its own for one test, holding these files.
fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().expect("a file sits in a folder")).expect("the folder is made");
        fs::write(path, text).expect("the file is written");
    }
    dir
}

fn errors_in(dir: &std::path::Path, source: &str) -> Vec<String> {
    let (out, _) = check_with(loader(), Some(dir.join("main.mt")), source);
    out.diags.into_iter().map(|d| d.message).collect()
}

const MATHX: &str = "type Point = {x: num, y: num}\ntype Pair[T] = {a: T, b: T}\n\
    fn add(a: num, b: num) -> num { return a + b }\nfn head[T](xs: T[]) -> T { return xs[0] }\n\
    fn norm(p: Point) -> num { return p.x + p.y }\nfn swap[T](p: Pair[T]) -> Pair[T] { return {a: p.b, b: p.a} }\n\
    fn _hidden(x: num) -> num { return x }\nfn load(p: str) -> str { return read(p) }\n";

#[test]
fn values_and_types_come_through_the_namespace() {
    let dir = folder("namespace", &[("mathx.mt", MATHX)]);
    let good = "use \"./mathx\"\nlet a: num = mathx.head([7])\nlet b: str = mathx.head([\"x\"])\n\
        fn origin() -> mathx.Point { return {x: 0, y: 0} }\nlet p: mathx.Pair[num] = {a: 1, b: 2}\nmathx.add(a, 2)";
    assert_eq!(errors_in(&dir, good), Vec::<String>::new());
    let with = |line: &str| errors_in(&dir, &format!("use \"./mathx\"\n{line}"));
    assert_eq!(with("mathx._hidden(1)"), ["mathx has no '_hidden'"]);
    assert_eq!(with("mathx.nope()"), ["mathx has no 'nope'"]);
    assert_eq!(with("mathx.add = 1"), ["cannot assign into the module 'mathx'"]);
    assert_eq!(with("mathx.add(\"a\", 1)"), ["argument wants num, got str"]);
}

#[test]
fn a_package_function_is_a_method_of_the_types_it_declares() {
    let dir = folder("methods", &[("mathx.mt", MATHX)]);
    let source = "use \"./mathx\"\nlet p: mathx.Point = {x: 1, y: 2}\nlet q: mathx.Pair[num] = {a: 1, b: 2}\n\
        let n: num = p.norm()\nlet s: num = q.swap().a";
    let (out, _) = check_with(loader(), Some(dir.join("main.mt")), source);
    assert_eq!(render(&out), "");
    let key = out.uses["./mathx"].clone();
    let norm = Callee::Function { module: key, name: "norm".into() };
    assert!(out.calls.values().any(|c| *c == norm), "{:?}", out.calls);
    let with = |line: &str| errors_in(&dir, &format!("use \"./mathx\"\n{line}"));
    // Taking a num does not make a function a method of every num.
    assert_eq!(with("let n = 1\nn.add(2)"), ["num has no method 'add'"]);
    assert_eq!(with("let p: mathx.Point = {x: 1, y: 2}\np.norm(3)"), ["this function wants at most 0 arguments, got 1"]);
}

#[test]
fn a_native_type_has_the_functions_that_start_with_its_name() {
    let pairs = "native type Dna\nnative type RnaSeq\nnative fn dna() -> Dna\nnative fn rna() -> RnaSeq\n\
        native fn text(x: Dna) -> str\nnative fn rna_seq_text(x: RnaSeq) -> num\nnative fn rna_seq_only(x: RnaSeq) -> num\n";
    let dir = folder("partners", &[("seqs.mt", pairs)]);
    let with = |line: &str| errors_in(&dir, &format!("use \"./seqs\"\n{line}"));
    assert_eq!(with("let a: str = seqs.dna().text()\nlet b: num = seqs.rna().text() + seqs.rna().rna_seq_text()"), Vec::<String>::new());
    assert_eq!(with("seqs.dna().only()"), ["Dna has no method 'only'"]);
    assert_eq!(with("let a: str = seqs.rna().text()").len(), 1);
}

#[test]
fn a_function_of_one_instance_of_a_generic_type_is_a_method_of_it() {
    let picture = "type Picture[U] = {pixel: num[U]}\nfn scaled[U](p: Picture[num], pixel: num[U]) -> Picture[U] => {pixel: pixel}\n\
        fn blur[U](p: Picture[U], by: num[U]) -> Picture[U] => p\nlet raw: Picture[num] = {pixel: 1}\n\
        let fine = raw.scaled(0.5 as num[um])\n";
    assert_eq!(errors(&format!("{picture}fine.blur(2 as num[um])\nraw.blur(2)")), Vec::<String>::new());
    assert_eq!(errors(&format!("{picture}fine.blur(2)")), ["argument wants num[um], got num"]);
    assert_eq!(errors(&format!("{picture}fine.scaled(1)")), ["Picture[num[um]] has no method 'scaled'"]);
    assert_eq!(errors(&format!("{picture}let p: Picture[num] = fine")), [
        "let p wants Picture[num], got Picture[num[um]]"
    ]);
}

#[test]
fn a_file_has_methods_on_its_own_types() {
    let base = "type Db = {path: str}\nfn query(db: Db, sql: str) -> str[] { return [sql] }\nlet db: Db = {path: \"x\"}\n";
    let (out, _) = check(&format!("{base}db.query(\"a\")"));
    assert_eq!(render(&out), "");
    assert!(out.calls.values().any(|c| *c == Callee::Function { module: "".into(), name: "query".into() }));
    assert_eq!(errors(&format!("{base}db.query(1)")), ["argument wants str, got num"]);
}

#[test]
fn a_core_method_wins() {
    let source = "fn sort(xs: num[]) -> str { return \"\" }\nlet a: num[] = [2, 1].sort()";
    assert_eq!(errors(source), Vec::<String>::new());
}

#[test]
fn a_package_carries_what_it_reaches() {
    let dir = folder("reaches", &[("mathx.mt", MATHX)]);
    let source = "use \"./mathx\"\nfn f() needs {} { mathx.load(\"x\") }";
    assert_eq!(errors_in(&dir, source), ["f reaches Fs through mathx.load, and its needs does not list it"]);
}

#[test]
fn a_package_brings_its_services() {
    let bank = "service Rates default Flat { fn rate(code: str) -> num }\nlayer Flat: Rates { fn rate(code) => 1 }\n\
        service Vault { fn open() -> num }\nfn total(n: num) -> num { return n * Rates.rate(\"x\") }\n\
        fn all() -> num { return Vault.open() }\n";
    let dir = folder("bank", &[("bank.mt", bank)]);
    let with = |line: &str| errors_in(&dir, &format!("use \"./bank\"\n{line}"));
    assert_eq!(with("bank.total(3)"), Vec::<String>::new());
    assert_eq!(with("bank.all()"), ["nothing provides Vault, reached through bank.all"]);
    assert_eq!(with("layer V: bank.Vault { fn open() => 2 }\nprovide V { bank.all() }"), Vec::<String>::new());
}

#[test]
fn a_cycle_is_reported_once() {
    let dir = folder(
        "cycle",
        &[("a.mt", "use \"./b\"\nfn f() -> num { return 1 }"), ("b.mt", "use \"./a\"\nfn g() -> num { return 2 }")],
    );
    assert_eq!(errors_in(&dir, "use \"./a\""), ["import cycle: a.mt -> b.mt -> a.mt"]);
}

#[test]
fn a_broken_module_names_itself() {
    let dir = folder("broken", &[("bad.mt", "let x: num = \"s\"")]);
    assert_eq!(errors_in(&dir, "use \"./bad\""), ["bad.mt does not check: let x wants num, got str"]);
}

#[test]
fn an_entry_with_a_mistake_leaves_the_session_alone() {
    let mut checker = monty_check::Checker::new(None, loader());
    let mut enter = |source: &str| checker.check(&monty_derive::parse(source).expect("it parses")).diags.len();
    assert_eq!(enter("let x = 1\nfn f() -> num { return x }"), 0);
    assert_eq!(enter("let x = \"s\"\nlet y: num = x"), 1);
    assert_eq!(enter("let z: num = x + f()"), 0);
    assert_eq!(enter("y"), 1);
}

#[test]
fn a_session_finds_the_packages_it_names() {
    let mut checker = monty_check::Checker::new(None, loader());
    let tree = monty_derive::parse("sys.cwd()\nnothing_here").expect("it parses");
    assert_eq!(checker.autouse(&tree), ["sys"]);
}

/// The compiler has one number type, so no unit reaches it.
#[test]
fn a_finished_check_holds_no_units() {
    fn holds(t: &Type) -> bool {
        format!("{t:?}").contains("Quantity")
    }
    let source = "let x: num[m] = 2\nlet t: Table[{x: num[m]}] = Table([{x: 1}])\nlet y = 3 as num[s]\nt.x / y";
    let (out, checker) = check(source);
    assert_eq!(render(&out), "");
    assert!(!out.types.values().chain(out.targets.values()).chain(out.coercions.values()).any(|t| holds(t)));
    assert!(out.occs.iter().any(|o| holds(&o.ty)));
    assert_eq!(checker.pretty(&checker.type_of("x").expect("x is there")), "num[m]");
}

#[test]
fn a_local_package_that_wants_native_code_gives_way_to_the_shipped_one() {
    let dir = folder("native", &[("bank/bank.mt", "native fn cash() -> num\n"), ("mine.mt", "fn one() -> num => 1\n")]);
    let ships = || monty_check::Loader::new([("bank", "fn cash() -> str => \"shipped\"\n"), ("mine", "fn two() -> num => 2\n")]);
    let errors = |source: &str| {
        let (out, _) = check_with(ships(), Some(dir.join("main.mt")), source);
        out.diags.into_iter().map(|d| d.message).collect::<Vec<_>>()
    };
    assert_eq!(errors("use \"bank\"\nlet a: str = bank.cash()"), Vec::<String>::new());
    assert_eq!(errors("use \"mine\"\nlet a: num = mine.one()"), Vec::<String>::new());
}

#[test]
fn a_record_short_of_a_field_is_told_which() {
    let hints = |source: &str| {
        let (out, _) = check_with(loader(), None, source);
        out.diags.into_iter().map(|d| d.hint).collect::<Vec<_>>()
    };
    let node = "type Node = {value: num, next: Node?, tag: str = \"\"}\n";
    let want = [Some("it has no next: Node?".to_string())];
    assert_eq!(hints(&format!("{node}fn one() -> Node {{ return {{value: 1}} }}")), want);
    assert_eq!(hints(&format!("{node}let n: Node = {{value: 1}}")), want);
}
