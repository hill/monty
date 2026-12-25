//! Command lines: options, usage text and subcommands, for `sys`.

use crate::wire::{fail, field, json, text_field, Base, Kind};
use monty_vm::native::Host;
use monty_vm::value::Json;
use monty_vm::{Error, Result, Value};

struct Flag {
    name: String,
    kind: Kind,
    /// The base kind as a reader sees it, in `--times <num>`.
    shown: String,
    help: String,
}

struct Command {
    name: String,
    about: String,
    flags: Vec<Flag>,
}

/// What a command line amounts to.
#[derive(Debug, PartialEq)]
enum Parsed {
    Help,
    Values(Json),
}

fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

impl Flag {
    /// A value that has to be there is given by position. Everything else is
    /// an option, and a bare bool is off until it is named.
    fn positional(&self) -> bool {
        !self.kind.optional && self.kind.base != Base::Bool
    }

    fn head(&self) -> String {
        let name = kebab(&self.name);
        match (self.positional(), self.kind.base) {
            (true, _) if self.kind.many => format!("[{name}...]"),
            (true, _) => format!("<{name}>"),
            (false, Base::Bool) if !self.kind.many => format!("--{name}"),
            (false, _) => format!("--{name} <{}>", self.shown),
        }
    }
}

impl Command {
    fn read(value: &Value) -> Result<Command> {
        let flags = field(value, "options")?.to_values()?;
        let flags = flags.iter().map(|f| {
            let kind = text_field(f, "kind")?;
            Ok(Flag {
                name: text_field(f, "name")?,
                shown: kind.trim_end_matches('?').trim_end_matches("[]").to_string(),
                kind: Kind::parse(&kind)?,
                help: text_field(f, "help")?,
            })
        });
        Ok(Command { name: text_field(value, "name")?, about: text_field(value, "about")?, flags: flags.collect::<Result<_>>()? })
    }

    fn usage(&self) -> String {
        let mut line = format!("usage: {}", self.name);
        for f in self.flags.iter().filter(|f| f.positional()) {
            line += &format!(" {}", f.head());
        }
        for f in self.flags.iter().filter(|f| !f.positional()) {
            line += &format!(" [{}]{}", f.head(), if f.kind.many { "..." } else { "" });
        }
        let (first, rest): (Vec<_>, Vec<_>) = self.flags.iter().partition(|f| f.positional());
        let mut rows: Vec<_> = first.iter().chain(&rest).map(|f| (f.head(), f.help.clone())).collect();
        rows.push(("--help".into(), "print this".into()));
        page(&self.about, &line, &rows)
    }

    fn misuse(&self, what: &str) -> Error {
        Error::new(format!("{}: {what}\n\n{}", self.name, self.usage()), 0)
    }

    fn parse(&self, args: &[String]) -> Result<Parsed> {
        let mut found: Vec<Vec<Json>> = self.flags.iter().map(|_| vec![]).collect();
        let mut loose = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == "--" {
                loose.extend(args.by_ref().cloned());
                break;
            }
            if arg == "--help" || arg == "-h" {
                return Ok(Parsed::Help);
            }
            let number = arg.starts_with('-') && arg[1..].starts_with(|c: char| c.is_ascii_digit() || c == '.');
            if number || arg == "-" || !arg.starts_with('-') {
                loose.push(arg.clone());
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (arg.as_str(), None),
            };
            let (at, on) = self.find(name)?;
            let flag = &self.flags[at];
            if !found[at].is_empty() && !flag.kind.many {
                return Err(self.misuse(&format!("{name} is given twice")));
            }
            let text = match inline {
                Some(text) if on => text,
                Some(_) => return Err(self.misuse(&format!("{name} takes no value"))),
                None if flag.kind.base == Base::Bool => on.to_string(),
                None => args.next().cloned().ok_or_else(|| self.misuse(&format!("{name} wants a value")))?,
            };
            found[at].push(flag.kind.read(&text));
        }
        self.place(loose, &mut found)?;
        let named = self.flags.iter().zip(found).map(|(f, mut values)| {
            let value = match () {
                _ if f.kind.many && f.kind.optional && values.is_empty() => Json::Null,
                _ if f.kind.many => Json::Array(values),
                _ if f.kind == (Kind { base: Base::Bool, ..Kind::TEXT }) => values.pop().unwrap_or(Json::Bool(false)),
                _ => values.pop().unwrap_or(Json::Null),
            };
            (f.name.clone(), value)
        });
        Ok(Parsed::Values(Json::Object(named.collect())))
    }

    /// Deals the loose words out to the positional values still wanting one.
    /// A repeated one takes whatever the others leave.
    fn place(&self, loose: Vec<String>, found: &mut [Vec<Json>]) -> Result<()> {
        let open: Vec<usize> =
            (0..self.flags.len()).filter(|&i| self.flags[i].positional() && found[i].is_empty()).collect();
        let mut words = loose.into_iter();
        for (k, &i) in open.iter().enumerate() {
            let flag = &self.flags[i];
            let take = if flag.kind.many { words.len().saturating_sub(open.len() - k - 1) } else { 1 };
            let given: Vec<Json> = words.by_ref().take(take).map(|w| flag.kind.read(&w)).collect();
            // An empty list is a list. A type that wants more says so itself.
            if given.is_empty() && !flag.kind.many {
                return Err(self.misuse(&format!("{} is missing", flag.head())));
            }
            found[i] = given;
        }
        match words.next() {
            Some(extra) => Err(self.misuse(&format!("'{extra}' has no place here"))),
            None => Ok(()),
        }
    }

    /// The option `name` means, and whether it was named to turn it on.
    fn find(&self, name: &str) -> Result<(usize, bool)> {
        let bare = name.trim_start_matches('-').replace('-', "_");
        if name.starts_with("--") {
            if let Some(at) = self.flags.iter().position(|f| f.name == bare) {
                return Ok((at, true));
            }
            let off = bare.strip_prefix("no_");
            if let Some(at) = self.flags.iter().position(|f| f.kind.base == Base::Bool && Some(f.name.as_str()) == off) {
                return Ok((at, false));
            }
        }
        let near = nearest(&bare, self.flags.iter().map(|f| f.name.as_str()));
        let e = self.misuse(&format!("there is no option {name}"));
        Err(match near {
            Some(near) => e.hint(format!("--{}", kebab(near))),
            None => e,
        })
    }
}

fn page(about: &str, usage: &str, rows: &[(String, String)]) -> String {
    let width = rows.iter().map(|(head, _)| head.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    if !about.trim().is_empty() {
        out += &format!("{}\n\n", about.trim());
    }
    out += &format!("{usage}\n");
    for (head, help) in rows {
        let line = format!("\n  {head:<width$}  {help}");
        out += line.trim_end();
    }
    out
}

/// The candidate a slip of the keyboard away, if there is one.
fn nearest<'a>(word: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let distance = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut corner = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let swap = corner + usize::from(x != *y);
                corner = row[j + 1];
                row[j + 1] = swap.min(corner + 1).min(row[j] + 1);
            }
        }
        row[b.len()]
    };
    all.map(|c| (distance(word, c), c)).filter(|(d, _)| *d <= 2).min().map(|(_, c)| c)
}

fn words(value: &Value) -> Result<Vec<String>> {
    value.to_values()?.iter().map(|v| Ok(v.as_str()?.to_string())).collect()
}

/// Under a provided `Proc` the process is not the program's to end, so asking
/// for help stops the program with it.
fn leave(host: &mut dyn Host, text: &str) -> Result<Value> {
    if host.provided("Proc") {
        return fail(text);
    }
    host.print(&format!("{text}\n"));
    std::process::exit(0)
}

pub fn usage(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(Value::str(Command::read(&args[0])?.usage()))
}

pub fn flags(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let command = Command::read(&args[0])?;
    match command.parse(&words(&args[1])?)? {
        Parsed::Help => leave(host, &command.usage()),
        Parsed::Values(values) => Ok(json(values)),
    }
}

/// The message for a command line whose values did not fit their types.
pub fn misuse(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let command = Command::read(&args[0])?;
    let issues = args[1].to_values()?;
    let lines: Vec<String> = issues
        .iter()
        .map(|i| {
            let (path, message) = (text_field(i, "path")?, text_field(i, "message")?);
            let flag = command.flags.iter().find(|f| path == f.name);
            Ok(format!("{} {message}", flag.map_or(path, Flag::head)))
        })
        .collect::<Result<_>>()?;
    Ok(Value::str(command.misuse(&lines.join("\n  ")).message))
}

/// Which subcommand a command line asks for.
pub fn choose(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let (name, about) = (args[0].as_str()?, args[1].as_str()?);
    let choices = args[2].to_values()?;
    let choices: Vec<(String, String)> =
        choices.iter().map(|c| Ok((text_field(c, "name")?, text_field(c, "help")?))).collect::<Result<_>>()?;
    let words = words(&args[3])?;
    let rows: Vec<_> = choices.iter().map(|(n, help)| (kebab(n), help.clone())).collect();
    let listing = page(about, &format!("usage: {name} <command> [--help]"), &rows);
    let Some(word) = words.first() else {
        return fail(format!("{name}: a command is missing\n\n{listing}"));
    };
    if word == "--help" || word == "-h" {
        return leave(host, &listing);
    }
    let asked = word.replace('-', "_");
    // Either spelling is the same command, and the caller gets back its own.
    if let Some((name, _)) = choices.iter().find(|(n, _)| kebab(n) == kebab(word)) {
        return Ok(Value::str(name.as_str()));
    }
    let e = Error::new(format!("{name}: there is no command '{word}'\n\n{listing}"), 0);
    Err(match nearest(&asked, choices.iter().map(|(n, _)| n.as_str())) {
        Some(near) => e.hint(format!("{name} {}", kebab(near))),
        None => e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::record;
    use crate::wire::tests::{as_json, TestHost};
    use serde_json::json;

    fn option(name: &str, kind: &str, help: &str) -> Value {
        record([("help", Value::str(help)), ("kind", Value::str(kind)), ("name", Value::str(name))])
    }

    fn command(options: Vec<Value>) -> Value {
        record([("about", Value::str("Says hello.")), ("name", Value::str("greet")), ("options", Value::list(options))])
    }

    fn greet() -> Value {
        command(vec![
            option("name", "str", "who to greet"),
            option("times", "num?", "how often (default 1)"),
            option("dry_run", "bool", ""),
            option("tag", "str[]?", ""),
        ])
    }

    fn parse(command: &Value, line: &str) -> Result<Json> {
        let args = line.split_whitespace().map(Value::str).collect();
        flags(&mut TestHost::new(), &[command.clone(), Value::list(args)]).map(|v| as_json(&v))
    }

    #[test]
    fn options_and_positions_fill_in() {
        let all = parse(&greet(), "Ada --times=3 --dry-run --tag a --tag b").unwrap();
        assert_eq!(all, json!({"name": "Ada", "times": 3, "dry_run": true, "tag": ["a", "b"]}));
        let few = parse(&greet(), "--name Ada --no-dry-run").unwrap();
        assert_eq!(few, json!({"name": "Ada", "times": null, "dry_run": false, "tag": null}));
        assert_eq!(parse(&greet(), "-- --odd").unwrap()["name"], "--odd");
        assert_eq!(parse(&greet(), "x --times -4").unwrap()["times"], -4);
        assert_eq!(parse(&greet(), "x --times abc").unwrap()["times"], "abc");
    }

    #[test]
    fn a_repeated_position_leaves_enough_for_the_rest() {
        let copy = command(vec![option("from", "str[]", ""), option("to", "str", "")]);
        assert_eq!(parse(&copy, "a b c").unwrap(), json!({"from": ["a", "b"], "to": "c"}));
        assert_eq!(parse(&copy, "a").unwrap(), json!({"from": [], "to": "a"}));
        assert!(parse(&copy, "").unwrap_err().message.contains("<to> is missing"));
    }

    #[test]
    fn a_bad_line_says_what_is_wrong_and_shows_the_usage() {
        let e = parse(&greet(), "Ada --tims 3").unwrap_err();
        assert!(e.message.starts_with("greet: there is no option --tims\n\nSays hello."), "{e}");
        assert_eq!(e.hint.as_deref(), Some("--times"));
        for bad in ["", "Ada Bob", "Ada --times", "Ada --times 1 --times 2", "Ada --no-dry-run=1", "Ada -x"] {
            assert!(parse(&greet(), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn usage_lists_every_option() {
        let shown = usage(&mut TestHost::new(), &[greet()]).unwrap();
        let want = "Says hello.\n\nusage: greet <name> [--times <num>] [--dry-run] [--tag <str>]...\n\
            \n  <name>         who to greet\n  --times <num>  how often (default 1)\n  --dry-run\n  --tag <str>\n  --help         print this";
        assert_eq!(shown.as_str().unwrap(), want);
    }

    #[test]
    fn a_subcommand_is_found_by_either_spelling() {
        let ask = |line: &str| {
            let choices = Value::list(vec![record([("help", Value::str("")), ("name", Value::str("list_all"))])]);
            let words = line.split_whitespace().map(Value::str).collect();
            choose(&mut TestHost::new(), &[Value::str("users"), Value::str(""), choices, Value::list(words)])
        };
        assert_eq!(ask("list-all --x").unwrap().as_str().unwrap(), "list_all");
        assert_eq!(ask("list-al").err().unwrap().hint.as_deref(), Some("users list-all"));
        assert!(ask("").is_err());
    }
}
