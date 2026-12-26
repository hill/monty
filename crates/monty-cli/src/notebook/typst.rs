//! Mathematics, set by Typst when it is installed.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A colour no formula would use.
const SPECK: &str = "#010203";
/// The size a formula is set at, in points.
const SIZE: f64 = 17.0;
const LIMIT: Duration = Duration::from_secs(20);

/// The drawing of each expression, inline or displayed.
type Drawn = HashMap<(String, bool), Option<String>>;

/// An expression as SVG in the colour of the text around it. None when there
/// is no `typst` or it refuses the expression, and a page then shows the
/// source.
pub fn svg(expression: &str, display: bool) -> Option<String> {
    static DONE: OnceLock<Mutex<Drawn>> = OnceLock::new();
    let done = DONE.get_or_init(Default::default);
    let key = (expression.to_string(), display);
    if let Some(found) = done.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return found.clone();
    }
    let made = compile(expression, display).ok().flatten();
    done.lock().unwrap_or_else(|e| e.into_inner()).insert(key, made.clone());
    made
}

fn compile(expression: &str, display: bool) -> std::io::Result<Option<String>> {
    let gap = if display { " " } else { "" };
    // A speck on the baseline says how far the formula hangs below it.
    let speck = if display { String::new() } else { format!("#box(width: 0pt, height: 1pt, fill: rgb(\"{SPECK}\"))") };
    let source = format!(
        "#set page(width: auto, height: auto, margin: 0pt, fill: none)\n\
         #set text(size: {SIZE}pt, top-edge: \"bounds\", bottom-edge: \"bounds\", font: (\"Libertinus Serif\", \"New Computer Modern\"))\n\
         {speck}${gap}{expression}{gap}$\n"
    );
    let mut child = Command::new("typst")
        // Nothing in a formula has a reason to read a file.
        .args(["compile", "-", "-", "--format", "svg", "--root"])
        .arg(empty()?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut out = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        out.as_mut().map(|o| o.read_to_string(&mut text)).transpose().map(|_| text)
    });
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(source.as_bytes());
    }
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if began.elapsed() > LIMIT {
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let text = reader.join().ok().and_then(Result::ok).unwrap_or_default();
    let whole = status.success() && text.starts_with("<svg") && !text.contains("<script");
    Ok(whole.then(|| seated(&text).replace("#000000", "currentColor")))
}

/// Sized by the text around it, with its baseline on theirs.
fn seated(svg: &str) -> String {
    let after = |text: &str, mark: &str| -> Option<f64> {
        let rest = &text[text.find(mark)? + mark.len()..];
        rest[..rest.find(|c: char| !c.is_ascii_digit() && c != '.')?].parse().ok()
    };
    let Some(height) = after(svg, "\" height=\"") else { return svg.to_string() };
    let baseline = svg.find(SPECK).and_then(|at| {
        let matrix = &svg[svg[..at].rfind("matrix(1 0 0 1 ")? + 15..at];
        matrix.split([' ', ')']).nth(1)?.parse::<f64>().ok().map(|y| y + 1.0)
    });
    let below = baseline.map_or(0.0, |y| (height - y).max(0.0));
    let style = format!("<svg style=\"width:auto;height:{:.3}em;vertical-align:-{:.3}em\"", height / SIZE, below / SIZE);
    // A line end after the drawing would be a space before the next comma.
    svg.trim_end().replacen("<svg", &style, 1)
}

/// A folder with nothing in it to be Typst's root.
fn empty() -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::temp_dir().join("monty-typst");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
