//! The `monty` command.

mod doc;
mod engine;
mod facts;
mod fmt;
mod guide;
mod interrupt;
mod kernel;
mod lineedit;
mod lint;
mod lsp;
mod mcp;
mod mentat;
mod nearest;
mod new;
mod notebook;
mod out;
mod program;
mod project;
mod repl;
mod session;
mod setup;
mod test;

use out::{complain, say};
use std::any::Any;
use std::panic;
use std::time::Duration;

struct Command {
    name: &'static str,
    /// The only spelling of what it takes, so the help, the usage line and
    /// the argument check cannot drift apart.
    syntax: &'static str,
    summary: &'static str,
    /// The fewest and the most positional arguments.
    takes: (usize, usize),
    /// Flags it understands, of which `run` hears the ones it was given.
    flags: &'static [&'static str],
    /// Flags that a value follows.
    options: &'static [&'static str],
    run: fn(&[String], &Given) -> i32,
}

/// What came before or among a command's arguments that is not one of them.
#[derive(Default)]
struct Given {
    flags: Vec<&'static str>,
    seed: Option<u64>,
    /// Zero is no limit.
    timeout: Option<Duration>,
    /// Zero is any that is free.
    port: u16,
    output: Option<String>,
}

impl Given {
    fn any(&self) -> bool {
        !self.flags.is_empty()
    }

    fn set(&mut self, option: &str, value: &str) -> Option<()> {
        match option {
            "--seed" => self.seed = Some(value.parse().ok()?),
            "--port" => self.port = value.parse().ok()?,
            "-o" => self.output = Some(value.to_string()),
            _ => self.timeout = Some(Duration::try_from_secs_f64(value.parse().ok()?).ok()?),
        }
        Some(())
    }
}

const COMMANDS: &[Command] = &[
    Command {
        name: "new",
        syntax: "[--app|--cli|--lib] <name>",
        summary: "start a project, which is an app unless told otherwise",
        takes: (1, 1),
        flags: &["--app", "--cli", "--lib"],
        options: &[],
        run: |args, given| new::run(&args[0], &given.flags),
    },
    Command {
        name: "guide",
        syntax: "[topic]",
        summary: "print a card of examples about a topic, or list the topics",
        takes: (0, 1),
        flags: &[],
        options: &[],
        run: |args, _| guide::run(args.first().map(String::as_str)),
    },
    Command {
        name: "repl",
        syntax: "",
        summary: "start the interactive interpreter",
        takes: (0, 0),
        flags: &[],
        options: &[],
        run: |_, _| repl::run(),
    },
    Command {
        name: "run",
        syntax: "[--seed N] <file.mt> [args]",
        summary: "run a monty program",
        takes: (1, usize::MAX),
        flags: &[],
        options: &["--seed"],
        run: |args, given| program::file(&args[0], &args[1..], given.seed),
    },
    Command {
        name: "notebook",
        syntax: "[--no-browser] [--port N] <file.mt>",
        summary: "open a file's cells in the browser",
        takes: (1, 1),
        flags: &["--no-browser"],
        options: &["--port"],
        run: |args, given| notebook::serve(&args[0], given.port, !given.any()),
    },
    Command {
        name: "export",
        syntax: "[-o page.html] <file.mt>",
        summary: "run a notebook and write it as one HTML page",
        takes: (1, 1),
        flags: &[],
        options: &["-o"],
        run: |args, given| notebook::export::run(&args[0], given.output.as_deref()),
    },
    Command {
        name: "fmt",
        syntax: "[--check] [paths]",
        summary: "format monty files, or list what would change",
        takes: (0, usize::MAX),
        flags: &["--check"],
        options: &[],
        run: |paths, given| fmt::run(paths, given.any()),
    },
    Command {
        name: "lint",
        syntax: "[--json] [paths]",
        summary: "check monty files without running them",
        takes: (0, usize::MAX),
        flags: &["--json"],
        options: &[],
        run: |paths, given| lint::run(paths, given.any()),
    },
    Command {
        name: "test",
        syntax: "[--packages] [--seed N] [--timeout SECONDS] [paths] [filter]",
        summary: "run the test blocks in monty files, or in the shipped packages",
        takes: (0, usize::MAX),
        flags: &["--packages"],
        options: &["--seed", "--timeout"],
        run: |args, given| test::run(args, given.any(), given.seed, given.timeout),
    },
    Command {
        name: "doc",
        syntax: "[--json] <file.mt|package|builtins>",
        summary: "print a file or package's public names and docs",
        takes: (1, 1),
        flags: &["--json"],
        options: &[],
        run: |args, given| doc::run(&args[0], given.any()),
    },
    Command {
        name: "expand",
        syntax: "<file.mt>",
        summary: "print the code each @derive writes",
        takes: (1, 1),
        flags: &[],
        options: &[],
        run: |args, _| program::expand(&args[0]),
    },
    Command {
        name: "needs",
        syntax: "<file.mt>",
        summary: "print the services each function reaches",
        takes: (1, 1),
        flags: &[],
        options: &[],
        run: |args, _| program::needs(&args[0]),
    },
    Command {
        name: "-e",
        syntax: "'<code>'",
        summary: "evaluate inline monty and print the trailing value",
        takes: (1, 1),
        flags: &[],
        options: &[],
        run: |args, _| program::inline(&args[0]),
    },
    Command {
        name: "-",
        syntax: "",
        summary: "run a program from stdin",
        takes: (0, 0),
        flags: &[],
        options: &[],
        run: |_, _| program::stdin(),
    },
    Command {
        name: "kernel",
        syntax: "<file.mt>",
        summary: "run a notebook for an editor, JSON lines over stdio",
        takes: (1, 1),
        flags: &[],
        options: &[],
        run: |args, _| kernel::serve(&args[0]),
    },
    Command {
        name: "lsp",
        syntax: "",
        summary: "language server for editors, over stdio",
        takes: (0, 0),
        flags: &[],
        options: &[],
        run: |_, _| lsp::serve(),
    },
    Command {
        name: "hints",
        syntax: "[file.mt]",
        summary: "print what each name in a program is, as JSON",
        takes: (0, 1),
        flags: &[],
        options: &[],
        run: |args, _| lsp::hints::run(args.first()),
    },
    Command {
        name: "session",
        syntax: "",
        summary: "stateful eval, JSON lines over stdio",
        takes: (0, 0),
        flags: &[],
        options: &[],
        run: |_, _| session::serve(),
    },
    Command {
        name: "setup",
        syntax: "",
        summary: "install the models that read pictures and recordings",
        takes: (0, 0),
        flags: &[],
        options: &[],
        run: |_, _| setup::run(),
    },
    Command {
        name: "mentat",
        syntax: "[root]",
        summary: "answer questions about a project's types, JSON lines over stdio",
        takes: (0, 1),
        flags: &[],
        options: &[],
        run: |args, _| mentat::serve(args.first()),
    },
    Command {
        name: "mcp",
        syntax: "[root]",
        summary: "tools for an agent, over the Model Context Protocol",
        takes: (0, 1),
        flags: &[],
        options: &[],
        run: |args, _| mcp::serve(args.first()),
    },
    Command {
        name: "ask",
        syntax: "'<json>' [root]",
        summary: "answer one Mentat question",
        takes: (1, 2),
        flags: &[],
        options: &[],
        run: |args, _| mentat::ask(&args[0], args.get(1)),
    },
    Command {
        name: "diff",
        syntax: "[--json] <before.mt> <after.mt>",
        summary: "compare two files by what they define",
        takes: (2, 2),
        flags: &["--json"],
        options: &[],
        run: |args, given| mentat::compare(&args[0], &args[1], given.any()),
    },
];

fn help() {
    let title = |c: &Command| format!("{} {}", c.name, c.syntax).trim().to_string();
    // A long one has the summary under it, so the rest stay close to theirs.
    let short = |c: &&Command| title(c).len() <= 28;
    let width = COMMANDS.iter().filter(short).map(|c| title(c).len()).max().unwrap_or(0);
    let mut text = String::from("usage: monty <command> [args]\n\ncommands:\n");
    for c in COMMANDS {
        let gap = if short(&c) { String::new() } else { format!("\n  {:<width$}", "") };
        text += &format!("  {:<width$}{gap}  {}\n", title(c), c.summary);
    }
    say!("{text}\n`monty` on its own starts the REPL and `monty <file.mt>` runs a file.");
}

fn dispatch(args: &[String]) -> i32 {
    let Some((name, rest)) = args.split_first() else { return repl::run() };
    if name == "-h" || name == "--help" {
        help();
        return 0;
    }
    let Some(command) = COMMANDS.iter().find(|c| c.name == name) else {
        return program::file(name, rest, None);
    };
    // Only the flag a command declares reads as one, so `monty -e "-1 + 2"`
    // still evaluates an expression.
    let mut given = Given::default();
    let mut positional: Vec<String> = Vec::new();
    let mut unknown = false;
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        // Everything after a program's name belongs to the program.
        let ours = name != "run" || positional.is_empty();
        let (word, joined) = arg.split_once('=').map_or((arg.as_str(), None), |(w, v)| (w, Some(v)));
        if let Some(flag) = command.flags.iter().find(|f| *f == arg) {
            given.flags.push(*flag);
        } else if ours && command.options.contains(&word) {
            let value = joined.or_else(|| rest.next().map(String::as_str));
            unknown |= value.and_then(|v| given.set(word, v)).is_none();
        } else {
            let takes_some = !command.flags.is_empty() || !command.options.is_empty();
            unknown |= ours && takes_some && arg.starts_with("--");
            positional.push(arg.clone());
        }
    }
    if unknown || !(command.takes.0..=command.takes.1).contains(&positional.len()) {
        complain!("error: {}", format!("usage: monty {name} {}", command.syntax).trim_end());
        return 2;
    }
    (command.run)(&positional, &given)
}

/// What a panic said. The standard library panics when it cannot print, and
/// that is a closed pipe rather than a fault.
fn after_panic(payload: Box<dyn Any + Send>) -> i32 {
    let said = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    if said.contains("Broken pipe") {
        return out::BROKEN_PIPE;
    }
    complain!("error: monty itself failed: {said}\n  try: MONTY_DEBUG=1 shows where");
    1
}

/// Deeply nested source recurses in the parser and the checker. The pages are
/// only touched when something goes that deep.
const STACK: usize = 1 << 30;

fn main() {
    if std::env::var_os("MONTY_DEBUG").is_none() {
        panic::set_hook(Box::new(|_| {}));
    }
    interrupt::install();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let worker = std::thread::Builder::new().stack_size(STACK).spawn(move || dispatch(&args));
    interrupt::leave_pipes_to_others();
    let status = match worker.map(|w| w.join()) {
        Ok(Ok(status)) => status,
        Ok(Err(payload)) => after_panic(payload),
        Err(e) => {
            complain!("error: {}", out::reason(&e));
            1
        }
    };
    std::process::exit(status);
}
