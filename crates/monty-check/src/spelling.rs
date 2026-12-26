//! What Monty calls a thing that Python, R, JavaScript or MATLAB calls
//! something else.

use crate::nearest::nearest;

/// The name meant by one with a slip in it. A slip keeps the first letter and
/// most of the length, and a wilder guess would send a reader the wrong way.
pub fn slip<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let alike = |k: &&str| k.chars().next() == name.chars().next() && k.len().abs_diff(name.len()) <= 2;
    nearest(name, known.filter(alike)).filter(|k| *k != name && name.len() > 2)
}

/// The member of a package meant by a name it does not have, which may be the
/// whole of a longer guess, as `fasta` is of `read_fasta`.
pub fn member<'a>(name: &str, known: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let inside = |k: &&str| name.split('_').any(|word| word == *k) || k.len() > 3 && name.contains(*k) || name.len() > 3 && k.contains(name);
    slip(name, known.clone()).or_else(|| known.filter(inside).min_by_key(|k| k.len().abs_diff(name.len())))
}

/// A name nothing declares.
pub fn name(name: &str) -> Option<String> {
    let said = match name {
        "None" | "nil" | "undefined" | "NA" | "NULL" => "missing",
        "True" | "TRUE" => "true",
        "False" | "FALSE" => "false",
        "println" | "printf" | "echo" => "print(x)",
        "int" | "float" => "num(x)",
        "sum" | "median" | "any" | "all" | "zip" | "enumerate" | "shuffle" | "reduce" | "tally" => {
            return Some(format!("xs.{name}({})", if matches!(name, "zip") { "ys" } else { "" }));
        }
        "sorted" => "xs.sort()",
        "reversed" => "xs.reverse()",
        "argmax" => "xs.index_of(xs.max() ?? 0)",
        "rand" | "random" | "runif" => "sample(uniform(0, 1))",
        "randn" | "rnorm" => "sample(gauss(0, 1))",
        "randint" => "sample(choice(range(1, 7)))",
        "quantile" | "percentile" => "use \"stats\", then stats.quantile(xs, 0.9)",
        "var" | "variance" => "use \"stats\", then stats.variance(xs)",
        "std" | "stdev" => "sd(xs)",
        "average" => "mean(xs)",
        "sqrt" | "exp" | "log" | "log2" | "log10" | "log1p" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan"
        | "atan2" | "pow" | "ceil" | "hypot" | "erf" | "gamma" | "factorial" | "comb" => {
            return Some(format!("use \"math\", then math.{name}(...)"));
        }
        "pi" => "use \"math\", then math.pi",
        _ => return None,
    };
    Some(said.into())
}

/// A method the core type `key` does not have, called on `of`.
pub fn method(key: &str, name: &str, of: &str) -> Option<String> {
    let said = match (key, name) {
        ("num" | "Dist[T]", "round") => format!("round({of}, 2)"),
        ("num" | "Dist[T]", "abs" | "floor") => format!("{name}({of})"),
        ("num", "ceil" | "sqrt" | "exp" | "log" | "log2" | "log10") => {
            format!("use \"math\", then math.{name}({of})")
        }
        ("num", "to_string" | "toString" | "toFixed" | "str") => format!("str({of}), or round({of}, 2)"),
        ("Dist[T]", "sample") => format!("sample({of})"),
        ("T[]", "append" | "add") => format!("{of}.push(x)"),
        ("T[]", "extend" | "concat") => format!("{of} + ys"),
        ("T[]", "sorted" | "order_by" | "sort_by") => format!("{of}.sort(by: fn(o) => o.total)"),
        ("T[]", "total") => format!("{of}.sum()"),
        ("T[]", "average" | "avg") => format!("{of}.mean()"),
        ("T[]", "std" | "stdev") => format!("{of}.sd()"),
        ("T[]", "quantile" | "variance") => format!("use \"stats\", then stats.{name}({of})"),
        ("T[]", "head") => format!("{of}.take(5)"),
        ("T[]", "tail") => format!("{of}[-5:]"),
        ("T[]", "slice") => format!("{of}[1:4]"),
        ("T[]", "foreach" | "for_each" | "forEach") => format!("for x in {of} {{ ... }}"),
        ("T[]" | "str", "includes" | "has") => format!("{of}.contains(x)"),
        ("Map[K, V]", "contains" | "includes" | "contains_key") => format!("{of}.has(key)"),
        ("Map[K, V]", "entries" | "pairs") => format!("{of}.items()"),
        ("Map[K, V]", "set" | "put" | "insert") => format!("{of}[key] = value"),
        ("str", "strip") => format!("{of}.trim()"),
        ("str", "find") => format!("{of}.index_of(part)"),
        ("str", "slice" | "substring" | "substr") => format!("{of}[1:4]"),
        ("str", "startswith" | "startsWith") => format!("{of}.starts_with(prefix)"),
        ("str", "endswith" | "endsWith") => format!("{of}.ends_with(suffix)"),
        ("Table[T]", "select" | "columns") => format!("{of}.map(fn(r) => {{x: r.x}}), or {of}.x for one column"),
        ("Table[T]", "where") => format!("{of}.filter(fn(r) => r.x > 0)"),
        ("Table[T]", "groupby") => format!("{of}.group_by(fn(r) => r.site)"),
        ("Table[T]", "head") => format!("{of}.take(5)"),
        _ => return None,
    };
    Some(said)
}
