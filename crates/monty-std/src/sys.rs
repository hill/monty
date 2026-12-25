//! The machine outside the program.

use crate::flags;
use crate::wire::{fail, record};
use monty_vm::native::{Host, Package};
use monty_vm::{check_interrupt, Error, Result, Value};
use sha1::Digest;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub static PACKAGE: Package = Package {
    name: "sys",
    source: include_str!("../packages/sys.mt"),
    through: &["write", "exists"],
    natives: &[
        ("args", args),
        ("env", env),
        ("cwd", cwd),
        ("write", write),
        ("exists", exists),
        ("mkdir", mkdir),
        ("move", rename),
        ("copy", copy),
        ("sh", sh),
        ("random", random),
        ("md5", md5),
        ("sha1", sha1),
        ("sha256", sha256),
        ("exit", exit),
        ("flags", flags::flags),
        ("usage", flags::usage),
        ("misuse", flags::misuse),
        ("choose", flags::choose),
    ],
};

const SHELL_LIMIT: Duration = Duration::from_secs(120);

static ARGS: OnceLock<Vec<String>> = OnceLock::new();

/// Records what followed the program's name on the command line. The first
/// call wins.
pub fn set_args(args: Vec<String>) {
    let _ = ARGS.set(args);
}

/// The program's own arguments. A host that never called `set_args` was
/// started as `monty run file.mt ...`, so they follow the file.
fn program_args() -> Vec<String> {
    ARGS.get().cloned().unwrap_or_else(|| {
        let mut rest = std::env::args().skip(1).skip_while(|a| !a.ends_with(".mt"));
        rest.next();
        rest.collect()
    })
}

fn args(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    Ok(Value::list(program_args().into_iter().map(Value::str).collect()))
}

fn env(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let name = args[0].as_str()?;
    // These would panic inside the standard library.
    if name.is_empty() || name.contains(['=', '\0']) {
        return Ok(Value::Missing);
    }
    match std::env::var(name) {
        Ok(value) => Ok(Value::str(value)),
        Err(std::env::VarError::NotPresent) => Ok(Value::Missing),
        Err(_) => fail(format!("{name} is not UTF-8 text")),
    }
}

fn cwd(_: &mut dyn Host, _: &[Value]) -> Result<Value> {
    match std::env::current_dir() {
        Ok(dir) => Ok(Value::str(dir.to_string_lossy().into_owned())),
        Err(e) => fail(format!("cannot tell where this is running: {e}")),
    }
}

/// A path as a program writes it, with a leading `~` opened out.
pub fn path_of(text: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    match text.strip_prefix('~') {
        Some("") => home().unwrap_or_else(|| text.into()),
        Some(rest) if rest.starts_with('/') => home().map_or_else(|| text.into(), |h| h.join(&rest[1..])),
        _ => text.into(),
    }
}

pub fn make_parent(path: &Path) -> Result<()> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => std::fs::create_dir_all(dir)
            .map_err(|e| Error::new(format!("cannot make {}: {e}", dir.display()), 0)),
        _ => Ok(()),
    }
}

fn write(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    host.op("Fs", "write", args)
}

fn exists(host: &mut dyn Host, args: &[Value]) -> Result<Value> {
    host.op("Fs", "exists", args)
}

fn mkdir(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let path = path_of(args[0].as_str()?);
    match std::fs::create_dir_all(&path) {
        Ok(()) => Ok(Value::Nil),
        Err(e) => fail(format!("cannot make {}: {e}", path.display())),
    }
}

/// Writing replaces a file because the caller authored what goes in it. Moving
/// does not, because the file under the destination is one nobody named.
fn relocate(args: &[Value], verb: &str) -> Result<(PathBuf, PathBuf)> {
    let (source, dest) = (args[0].as_str()?, args[1].as_str()?);
    let (from, to) = (path_of(source), path_of(dest));
    if !from.exists() {
        return fail(format!("cannot {verb} {source}, it is not there"));
    }
    if to.exists() {
        return fail(format!("cannot {verb} onto {dest}, something is already there"));
    }
    make_parent(&to)?;
    Ok((from, to))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    // Listed before the target exists, so a copy into itself cannot recurse.
    let entries: Vec<_> = std::fs::read_dir(from)?.collect::<std::io::Result<_>>()?;
    std::fs::create_dir_all(to)?;
    entries.iter().try_for_each(|e| copy_tree(&e.path(), &to.join(e.file_name())))
}

fn rename(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let (from, to) = relocate(args, "move")?;
    let moved = std::fs::rename(&from, &to).or_else(|e| {
        // A rename cannot cross to another disk.
        if e.kind() != std::io::ErrorKind::CrossesDevices {
            return Err(e);
        }
        copy_tree(&from, &to)?;
        if from.is_dir() { std::fs::remove_dir_all(&from) } else { std::fs::remove_file(&from) }
    });
    match moved {
        Ok(()) => Ok(Value::Nil),
        Err(e) => fail(format!("cannot move {}: {e}", from.display())),
    }
}

fn copy(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let (from, to) = relocate(args, "copy")?;
    match copy_tree(&from, &to) {
        Ok(()) => Ok(Value::Nil),
        Err(e) => fail(format!("cannot copy {}: {e}", from.display())),
    }
}

fn sh(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let command = args[0].as_str()?;
    run_shell(command, SHELL_LIMIT)
}

fn run_shell(command: &str, limit: Duration) -> Result<Value> {
    let broke = |e: std::io::Error| Error::new(format!("sh could not run {command}: {e}"), 0);
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(broke)?;
    // Both pipes drain while the command runs, or a chatty one fills a pipe
    // and waits for ever.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + limit;
    let mut nap = Duration::from_micros(200);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(broke)? {
            break status;
        }
        let stopped = check_interrupt();
        if stopped.is_err() || Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            stopped?;
            return fail(format!("sh timed out after {}s: {command}", limit.as_secs()));
        }
        std::thread::sleep(nap);
        nap = (nap * 2).min(Duration::from_millis(20));
    };
    Ok(record([
        ("code", Value::Num(exit_code(status))),
        ("err", Value::str(err.join().unwrap_or_default())),
        ("out", Value::str(out.join().unwrap_or_default())),
    ]))
}

/// A command that a signal ended reports that signal, negated.
fn exit_code(status: std::process::ExitStatus) -> f64 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return -f64::from(signal);
    }
    f64::from(status.code().unwrap_or(-1))
}

fn random(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let count = args[0].as_count("the number of bytes")?;
    if count > 1 << 24 {
        return fail("random gives at most 16777216 bytes at a time");
    }
    let mut bytes = vec![0u8; count];
    match getrandom::fill(&mut bytes) {
        Ok(()) => Ok(Value::nums(bytes.into_iter().map(f64::from).collect())),
        Err(e) => fail(format!("the operating system has no entropy to give: {e}")),
    }
}

fn hex(bytes: &[u8]) -> Value {
    let digit = |n: u8| b"0123456789abcdef"[usize::from(n)];
    let out: Vec<u8> = bytes.iter().flat_map(|b| [digit(b >> 4), digit(b & 15)]).collect();
    Value::str(String::from_utf8_lossy(&out))
}

fn md5(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(hex(&md5::Md5::digest(args[0].as_str()?)))
}

fn sha1(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(hex(&sha1::Sha1::digest(args[0].as_str()?)))
}

fn sha256(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    Ok(hex(&sha2::Sha256::digest(args[0].as_str()?)))
}

fn exit(_: &mut dyn Host, args: &[Value]) -> Result<Value> {
    let code = args[0].as_count("an exit code")?;
    let _ = std::io::stdout().flush();
    std::process::exit(code.min(255) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::tests::{as_json, TestHost};

    fn text(s: &str) -> Value {
        Value::str(s)
    }

    #[test]
    fn digests_match_the_published_vectors() {
        // RFC 1321 A.5, RFC 3174 7.3 and FIPS 180-2 B.1, each for "abc".
        let of = |f: monty_vm::native::NativeFn| f(&mut TestHost::new(), &[text("abc")]).unwrap().as_str().unwrap().to_string();
        assert_eq!(of(md5), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(of(sha1), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(of(sha256), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn a_command_reports_what_it_did() {
        let ran = run_shell("echo out; echo err >&2; exit 3", SHELL_LIMIT).unwrap();
        assert_eq!(as_json(&ran), serde_json::json!({"code": 3, "err": "err\n", "out": "out\n"}));
    }

    #[test]
    fn a_chatty_command_does_not_hang_and_a_slow_one_is_stopped() {
        let ran = run_shell("yes | head -c 300000", SHELL_LIMIT).unwrap();
        assert_eq!(as_json(&ran)["out"].as_str().unwrap().len(), 300_000);
        let e = run_shell("exec sleep 5", Duration::from_millis(50)).err().unwrap();
        assert!(e.message.contains("timed out"), "{e}");
    }

    #[test]
    fn relocating_refuses_to_replace() {
        let dir = std::env::temp_dir().join(format!("monty-sys-{}", std::process::id()));
        let at = |name: &str| text(&dir.join(name).to_string_lossy());
        let host = &mut TestHost::new();
        std::fs::create_dir_all(&dir).unwrap();
        for (name, held) in [("a", "one"), ("b", "two")] {
            std::fs::write(path_of(at(name).as_str().unwrap()), held).unwrap();
        }
        assert!(rename(host, &[at("a"), at("b")]).is_err());
        assert!(rename(host, &[at("ghost"), at("c")]).is_err());
        rename(host, &[at("a"), at("deep/c")]).unwrap();
        copy(host, &[text(&dir.to_string_lossy()), at("whole")]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("whole/deep/c")).unwrap(), "one");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_odd_variable_name_is_only_missing() {
        assert!(matches!(env(&mut TestHost::new(), &[text("A=B")]).unwrap(), Value::Missing));
    }
}
