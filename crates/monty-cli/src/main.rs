//! The `monty` command.

mod doc;
mod engine;
mod facts;
mod fmt;
mod guide;
mod interrupt;
mod lineedit;
mod lint;
mod lsp;
mod nearest;
mod new;
mod out;
mod program;
mod project;
mod repl;
mod session;
mod test;

use out::{complain, say};
use std::any::Any;
use std::panic;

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
    run: fn(&[String], &[&str]) -> i32,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "new",
        syntax: "[--app|--cli|--lib] <name>",
        summary: "start a project, which is an app unless told otherwise",
        takes: (1, 1),
        flags: &["--app", "--cli", "--lib"],
        run: |args, flags| new::run(&args[0], flags),
    },
    Command {
        name: "guide",
        syntax: "[topic]",
        summary: "print a card of examples about a topic, or list the topics",
        takes: (0, 1),
        flags: &[],
        run: |args, _| guide::run(args.first().map(String::as_str)),
    },
    Command {
        name: "repl",
        syntax: "",
        summary: "start the interactive interpreter",
        takes: (0, 0),
        flags: &[],
        run: |_, _| repl::run(),
    },
    Command {
        name: "run",
        syntax: "<file.mt> [args]",
        summary: "run a monty program",
        takes: (1, usize::MAX),
        flags: &[],
        run: |args, _| program::file(&args[0], &args[1..]),
    },
    Command {
        name: "fmt",
        syntax: "[--check] [paths]",
        summary: "format monty files, or list what would change",
        takes: (0, usize::MAX),
        flags: &["--check"],
        run: |paths, flags| fmt::run(paths, !flags.is_empty()),
    },
    Command {
        name: "lint",
        syntax: "[--json] [paths]",
        summary: "check monty files without running them",
        takes: (0, usize::MAX),
        flags: &["--json"],
        run: |paths, flags| lint::run(paths, !flags.is_empty()),
    },
    Command {
        name: "test",
        syntax: "[--packages] [paths] [filter]",
        summary: "run the test blocks in monty files, or in the shipped packages",
        takes: (0, usize::MAX),
        flags: &["--packages"],
        run: |args, flags| test::run(args, !flags.is_empty()),
    },
    Command {
        name: "doc",
        syntax: "[--json] <file.mt|package>",
        summary: "print a file or package's public names and docs",
        takes: (1, 1),
        flags: &["--json"],
        run: |args, flags| doc::run(&args[0], !flags.is_empty()),
    },
    Command {
        name: "expand",
        syntax: "<file.mt>",
        summary: "print the code each @derive writes",
        takes: (1, 1),
        flags: &[],
        run: |args, _| program::expand(&args[0]),
    },
    Command {
        name: "needs",
        syntax: "<file.mt>",
        summary: "print the services each function reaches",
        takes: (1, 1),
        flags: &[],
        run: |args, _| program::needs(&args[0]),
    },
    Command {
        name: "-e",
        syntax: "'<code>'",
        summary: "evaluate inline monty and print the trailing value",
        takes: (1, 1),
        flags: &[],
        run: |args, _| program::inline(&args[0]),
    },
    Command {
        name: "-",
        syntax: "",
        summary: "run a program from stdin",
        takes: (0, 0),
        flags: &[],
        run: |_, _| program::stdin(),
    },
    Command {
        name: "lsp",
        syntax: "",
        summary: "language server for editors, over stdio",
        takes: (0, 0),
        flags: &[],
        run: |_, _| lsp::serve(),
    },
    Command {
        name: "session",
        syntax: "",
        summary: "stateful eval, JSON lines over stdio",
        takes: (0, 0),
        flags: &[],
        run: |_, _| session::serve(),
    },
];

/// Commands of the hosted toolchain. Naming one says so, since the word would
/// otherwise be looked up as a file.
const ELSEWHERE: &[&str] = &["mcp", "mentat", "ask", "diff", "notebook", "export", "kernel", "setup"];

fn help() {
    let title = |c: &Command| format!("{} {}", c.name, c.syntax).trim().to_string();
    let width = COMMANDS.iter().map(|c| title(c).len()).max().unwrap_or(0);
    let mut text = String::from("usage: monty <command> [args]\n\ncommands:\n");
    for c in COMMANDS {
        text += &format!("  {:<width$}  {}\n", title(c), c.summary);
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
        if ELSEWHERE.contains(&name.as_str()) {
            complain!("error: monty {name} is not part of this build");
            return 2;
        }
        return program::file(name, rest);
    };
    // Only the flag a command declares reads as one, so `monty -e "-1 + 2"`
    // still evaluates an expression.
    let mut given = Vec::new();
    let mut positional = Vec::new();
    let mut unknown = false;
    for arg in rest {
        if let Some(flag) = command.flags.iter().find(|f| *f == arg) {
            given.push(*flag);
        } else {
            unknown |= !command.flags.is_empty() && arg.starts_with("--");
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
