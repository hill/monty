//! What a recording holds, and what it leaves to a call.

use monty_vm::Program;

fn run(source: &str) -> String {
    let mut p = Program::new(None, monty_std::PACKAGES);
    p.machine().seed(4);
    match p.captured(|p| p.run(source)) {
        (Ok(Some(v)), _) => p.present(&v),
        (Ok(None), said) => said,
        (Err(stop), _) => stop.to_string(),
    }
}

/// `body` as a function of p, with its slopes at x = 2 and y = 3, and how many
/// times it was called.
fn slopes(body: &str) -> String {
    run(&format!(
        "use \"solve\"\nuse \"math\"\nlet seen: num[] = []\nlet total = 0
let g = solve.gradient(fn(p: {{x: num, y: num}}) -> num {{\n{body}\n}}, {{x: 2, y: 3}})
(round(g[\"x\"], 4), round(g[\"y\"], 4), len(seen), total > 1)"
    ))
}

#[test]
fn arithmetic_loops_and_containers_of_its_own_are_recorded() {
    let body = "let out: num[] = []
for i in range(3) { out.push(p.x * i) }
let r = {a: out.sum(), b: p.y}
r.b = r.b * 2
return r.a * r.b + max(p.x, p.y) + abs(-p.y)";
    // 3xy * 2 + y + y
    assert_eq!(slopes(body), "(18, 14, 0, false)");
}

#[test]
fn a_branch_goes_the_way_its_numbers_go() {
    assert_eq!(slopes("if p.x > 1 { return p.x * p.y } else { return p.y }"), "(3, 2, 0, false)");
    let both = "use \"solve\"
let f = fn(p: {x: num}) => if p.x < 1 { (p.x - 3) * (p.x - 3) } else { 4 + (p.x - 1.5) * (p.x - 1.5) }
solve.minimise(f, {x: 5}).value";
    assert_eq!(run(both), "4");
}

#[test]
fn an_effect_sends_every_call_through_the_program() {
    // A recording that is thrown away must leave the list as the calls do.
    let counted = slopes("seen.push(1)\nreturn p.x * p.y");
    assert!(counted.starts_with("(3, 2, ") && !counted.starts_with("(3, 2, 0"), "{counted}");
    assert_eq!(slopes("total = total + 1\nreturn p.x * p.y"), "(3, 2, 0, true)");
}

#[test]
fn an_error_is_the_function_s_own() {
    let got = slopes("return math.log(p.x - 5)");
    assert!(got.contains("log(-3) is undefined"), "{got}");
    let got = slopes("return [1, 2][5] * p.x");
    assert!(got.contains('5') && !got.contains("tape"), "{got}");
}

#[test]
fn a_record_of_guesses_is_one_guess() {
    let source = "type P = {a: num, b: num[]}
let d: Dist[P] = {a: gauss(10, 1), b: [gauss(0, 1), 4]}
let twice = d.map(fn(p) => p.a * 2)
(sd(d.a - d.a), sd(twice - d.a * 2), mean(d.b[1]))";
    assert_eq!(run(source), "(0, 0, 4)");
    let wrong = "type P = {a: num, b: num}\nlet d: Dist[P] = {a: gauss(10, 1), b: \"x\"}";
    assert!(run(wrong).starts_with("error (line 2"), "{}", run(wrong));
}

#[test]
fn a_seed_gives_the_same_posterior_again() {
    let source = "use \"infer\"\ntype P = {mu: num, s: num}
let d: Dist[P] = {mu: gauss(0, 5), s: infer.half_normal(3)}
let y = [1, 2, 4, 3]
let f = infer.posterior(d, fn(p: P) => y.map(fn(v) => gauss(p.mu, p.s)), y, chains: 6)
(f.summary[0].mean, f.summary[1].sd, mean(infer.trusted(f).mu))";
    let first = run(source);
    assert!(first.starts_with('('), "{first}");
    for _ in 0..3 {
        assert_eq!(run(source), first);
    }
}

#[test]
fn the_functions_of_math_have_the_slopes_they_should() {
    // The other way prints, which leaves only differences between calls.
    for (name, at) in [
        ("sinh", 0.7), ("cosh", 0.7), ("tanh", 0.7), ("asinh", 0.7), ("acosh", 1.7), ("atanh", 0.7), ("erfinv", 0.4),
        ("lgamma", 2.5), ("asin", 0.4), ("atan", 0.4), ("log1p", 0.4), ("tan", 0.4), ("cbrt", 0.4), ("hypot", 0.4),
        ("log2", 0.4), ("log10", 0.4), ("radians", 0.4), ("degrees", 0.4),
    ] {
        let call = if name == "hypot" { "math.hypot(p.x, 2 * p.x)".into() } else { format!("math.{name}(p.x)") };
        let source = format!(
            "use \"solve\"\nuse \"math\"\nlet n = [0]
let exact = solve.gradient(fn(p: {{x: num}}) => {call}, {{x: {at}}})[\"x\"]
let rough = solve.gradient(fn(p: {{x: num}}) -> num {{\n n[0] = n[0] + 1\n return {call}\n}}, {{x: {at}}})[\"x\"]
exact near rough within 1e-6 and exact != 0 and n[0] > 1"
        );
        assert_eq!(run(&source), "true", "{name}");
    }
}

#[test]
fn averages_and_totals_are_recorded() {
    assert_eq!(slopes("return mean([p.x, p.y, 1]) * 3 + [p.x, p.y].mean() + [p.y, 2].sum()"), "(1.5, 2.5, 0, false)");
}
