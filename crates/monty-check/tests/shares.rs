//! A value a constraint has judged cannot change behind the constraint's back,
//! whatever it is handed to and whatever name it goes by there.

mod common;

use common::{check, check_with, errors};
use monty_check::Loader;

const S: &str = "type Short = num[] where len(it) < 3\nlet s = [1, 2] as Short\n";
const R: &str = "type R = {xs: num[], n: num where it == len(xs)}\nlet r = {xs: [1], n: 1} as R\n";
const P: &str = "type P = {x: num}\ntype Up = P[] where it[0].x > 0\nlet up = [{x: 1}] as Up\n";

#[track_caller]
fn passes(source: &str) {
    assert_eq!(errors(source), Vec::<String>::new(), "{source}");
}

/// The one mistake is that a constraint would be skipped, and it is on the
/// last line.
#[track_caller]
fn refused(source: &str) -> (String, String) {
    let (out, _) = check(source);
    assert_eq!(out.diags.len(), 1, "{source}\n{:?}", out.diags);
    let d = &out.diags[0];
    let skipped = ["nothing would check", "cannot change by itself", "would be one value"];
    assert!(skipped.iter().any(|s| d.message.contains(s)), "{source}\n{}", d.message);
    assert_eq!(d.line as usize, source.trim_end().lines().count(), "{source}\n{}", d.message);
    (d.message.clone(), d.hint.clone().unwrap_or_default())
}

#[test]
fn a_call_that_writes_a_plain_list_refuses_a_constrained_one() {
    let (message, hint) = refused(&format!("{S}fn grow(xs: num[]) {{ xs.push(1) }}\ngrow(s)"));
    assert_eq!(message, "grow can change s, and nothing would check Short again");
    assert_eq!(hint, "copy it, s[:]");
    refused(&format!("{S}fn grow(xs: num[]) {{ xs.push(1) }}\ngrow(xs: s)"));
    refused(&format!("{S}fn a(xs: num[]) {{ b(xs) }}\nfn b(xs: num[]) {{ xs.push(1) }}\na(s)"));
    refused(&format!("{S}fn grow(xs: num[]) {{ let ys = xs\n ys.push(1) }}\ngrow(s)"));
    refused(&format!("{S}fn grow(n: num, xs: num[] = []) {{ if n > 0 {{ [1].map(fn(i) {{ xs.push(i) }}) }} }}\ngrow(1, s)"));
    refused(&format!("{S}fn grow(xss: num[][]) {{ for xs in xss {{ xs.push(1) }} }}\ngrow([s])"));
    refused(&format!("{S}let grow = fn(xs: num[]) {{ xs.push(1) }}\ngrow(s)"));
    refused(&format!("{S}let grow = fn(xs: num[]) {{ xs.push(1) }}\nlet other = grow\nother(s)"));
    refused(&format!("{S}fn grow[T](xs: T[]) {{ xs.push(xs[0]) }}\ngrow(s)"));
    refused(&format!("{S}fn grow(r: {{xs: num[]}}) {{ r.xs.push(1) }}\ngrow({{xs: s}})"));
}

#[test]
fn a_call_that_reads_takes_a_constrained_list() {
    passes(&format!("{S}fn total(xs: num[]) -> num {{ let t = 0\n for x in xs {{ t = t + x }}\n return t }}\ntotal(s)"));
    passes(&format!("{S}fn grow(xs: num[]) {{ xs.push(1) }}\ngrow(s[:])\ngrow([1])\ngrow([...[1]].map(fn(x) => x))").replace("[...[1]]", "s"));
    passes(&format!("{S}fn more(xs: num[]) -> num[] {{ let ys = xs[:]\n ys.push(1)\n return ys }}\nlet m = more(s)"));
    passes(&format!("{S}fn top(xs: num[]) -> num => xs.sort()[0]\ntop(s)"));
    passes(&format!("{S}fn first[T](xs: T[]) -> T => xs[0]\nfirst(s)"));
    passes(&format!("{S}fn wide(xs: num[]) -> Table[{{x: num}}] => Table({{x: xs}})\nwide(s)"));
    passes(&format!("{S}fn n(xs: num[]) -> num => len(xs)\nfn m(t: Short) -> num => n(t)\nm(s)"));
    passes(&format!("{S}fn add(xs: num[], out: num[]) {{ out.push(xs[0]) }}\nlet out = [0]\nadd(s, out)"));
    // A rule about the length alone survives a new item in an old place.
    passes(&format!("{S}fn zero(xs: num[]) {{ xs[0] = 0 }}\nzero(s)"));
    refused("let up = [1] as (num[] where it[0] > 0)\nfn zero(xs: num[]) { xs[0] = 0 }\nzero(up)");
}

#[test]
fn a_function_that_keeps_or_gives_back_a_list_refuses_too() {
    let (message, _) = refused(&format!("{S}fn same(xs: num[]) -> num[] => xs\nsame(s)"));
    assert_eq!(message, "same can keep s, and nothing would check Short again");
    refused(&format!("{S}let held: num[][] = []\nfn hold(xs: num[]) {{ held.push(xs) }}\nhold(s)"));
    refused(&format!("{S}type H = {{xs: num[]}}\nlet h: H = {{xs: []}}\nfn hold(xs: num[]) {{ h.xs = xs }}\nhold(s)"));
    refused(&format!("{S}fn hold(xs: num[]) -> fn() -> nil => fn() {{ xs.push(1) }}\nhold(s)"));
    refused(&format!("{S}fn hold(xs: num[]) -> Stream[num[]] {{ yield xs }}\nhold(s)"));
}

#[test]
fn a_record_or_list_written_around_a_judged_list_still_holds_it() {
    let held = format!("{S}let h: {{xs: num[]}} = {{xs: s}}\n");
    passes(&format!("{held}print(len(h.xs))"));
    refused(&format!("{held}h.xs.push(1)"));
    refused(&format!("{held}let ys = h.xs\nys.push(1)"));
    refused(&format!("{S}let all: num[][] = [s]\nall[0].push(1)"));
}

#[test]
fn a_function_value_nobody_can_see_into_refuses() {
    refused(&format!("{S}let held = [fn(xs: num[]) {{ }}]\nheld[0](s)"));
    refused(&format!("{S}let held = {{go: fn(xs: num[]) {{ }}}}\nheld.go(s)"));
    refused(&format!("{S}fn go(f: fn(num[]) -> nil, xs: num[]) {{ f(xs) }}\ngo(fn(xs) {{ }}, s)"));
    refused(&format!("{S}fn go(f: fn(num[]) -> nil) {{\n f(s) }}").replace("{\n f(s) }", "{ f(s) }"));
    passes(&format!("{S}fn go(f: fn(num[]) -> nil) {{ f(s[:]) }}"));
}

#[test]
fn a_function_handed_judged_values_has_to_respect_them() {
    refused(&format!("{S}fn grow(xs: num[]) {{ xs.push(1) }}\n[s].map(grow)"));
    passes(&format!("{S}fn n(xs: num[]) -> num => len(xs)\n[s].map(n)"));
    refused(&format!("{S}fn go(f: fn(Short) -> nil) {{ f(s) }}\ngo(fn(xs: num[]) {{ xs.push(1) }})"));
    passes(&format!("{S}fn go(f: fn(Short) -> nil) {{ f(s) }}\ngo(fn(xs) {{ print(len(xs)) }})"));
    refused(&format!("{S}fn mk() -> Short => s\nfn go(f: fn() -> num[]) {{ f().push(1) }}\ngo(mk)"));
    refused(&format!("{S}fn mk() -> Short => s\nmk().push(1)"));
}

#[test]
fn a_field_judged_by_the_one_beside_it_is_followed_too() {
    let (message, hint) = refused(&format!("{R}fn grow(xs: num[]) {{ xs.push(1) }}\ngrow(r.xs)"));
    assert_eq!(message, "grow can change r.xs, and nothing would check that n is num where it == len(xs) again");
    assert_eq!(hint, "copy it, r.xs[:]");
    refused(&format!("{R}let {{xs}} = r\nxs.push(1)"));
    refused(&format!("{R}match r {{ {{xs}} => xs.push(1) }}"));
    refused(&format!("{R}let q = {{...r, n: 5}}\nq.xs.push(1)"));
    refused(&format!("{R}fn grow(p: {{xs: num[]}}) {{ p.xs.push(1) }}\ngrow(r)"));
    refused(&format!("{R}fn own(p: R) -> num[] => p.xs"));
    passes(&format!("{R}let q = {{...r, n: 5}}\nprint(q.xs, r.xs.map(fn(x) => x + 1))"));
    passes(&format!("{R}fn n(p: {{xs: num[]}}) -> num => len(p.xs)\nn(r)"));
    refused("type M = {m: Map[str, num], n: num where len(m) == it}\nlet r = {m: Map(), n: 0} as M\nr.m[\"b\"] = 2");
}

#[test]
fn a_row_out_of_a_judged_list_is_still_part_of_it() {
    refused(&format!("{P}let row = up[0]\nrow.x = -1"));
    refused(&format!("{P}for row in up {{ row.x = -1 }}"));
    let (_, hint) = refused(&format!("{P}up.map(fn(row) {{ row.x = -1 }})"));
    assert_eq!(hint, "copy the rows as well, up.map(fn(x) => {...x})");
    refused(&format!("{P}fn zero(rows: P[]) {{ for r in rows {{ r.x = 0 }} }}\nzero(up)"));
    refused(&format!("{P}fn zero(rows: P[]) {{ for r in rows {{ r.x = 0 }} }}\nzero(up[:])"));
    refused(&format!("{P}fn zero(p: P) {{ p.x = 0 }}\nzero(up[0])"));
    passes(&format!("{P}fn zero(rows: P[]) {{ for r in rows {{ r.x = 0 }} }}\nzero(up.map(fn(x) => {{...x}}))"));
    passes(&format!("{P}for row in up {{ print(row.x) }}\nlet top = up.filter(fn(r) => r.x > 1)\ntop.push({{x: 2}})"));
    // The length does not change with a row.
    passes("type P = {x: num}\nlet up = [{x: 1}] as (P[] where len(it) > 0)\nlet row = up[0]\nrow.x = -1");
}

#[test]
fn layers_and_operations_may_keep_what_they_are_given() {
    let log = "service Log { fn put(xs: num[]) -> nil }\n";
    refused(&format!("{S}{log}fn go() {{ Log.put(s) }}"));
    passes(&format!("{S}{log}fn go() {{ Log.put(s[:]) }}"));
    refused(&format!("{S}{log}layer Held(ys: num[]): Log {{ fn put(xs: num[]) {{ ys.push(1) }} }}\nlet l = Held(s)"));
    passes(&format!("{S}{log}layer Held(ys: num[]): Log {{ fn put(xs: num[]) {{ print(len(ys)) }} }}\nlet l = Held(s)"));
}

#[test]
fn what_a_module_does_is_known_where_it_is_used() {
    let shop = "fn grow(xs: num[]) { _in(xs) }\nfn _in(xs: num[]) { xs.push(1) }\nfn n(xs: num[]) -> num => len(xs)\ntype B = {xs: num[]}\nfn fill(b: B) { b.xs.push(1) }";
    let source = |line: &str| format!("use \"shop\"\n{S}{line}");
    let said = |line: &str| check_with(Loader::new([("shop", shop)]), None, &source(line)).0.diags;
    assert_eq!(said("shop.grow(s)").len(), 1);
    assert_eq!(said("let g = shop.grow\ng(s)").len(), 1);
    assert_eq!(said("let b = {xs: s}\nshop.fill({xs: s})").len(), 1);
    assert!(said("shop.n(s)\nshop.grow(s[:])").is_empty());
}

const SPAN: &str = "type Span = {lo: num, hi: num where it > lo, name: str}\nlet s = {lo: 1, hi: 3, name: \"a\"} as Span\ntype Plain = {lo: num, hi: num, name: str}\n";
const BOX: &str = "type Small = num[] where len(it) < 3\ntype Box = {xs: Small, log: str[]}\nlet b = {xs: [1], log: []} as Box\ntype Open = {xs: num[], log: str[]}\n";

#[test]
fn a_function_that_reads_takes_a_record_with_a_rule() {
    passes(&format!("{SPAN}fn width(r: {{lo: num, hi: num}}) -> num => r.hi - r.lo\nlet w: num = width(s) + width(r: s)"));
    passes(&format!("{SPAN}fn width({{lo, hi}}: {{lo: num, hi: num}}) -> num => hi - lo\nwidth(s)"));
    passes(&format!("{BOX}fn total(r: {{xs: num[]}}) -> num => r.xs.sum()\ntotal(b)"));
    passes("fn half(r: {n: num}) -> num => r.n / 2\nlet r = {n: 2} as {n: num where it > 0}\nhalf(r)");
    // The rule says nothing about the name or the log.
    passes(&format!("{SPAN}fn call(r: Plain) {{ r.name = \"b\" }}\ncall(s)"));
    passes(&format!("{SPAN}fn a(r: Plain) {{ b(r) }}\nfn b(r: Plain) {{ r.name = \"b\" }}\na(s)"));
    passes(&format!("{BOX}fn note(r: Open) {{ r.log.push(\"x\") }}\nnote(b)"));
    passes(&format!("{SPAN}fn wide(rs: Plain[]) -> num => rs.map(fn(r) => r.hi - r.lo).sum()\nwide([s])\nlet all: Span[] = [s]\nwide(all)"));
    passes(&format!("{SPAN}fn width(r: Plain) -> num => r.hi - r.lo\nlet all: Span[] = [s]\nall.map(width)\ns.width()"));
    passes(&format!("{SPAN}fn deep(o: {{at: Plain}}) -> num => o.at.hi\nlet o: {{at: Span}} = {{at: s}}\ndeep(o)\ndeep({{at: s}})"));
}

#[test]
fn a_function_that_writes_what_a_rule_reads_refuses_the_record() {
    let (message, hint) = refused(&format!("{SPAN}fn move(r: Plain) {{ r.lo = 9 }}\nmove(s)"));
    assert_eq!(message, "move can change s, and nothing would check that hi is num where it > lo again");
    assert_eq!(hint, "copy it, {...s}");
    passes(&format!("{SPAN}fn move(r: Plain) {{ r.lo = 9 }}\nmove({{...s}})"));
    refused(&format!("{SPAN}fn move(r: Plain) {{ r.hi = 0 }}\nmove(s)"));
    refused(&format!("{SPAN}fn a(r: Plain) {{ b(r) }}\nfn b(r: Plain) {{ r.lo = 9 }}\na(s)"));
    refused(&format!("{SPAN}fn a(r: Plain) {{ let q = r\n q.lo = 9 }}\na(s)"));
    refused(&format!("{SPAN}fn same(r: Plain) -> Plain => r\nsame(s)"));
    refused(&format!("{SPAN}let held: Plain[] = []\nfn hold(r: Plain) {{ held.push(r) }}\nhold(s)"));
    refused(&format!("{SPAN}fn move(r: Plain) {{ r.lo = 9 }}\ns.move()"));
    refused(&format!("{SPAN}fn move(rs: Plain[]) {{ for r in rs {{ r.lo = 9 }} }}\nmove([s])"));
    refused(&format!("{SPAN}fn more(rs: Plain[]) {{ rs.push({{lo: 2, hi: 1, name: \"\"}}) }}\nlet all: Span[] = [s]\nmore(all)"));
    refused(&format!("{SPAN}fn move(r: Plain) {{ r.lo = 9 }}\nlet all: Span[] = [s]\nall.map(move)"));
    refused(&format!("{SPAN}fn deep(o: {{at: Plain}}) {{ o.at.lo = 9 }}\ndeep({{at: s}})"));
    refused(&format!("{SPAN}let held = [fn(r: Plain) {{ }}]\nheld[0](s)"));
    refused("fn zero(r: {n: num}) { r.n = 0 }\nlet r = {n: 2} as {n: num where it > 0}\nzero(r)");
    let grow = format!("{BOX}fn grow(r: Open) {{ r.xs.push(1) }}\n");
    let (_, hint) = refused(&format!("{grow}grow(b)"));
    assert_eq!(hint, "copy it, {...b, xs: b.xs[:]}");
    passes(&format!("{grow}grow({{...b, xs: b.xs[:]}})"));
}

#[test]
fn a_plain_name_or_field_still_refuses_a_record_with_a_rule() {
    for line in ["let p: Plain = s", "let all: Plain[] = []\nall.push(s)", "let t: Table[Plain] = Table()\nlet u: Span[] = [s]\nlet v: Plain[] = u"] {
        assert!(!errors(&format!("{SPAN}{line}")).is_empty(), "{line}");
    }
    assert!(!errors(&format!("{SPAN}fn f() -> Plain => s")).is_empty());
    // A choice is no rule, so a wider one is a different type as before.
    assert!(!errors("fn f(r: {a: str}) { }\nlet r = {a: \"x\"} as {a: \"x\" or \"y\"}\nf(r)").is_empty());
}

#[test]
fn a_module_says_which_fields_it_writes() {
    let shop = "type P = {lo: num, hi: num, name: str}\nfn call(p: P) { p.name = \"b\" }\nfn move(p: P) { p.lo = 9 }";
    let said = |line: &str| check_with(Loader::new([("shop", shop)]), None, &format!("use \"shop\"\n{SPAN}{line}")).0.diags;
    assert!(said("shop.call(s)").is_empty(), "{:?}", said("shop.call(s)"));
    assert_eq!(said("shop.move(s)").len(), 1);
}
