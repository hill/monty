//! Random programs, each formatted and read back.
//!
//! `MONTY_FUZZ=200000 cargo test -p monty-syntax --test fuzz` runs longer, and
//! `MONTY_FUZZ_SEED` starts somewhere else.

use monty_syntax::format_source;
use monty_syntax::lexer::scan;
use std::fmt::Write;

mod shape;
use shape::shape;

struct Gen {
    state: u64,
    out: String,
    /// Statements that belong at the top level are left out below it.
    depth: u32,
    loops: u32,
    /// Open interpolations, where a remark would swallow the closing brace.
    templates: u32,
}

const NAMES: &[&str] = &[
    "a", "b", "xs", "to", "near", "within", "where", "provide", "service", "layer", "needs", "before",
    "after", "fails", "default", "e1", "s", "日本", "_", "num",
];
const TYPES: &[&str] = &["num", "str", "bool", "dur", "T", "pkg.T", "Json"];
const BINARY: &[&str] = &[
    "+", "-", "*", "/", "%", "**", "==", "!=", "<", "<=", ">", ">=", "and", "or", "in", "~", "@", "to",
    "??", "|", "&", "^", "<<", ">>", "near",
];

impl Gen {
    fn new(seed: u64) -> Self {
        Gen { state: seed, out: String::new(), depth: 0, loops: 0, templates: 0 }
    }

    fn below(&mut self, n: usize) -> usize {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick(&mut self, from: &[&'static str]) -> &'static str {
        from[self.below(from.len())]
    }

    fn put(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn name(&mut self) {
        let wide = self.one_in(3);
        let name = self.pick(if wide { NAMES } else { &NAMES[..3] });
        self.put(name);
    }

    /// Space where a line may break, sometimes with a remark.
    fn gap(&mut self) {
        match self.below(12) {
            0 => self.put("\n"),
            1 if self.templates == 0 => {
                let note = self.pick(&["# note\n", "# { \"\n", "## twice\n", "# %%\n", "#\n"]);
                // A leading ## is a doc comment, which only a declaration takes.
                let lead = if note.starts_with("##") || note.contains("%%") { " 0 " } else { "" };
                if lead.is_empty() {
                    self.put(note);
                }
            }
            _ => {}
        }
    }

    fn items(&mut self, most: usize, mut item: impl FnMut(&mut Self, usize)) {
        let n = self.below(most + 1);
        for i in 0..n {
            self.gap();
            item(self, i);
            if i + 1 < n {
                self.put(",");
                if self.one_in(8) && self.templates == 0 {
                    self.put(" ## beside\n");
                }
                self.put(" ");
            }
        }
        if n > 0 && self.one_in(5) {
            self.put(",");
        }
        self.gap();
    }

    fn expr(&mut self, fuel: u32) {
        if fuel == 0 {
            return self.atom();
        }
        let f = fuel - 1;
        match self.below(30) {
            0..=3 => self.atom(),
            4..=10 => {
                self.expr(f);
                let op = self.pick(BINARY);
                let _ = write!(self.out, " {op} ");
                self.expr(f);
                if op == "near" && self.one_in(2) {
                    self.put(" within ");
                    self.expr(f);
                }
            }
            11..=14 => {
                self.put("(");
                self.expr(f);
                self.put(")");
            }
            15 | 16 => {
                let op = self.pick(&["-", "not ", "~", "- -"]);
                self.put(op);
                self.expr(f);
            }
            17 => {
                self.expr(f);
                let dot = self.pick(&[".", "?."]);
                self.put(dot);
                let name = self.pick(&["f", "type", "to", "x"]);
                self.put(name);
                if self.one_in(2) {
                    self.args(f);
                }
            }
            18 => {
                self.expr(f);
                self.args(f);
            }
            19 => {
                self.expr(f);
                self.put("[");
                match self.below(4) {
                    0 => self.expr(f),
                    1 => {
                        self.expr(f);
                        self.put(":");
                    }
                    2 => {
                        self.put(":");
                        self.expr(f);
                        self.put(", ");
                        self.expr(f);
                    }
                    _ => self.put(":"),
                }
                self.put("]");
            }
            20 => {
                self.expr(f);
                if self.one_in(3) {
                    self.put(" # step\n");
                }
                self.put(" |> ");
                let target = self.pick(&["f", "f.g", "f.type.g"]);
                self.put(target);
                if self.one_in(2) {
                    self.args(f);
                }
            }
            21 | 22 => {
                self.expr(f);
                let cast = self.pick(&[" as ", " as? "]);
                self.put(cast);
                self.ty(f);
            }
            23 => {
                self.put("if ");
                self.expr(f);
                self.put(" { ");
                self.expr(f);
                self.put(" } else ");
                if self.one_in(3) {
                    self.put("if a { b } else { xs }");
                } else {
                    self.put("{ ");
                    self.expr(f);
                    self.put(" }");
                }
            }
            24 => self.matching(f),
            25 => {
                self.put("provide a");
                if self.one_in(2) {
                    self.args(f);
                }
                self.put(" ");
                self.block(f);
            }
            26 | 27 => {
                self.put("fn(");
                self.params(f);
                self.put(")");
                if self.one_in(3) {
                    self.put(" -> ");
                    self.ty(f);
                }
                if self.one_in(2) {
                    self.put(" => ");
                    self.expr(f);
                } else {
                    self.put(" ");
                    let loops = std::mem::take(&mut self.loops);
                    self.block(f);
                    self.loops = loops;
                }
            }
            28 => {
                self.put("\"x");
                for _ in 0..=self.below(2) {
                    self.put("${");
                    self.templates += 1;
                    self.expr(f);
                    self.templates -= 1;
                    let text = self.pick(&["}", "} $", "}\n", "} \\\" \\${"]);
                    self.put(text);
                }
                self.put("\"");
            }
            _ => self.group(f),
        }
    }

    fn group(&mut self, f: u32) {
        match self.below(4) {
            0 | 1 => {
                self.put("[");
                self.items(4, |g, _| g.expr(f));
                self.put("]");
            }
            2 => {
                self.put("({");
                self.items(3, |g, _| match g.below(6) {
                    0 => {
                        g.put("...");
                        g.expr(f);
                    }
                    n => {
                        let key = ["a: ", "type: ", "\"odd key\": ", "to: ", "b: "][n - 1];
                        g.put(key);
                        g.expr(f);
                    }
                });
                self.put("})");
            }
            _ => {
                self.put("(");
                self.expr(f);
                self.put(",");
                if self.one_in(2) {
                    self.put(" ");
                    self.expr(f);
                }
                self.put(")");
            }
        }
    }

    fn atom(&mut self) {
        match self.below(14) {
            0..=5 => self.name(),
            6 => {
                let n = self.pick(&["1", "0.5", ".5", "1_000", "1e-6", "2E3", "1e999", "10", "3s", "0.25s"]);
                self.put(n);
            }
            7 => {
                let s = self.pick(&["\"\"", "\"a\"", "\"a\nb\"", "\"\"\"\n  {\"a\": \\d}\n  \"\"\"", "\"\"\"$\"{\"\"\"\"", "\"\\n\\t\\\\\"", "\"$\"", "\"\\u0007\\0\"", "\"# {\""]);
                self.put(s);
            }
            8 => self.put("true"),
            9 => self.put("missing"),
            10 => self.put("?"),
            11 => self.put("[]"),
            12 => self.put("({})"),
            _ => self.put("3"),
        }
    }

    fn args(&mut self, f: u32) {
        self.put("(");
        let from = self.below(4);
        self.items(3, |g, i| {
            if i >= from {
                let label = g.pick(&["a: ", "type: ", "to: "]);
                g.put(label);
            }
            g.expr(f)
        });
        self.put(")");
    }

    fn params(&mut self, f: u32) {
        let from = self.below(4);
        self.items(3, |g, i| {
            if i < from && g.one_in(5) {
                g.pattern(1, false);
                g.put(": T");
                return;
            }
            g.name();
            if g.one_in(2) {
                g.put(": ");
                g.ty(f.min(1));
            }
            if i >= from {
                g.put(" = ");
                g.expr(f.min(1));
            }
        });
    }

    fn matching(&mut self, f: u32) {
        self.put("match ");
        self.expr(f);
        self.put(" {");
        for _ in 0..=self.below(3) {
            self.gap();
            self.put("\n");
            self.pattern(2, true);
            if self.one_in(4) {
                self.put(" if ");
                self.expr(f);
            }
            self.put(" => ");
            match self.below(4) {
                0 => self.block(f),
                1 => {
                    self.put("{type: ");
                    self.expr(f);
                    self.put("}");
                }
                _ => self.expr(f),
            }
            if self.one_in(3) {
                self.put(",");
            }
            if self.one_in(4) && self.templates == 0 {
                self.put(" # arm");
            }
        }
        self.gap();
        self.put("\n}");
    }

    fn pattern(&mut self, fuel: u32, refutable: bool) {
        let f = fuel.saturating_sub(1);
        match self.below(if fuel == 0 { 4 } else { 9 }) {
            0 | 1 => self.name(),
            2 | 3 if refutable => {
                let lit = self.pick(&["1", "-1", "-2s", "\"a\"", "true", "missing", "_", "1e999", "-0.5"]);
                self.put(lit);
            }
            4 | 5 => {
                self.put("[");
                self.pattern(f, refutable);
                let rest = self.pick(&["", ", ...rest"]);
                self.put(rest);
                self.put("]");
            }
            6 => self.put("{a, type: b}"),
            7 if refutable => {
                self.pattern(f, true);
                self.put(" or ");
                self.pattern(f, true);
            }
            8 => {
                self.put("(");
                self.pattern(f, refutable);
                self.put(", ");
                self.pattern(f, refutable);
                self.put(")");
            }
            _ => self.put("a"),
        }
    }

    fn ty(&mut self, fuel: u32) {
        let f = fuel.saturating_sub(1);
        match self.below(if fuel == 0 { 3 } else { 15 }) {
            0..=2 => {
                let t = self.pick(TYPES);
                self.put(t);
            }
            3 | 4 => {
                self.ty(f);
                let mark = self.pick(&["?", "[]"]);
                self.put(mark);
            }
            5 => {
                self.put("(");
                self.ty(f);
                self.put(")");
                let mark = self.pick(&["?", "[]", ""]);
                self.put(mark);
            }
            6 => {
                self.put("Map[str, ");
                self.ty(f);
                self.put("]");
            }
            7 => {
                let t = self.pick(&["num[m/s^2]", "num[1/s]", "num[kg*m]", "num[m][]"]);
                self.put(t);
            }
            8 => {
                self.put("num where ");
                self.expr(f);
            }
            9 => {
                let t = self.pick(&["\"a\" or \"b\"", "num in [1, 2]", "bool in [true]", "1 or 2 or 3 or 4", "\"a\""]);
                self.put(t);
            }
            10 | 11 => {
                self.put("fn(");
                self.ty(f);
                self.put(") -> ");
                self.ty(f);
            }
            12 => {
                self.put("{a: ");
                self.ty(f);
                self.put(", type: num = -1}");
            }
            13 => {
                self.ty(f);
                self.put(" & ");
                self.ty(f);
            }
            _ => {
                self.put("(");
                self.ty(f);
                self.put(", ");
                self.ty(f);
                self.put(")");
            }
        }
    }

    fn block(&mut self, f: u32) {
        self.put("{");
        self.depth += 1;
        for _ in 0..self.below(4) {
            self.put("\n");
            self.stmt(f);
        }
        self.depth -= 1;
        self.gap();
        self.put("\n}");
    }

    fn looped(&mut self, f: u32) {
        self.loops += 1;
        self.block(f);
        self.loops -= 1;
    }

    fn stmt(&mut self, fuel: u32) {
        let f = fuel.saturating_sub(1);
        if self.one_in(6) && self.templates == 0 {
            self.put("# above\n");
        }
        match self.below(24) {
            0..=4 => {
                self.put("let ");
                self.name();
                if self.one_in(3) {
                    self.put(": ");
                    self.ty(f.min(2));
                }
                self.put(" = ");
                self.expr(f);
            }
            5 => {
                self.put("let ");
                let p = self.pick(&["[a, ...b]", "{a, b: c}", "(a, b)"]);
                self.put(p);
                self.put(" = ");
                self.expr(f);
            }
            6 => {
                self.name();
                let place = self.pick(&["", ".x", "[1]", ".x[a].type"]);
                self.put(place);
                self.put(" = ");
                self.expr(f);
            }
            7..=10 => self.expr(f),
            11 | 12 => {
                self.put("(");
                self.expr(f);
                self.put(")");
            }
            13 | 14 => {
                self.put("if ");
                self.expr(f);
                self.put(" ");
                self.block(f);
                for _ in 0..self.below(3) {
                    self.put(" else if ");
                    self.expr(f);
                    self.put(" ");
                    self.block(f);
                }
                if self.one_in(2) {
                    self.put(" else ");
                    self.block(f);
                }
            }
            15 => {
                self.put("for ");
                self.pattern(1, false);
                self.put(" in ");
                self.expr(f);
                self.put(" ");
                self.looped(f);
            }
            16 => {
                self.put("while ");
                self.expr(f);
                self.put(" ");
                self.looped(f);
            }
            17 if self.loops > 0 => {
                let word = self.pick(&["break", "continue"]);
                self.put(word);
            }
            18 => {
                let word = self.pick(&["yield ", "assert ", "return "]);
                self.put(word);
                self.expr(f);
            }
            19 | 20 if self.depth == 0 => self.declaration(f),
            _ => self.atom(),
        }
        if self.one_in(6) && self.templates == 0 {
            self.put("  # beside");
        }
    }

    fn declaration(&mut self, f: u32) {
        if self.one_in(3) {
            self.put("## What it is.\n");
        }
        match self.below(4) {
            0 => {
                self.put("fn f[T](");
                self.params(f);
                self.put(")");
                if self.one_in(2) {
                    self.put(" -> ");
                    self.ty(f);
                }
                if self.one_in(3) {
                    self.put(" needs { Fs }");
                }
                self.put(" ");
                let loops = std::mem::take(&mut self.loops);
                self.block(f);
                self.loops = loops;
            }
            1 => {
                self.put("@d(1)\ntype A = {");
                for name in ["x", "type", "y"] {
                    self.gap();
                    let _ = write!(self.out, "\n{name}: ");
                    self.ty(f);
                    self.put(",");
                    if self.one_in(3) {
                        self.put(" ## field");
                    }
                }
                self.gap();
                self.put("\n}");
            }
            2 => {
                self.put("type B[T] = ");
                self.ty(f);
            }
            _ => {
                self.put("layer L(");
                self.params(f);
                self.put("): S {\nlet a = ");
                self.expr(f);
                self.put("\nfn g() => ");
                self.expr(f);
                self.gap();
                self.put("\n}");
            }
        }
    }
}

/// The words of every remark, in order.
fn remarks(src: &str) -> Vec<String> {
    let (_, comments) = scan(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    comments.iter().map(|c| c.text.trim_start_matches(['#', ' ']).to_string()).collect()
}

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Why formatting this program would be a mistake, or None. `Err` is a
/// program that does not parse.
fn fault(src: &str) -> Result<Option<String>, ()> {
    let before = shape(src).map_err(|_| ())?;
    let once = match format_source(src) {
        Ok(text) => text,
        // A named function has no place in an anonymous one on a single line.
        Err(e) => return Ok((!e.message.contains("cannot inline")).then(|| e.to_string())),
    };
    let after = match shape(&once) {
        Ok(after) => after,
        Err(e) => return Ok(Some(format!("does not parse, {e}\n{once}"))),
    };
    if before != after {
        return Ok(Some(format!("changed the tree\n{once}")));
    }
    if remarks(src) != remarks(&once) {
        return Ok(Some(format!("moved a remark\n{once}")));
    }
    match format_source(&once) {
        Ok(twice) if twice == once => Ok(None),
        Ok(twice) => Ok(Some(format!("is not a fixed point\n{once}\nthen\n{twice}"))),
        Err(e) => Ok(Some(e.to_string())),
    }
}

/// Drops lines and then short runs of characters while the fault stays.
fn shrink(src: &str) -> String {
    let mut best: Vec<char> = src.chars().collect();
    let faulty = |c: &[char]| matches!(fault(&c.iter().collect::<String>()), Ok(Some(_)));
    let mut width = best.len() / 2;
    while width > 0 {
        let mut at = 0;
        while at < best.len() {
            let end = (at + width).min(best.len());
            let mut less = best.clone();
            less.drain(at..end);
            if faulty(&less) { best = less } else { at += width.div_ceil(2) }
        }
        width /= 2;
    }
    best.into_iter().collect()
}

#[test]
fn formatting_keeps_the_tree_and_the_remarks() {
    let (runs, seed) = (setting("MONTY_FUZZ", 6000), setting("MONTY_FUZZ_SEED", 1));
    let (mut parsed, mut faults) = (0, Vec::new());
    for run in 0..runs {
        let mut g = Gen::new(seed.wrapping_mul(1 << 32) + run);
        for _ in 0..3 {
            g.stmt(4);
            g.put("\n");
        }
        match fault(&g.out) {
            Err(()) => {}
            Ok(None) => parsed += 1,
            Ok(Some(_)) => {
                let small = shrink(&g.out);
                let why = fault(&small).ok().flatten().unwrap_or_default();
                faults.push(format!("run {run}\n{small}\n--- {why}"));
            }
        }
        if faults.len() >= 8 {
            break;
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n==========\n"));
    assert!(parsed * 5 > runs, "only {parsed} of {runs} programs parse");
}
