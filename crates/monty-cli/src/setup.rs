//! `monty setup` installs the models that read pictures and recordings, in a
//! Python environment of their own. The language runs without it.

use crate::out::{complain, reason, say};
use monty_vm::{installed, reachable, runtime, SCRIPT};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROJECT: &str = r#"[project]
name = "monty-runtime"
version = "0.1.0"
requires-python = ">=3.12"
dependencies = [
    "pillow>=10",
    "ocrmac>=1.0",
    "open_clip_torch>=2.24",
    "torch>=2.2",
    "ultralytics>=8.2",
    "clip @ git+https://github.com/ultralytics/CLIP.git",
    "mlx-whisper>=0.4; platform_machine == 'arm64'",
]

[tool.uv]
package = false
"#;

fn fail(message: &str, hint: &str) -> i32 {
    complain!("error: {message}\n  try: {hint}");
    1
}

pub fn run() -> i32 {
    let Some(uv) = on_path("uv") else {
        return fail("monty setup needs uv, which builds the environment", "brew install uv");
    };
    let folder = runtime();
    let written = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("pyproject.toml"), PROJECT))
        .and_then(|()| std::fs::write(folder.join("worker.py"), SCRIPT));
    if let Err(e) = written {
        return fail(&format!("cannot write to {}: {}", folder.display(), reason(&e)), "set MONTY_RUNTIME to another folder");
    }
    say!("installing the models' runtime in {}", folder.display());
    say!("the first run downloads several hundred megabytes");
    match Command::new(uv).arg("sync").current_dir(&folder).status() {
        Ok(status) if status.success() => {}
        Ok(_) => return fail("uv sync failed, for the reason above", "monty setup, once that is put right"),
        Err(e) => return fail(&format!("could not start uv: {}", reason(&e)), "brew install uv"),
    }
    let server = match reachable() {
        Ok(answers) => answers,
        Err(_) => return 130,
    };
    say!("\nstatus");
    let ready = installed();
    report("models", ready, "monty setup");
    report("ffmpeg", on_path("ffmpeg").is_some(), "brew install ffmpeg");
    report("model server", server, "start ollama or llama-server, or set MONTY_VLM_URL");
    say!("\neach model downloads its weights the first time it is used");
    i32::from(!ready)
}

fn report(what: &str, ok: bool, fix: &str) {
    if ok {
        say!("  {what:<14} ok");
    } else {
        say!("  {what:<14} missing   try: {fix}");
    }
}

/// Where a program is, spelled so that it still means the same in another
/// folder.
fn on_path(program: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&folders).map(|f| f.join(program)).find(|p| runs(p))?;
    std::path::absolute(found).ok()
}

fn runs(file: &Path) -> bool {
    file.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
