use crate::module::{doc, Module};
use crate::types::{literal, Bounds, Of, Shape, Types};
use crate::On;
use monty_syntax::ast::TypeExpr;
use monty_syntax::format::{number, type_source};
use monty_syntax::{Error, Result};

/// Builtins a field may share its name with, which a local cannot hide.
const BUILTINS: &[&str] = &[
    "len", "fields", "range", "files", "read", "stdin", "tail", "watch", "json", "image", "rgb", "colour", "paint", "audio",
    "video", "gauss", "uniform", "choice", "sample", "mean", "sd", "p", "prob", "given", "observe", "ess", "hist", "boxplot",
    "density", "slider", "seed", "min", "max", "abs", "round", "floor", "str", "num", "ord", "chr", "cell", "null", "serve",
    "connect", "print", "fail", "made",
];

/// The most items a list of no stated length gets.
const MANY: f64 = 4.0;
const LONG: f64 = 12.0;

const UNIT: &str = "let _UNIT = uniform(0, 1)";
const LETTERS: &str = "# Letters, and the characters that quoting and escaping get wrong.\nlet _LETTERS = \"abcdefghijklmnop XYZ 019 ,;'\\\"\\\\<&%\\né\".chars()";
const CHANCE: &str = "fn _chance(odds: num) -> bool => sample(_UNIT) < odds";
const NUMBER: &str = "# The ends turn up more often than chance would have it, since that is\n# where the mistakes are.\n\
fn _number(low: num, high: num) -> num {\n  if _chance(0.1) {\n    return low\n  }\n  if _chance(0.1) {\n    return high\n  }\n  \
return low + sample(_UNIT) * (high - low)\n}";
const WHOLE: &str = "fn _whole(low: num, high: num) -> num => min(high, floor(_number(low, high + 1)))";
const PICK: &str = "fn _pick[T](options: T[]) -> T => options[_whole(0, len(options) - 1)]";
const MANY_FN: &str = "fn _many[T](low: num, high: num, make: fn() -> T) -> T[] => range(_whole(low, high)).map(fn(_: num) => make())";
const MAYBE: &str = "fn _maybe[T](make: fn() -> T) -> T? {\n  if _chance(0.25) {\n    return missing\n  }\n  return make()\n}";
const TEXT: &str = "fn _text(low: num, high: num) -> str => _many(low, high, fn() -> str => _pick(_LETTERS)).join(\"\")";

struct Writer<'a> {
    types: &'a Types<'a>,
    line: u32,
    /// The types being written, so one that holds itself comes to an end.
    open: Vec<String>,
    needs: Vec<&'static str>,
}

impl Writer<'_> {
    fn need(&mut self, helpers: &[&'static str]) {
        self.needs.extend(helpers);
    }

    fn whole(&mut self, (low, high): (f64, f64)) -> String {
        self.need(&[UNIT, CHANCE, NUMBER, WHOLE]);
        format!("_whole({}, {})", number(low), number(high))
    }

    fn text(&mut self, low: f64, high: f64) -> String {
        self.need(&[UNIT, LETTERS, CHANCE, NUMBER, WHOLE, PICK, MANY_FN, TEXT]);
        format!("_text({}, {})", number(low), number(high))
    }

    fn pick(&mut self, options: &[String]) -> String {
        if let [only] = options {
            return only.clone();
        }
        self.need(&[UNIT, CHANCE, NUMBER, WHOLE, PICK]);
        format!("_pick([{}])", options.join(", "))
    }

    /// Monty that makes one value of a type, or None when making one would
    /// mean making another of a type already open.
    fn value(&mut self, name: &str, ty: &TypeExpr) -> Result<Option<String>> {
        let known = self.types.record_name(ty).map(str::to_string);
        if known.as_ref().is_some_and(|k| self.open.contains(k)) {
            return Ok(None);
        }
        let entered = known.is_some();
        self.open.extend(known);
        let out = self.shaped(name, ty);
        if entered {
            self.open.pop();
        }
        out
    }

    fn shaped(&mut self, name: &str, ty: &TypeExpr) -> Result<Option<String>> {
        let shape = self.types.shape(ty, self.line)?;
        let preds = shape.preds();
        let (size, length) = (Bounds::read(preds, Of::It), Bounds::read(preds, Of::Len));
        Ok(Some(match shape.base() {
            Shape::Num if size.whole || name == "id" || name.ends_with("_id") => self.whole(size.whole_range(1.0, 999.0)),
            Shape::Num => {
                self.need(&[UNIT, CHANCE, NUMBER]);
                let (low, high) = match (size.low, size.high) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) => (a, a + 1000.0),
                    (None, Some(b)) => (b - 1000.0, b),
                    (None, None) => (-1000.0, 1000.0),
                };
                format!("_number({}, {})", number(low), number(high))
            }
            Shape::Dur => format!("{} * 1s", self.whole(size.whole_range(0.0, 3600.0))),
            Shape::Bool => {
                self.need(&[UNIT, CHANCE]);
                "_chance(0.5)".into()
            }
            Shape::Str => {
                let (low, high) = length.whole_range(0.0, LONG);
                self.text(low.max(0.0), high)
            }
            Shape::Json => {
                format!("json_of({})", self.text(0.0, LONG))
            }
            Shape::Nil => "nil".into(),
            Shape::Choice(lits) => {
                let options: Vec<String> = lits.iter().map(literal).collect();
                self.pick(&options)
            }
            Shape::List(inner) => match self.value("", inner)? {
                None => "[]".into(),
                Some(item) => {
                    let (low, high) = length.whole_range(0.0, MANY);
                    self.need(&[UNIT, CHANCE, NUMBER, WHOLE, MANY_FN]);
                    let ty = self.plain(inner)?;
                    format!("_many({}, {}, fn() -> {ty} => {item})", number(low.max(0.0)), number(high))
                }
            },
            Shape::Opt(inner) => match self.value(name, inner)? {
                None => "missing".into(),
                Some(item) => {
                    self.need(&[UNIT, CHANCE, MAYBE]);
                    let ty = self.plain(inner)?;
                    format!("_maybe(fn() -> {ty} => {item})")
                }
            },
            Shape::Tuple(parts) => {
                let mut out = Vec::new();
                for part in parts {
                    let Some(item) = self.value("", part)? else { return Ok(None) };
                    out.push(item);
                }
                format!("({})", out.join(", "))
            }
            Shape::Record(fields) => {
                let mut out = Vec::new();
                for f in fields {
                    let Some(item) = self.value(&f.name, &f.ty)? else { return Ok(None) };
                    out.push(format!("{}: {item}", f.name));
                }
                format!("{{{}}}", out.join(", "))
            }
            Shape::Foreign(_) | Shape::Opaque(_) | Shape::Stream(_) | Shape::Refined(..) => {
                let what = if name.is_empty() { String::new() } else { format!(" for {name}") };
                return Err(Error::new(format!("Gen cannot make up {}{what}", type_source(ty)), self.line)
                    .hint("num, str, bool, dur, Json, a choice, or a list or record of those"));
            }
        }))
    }

    /// A type without its constraints and choices, which a made-up value
    /// only meets once `as?` has looked at it.
    fn plain(&self, ty: &TypeExpr) -> Result<String> {
        let shape = self.types.shape(ty, self.line)?;
        Ok(match shape.base() {
            Shape::Json => "Json".into(),
            Shape::Nil => "nil".into(),
            Shape::List(t) => match self.types.shape(t, self.line)?.base() {
                Shape::Opt(_) => format!("({})[]", self.plain(t)?),
                _ => format!("{}[]", self.plain(t)?),
            },
            Shape::Opt(t) => format!("{}?", self.plain(t)?),
            Shape::Tuple(ts) => {
                format!("({})", ts.iter().map(|t| self.plain(t)).collect::<Result<Vec<_>>>()?.join(", "))
            }
            Shape::Record(fields) => {
                if self.types.record_name(ty).is_some_and(|n| self.open.iter().any(|o| o == n)) {
                    return Ok(type_source(ty));
                }
                let fields = fields
                    .iter()
                    .map(|f| Ok(format!("{}: {}", f.name, self.plain(&f.ty)?)))
                    .collect::<Result<Vec<_>>>()?;
                format!("{{{}}}", fields.join(", "))
            }
            shape => shape.kind().to_string(),
        })
    }
}

pub fn derive(on: &On, module: &mut Module) -> Result<()> {
    let (name, line) = (on.name, on.ask.line);
    let mut writer = Writer { types: on.types, line, open: vec![], needs: vec![] };
    let named = TypeExpr::Named(name.to_string(), Default::default());
    let endless = || Error::new(format!("{name} always holds another {name}, so there is no end to making one"), line);
    let value = writer.value("", &named)?.ok_or_else(endless)?;
    let shape = on.types.shape(on.ty, line)?;
    let (steps, value) = match shape.base() {
        // A line for each field reads better than a record too long for one.
        Shape::Record(fields) if value.len() > 60 => {
            writer.open.push(name.to_string());
            let (mut steps, mut parts) = (String::new(), Vec::new());
            for f in fields {
                let local = if BUILTINS.contains(&f.name.as_str()) { format!("{}_", f.name) } else { f.name.clone() };
                let made = writer.value(&f.name, &f.ty)?.ok_or_else(endless)?;
                steps += &format!("    let {local} = {made}\n");
                parts.push(format!("{}: {local}", f.name));
            }
            (steps, format!("{{{}}}", parts.join(", ")))
        }
        _ => (String::new(), value),
    };
    for public in ["draw", "gen"] {
        module.claim(public, line)?;
    }
    for constant in [UNIT, LETTERS] {
        if writer.needs.contains(&constant) {
            module.add(constant);
        }
    }
    module.add(format!(
        "{}\nfn draw() -> {name} {{\n  for _ in range(1000) {{\n{steps}    let made = {value} as? {name}\n    if made != missing {{\n      \
         return made\n    }}\n  }}\n  fail(\"no {name} fits its own constraints in 1000 tries\")\n}}",
        doc(&format!("One made-up {name}."))
    ));
    module.add(format!(
        "{}\nfn gen() -> Dist[{name}] {{\n  return choice(range(500).map(fn(_: num) => draw()))\n}}",
        doc(&format!("Made-up values of {name}, each of which fits its constraints."))
    ));
    for helper in [CHANCE, NUMBER, WHOLE, PICK, MANY_FN, MAYBE, TEXT] {
        if writer.needs.contains(&helper) {
            module.add(helper);
        }
    }
    Ok(())
}
