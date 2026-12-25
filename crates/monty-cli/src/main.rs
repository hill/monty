//! The `monty` command.

mod doc;
mod engine;
mod facts;
mod fmt;
mod interrupt;
mod lineedit;
mod lint;
mod nearest;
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
    flag: Option<&'static str>,
    run: fn(&[String], bool) -> i32,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "repl",
        syntax: "",
        summary: "start the interactive interpreter",
        takes: (0, 0),
        flag: None,
        run: |_, _| repl::run(),
    },
    Command {
        name: "run",
        syntax: "<file.mt> [args]",
        summary: "run a monty program",
        takes: (1, usize::MAX),
        flag: None,
        run: |args, _| program::file(&args[0], &args[1..]),
    },
    Command {
        name: "fmt",
        syntax: "[--check]",
        summary: "format all monty files, or list what would change",
        takes: (0, 0),
        flag: Some("--check"),
        run: |_, check| fmt::run(check),
    },
    Command {
        name: "lint",
        syntax: "[--json]",
        summary: "check all monty files in the current project",
        takes: (0, 0),
        flag: Some("--json"),
        run: |_, json| lint::run(json),
    },
    Command {
        name: "test",
        syntax: "[--packages] [filter]",
        summary: "run the test blocks in all monty files, or in the shipped packages",
        takes: (0, 1),
        flag: Some("--packages"),
        run: |args, packages| test::run(args.first().map(String::as_str), packages),
    },
    Command {
        name: "doc",
        syntax: "[--json] <file.mt|package>",
        summary: "print a file or package's public names and docs",
        takes: (1, 1),
        flag: Some("--json"),
        run: |args, json| doc::run(&args[0], json),
    },
    Command {
        name: "expand",
        syntax: "<file.mt>",
        summary: "print the code each @derive writes",
        takes: (1, 1),
        flag: None,
        run: |args, _| program::expand(&args[0]),
    },
    Command {
        name: "needs",
        syntax: "<file.mt>",
        summary: "print the services each function reaches",
        takes: (1, 1),
        flag: None,
        run: |args, _| program::needs(&args[0]),
    },
    Command {
        name: "-e",
        syntax: "'<code>'",
        summary: "evaluate inline monty and print the trailing value",
        takes: (1, 1),
        flag: None,
        run: |args, _| program::inline(&args[0]),
    },
    Command {
        name: "-",
        syntax: "",
        summary: "run a program from stdin",
        takes: (0, 0),
        flag: None,
        run: |_, _| program::stdin(),
    },
    Command {
        name: "session",
        syntax: "",
        summary: "stateful eval, JSON lines over stdio",
        takes: (0, 0),
        flag: None,
        run: |_, _| session::serve(),
    },
];

/// Commands of the hosted toolchain. Naming one says so, since the word would
/// otherwise be looked up as a file.
const ELSEWHERE: &[&str] = &["mcp", "lsp", "mentat", "ask", "diff", "notebook", "export", "kernel", "setup"];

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
    let mut given = false;
    let mut positional = Vec::new();
    for arg in rest {
        if command.flag == Some(arg.as_str()) {
            given = true;
        } else {
            positional.push(arg.clone());
        }
    }
    if !(command.takes.0..=command.takes.1).contains(&positional.len()) {
        complain!("error: {}", format!("usage: monty {name} {}", command.syntax).trim_end());
        return 2;
    }
    (command.run)(&positional, given)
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
