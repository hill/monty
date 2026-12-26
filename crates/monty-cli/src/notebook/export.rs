//! `monty export`: a notebook and what it showed, in one file that reads with
//! scripts off.

use super::book::{Book, Status};
use super::bundle::Artifact;
use super::html::{escape, headings, highlight, markdown, provenance, Page};
use super::run::open;
use super::server::{ICON, STYLE};
use crate::out::{complain, reason, say};
use base64::prelude::{Engine as _, BASE64_STANDARD};
use monty_syntax::cells::CellKind;
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub fn run(path: &str, to: Option<&str>) -> i32 {
    match write(Path::new(path), to) {
        Ok(to) => {
            say!("{}", to.display());
            0
        }
        Err(message) => {
            complain!("error: {message}");
            1
        }
    }
}

fn write(path: &Path, to: Option<&str>) -> Result<PathBuf, String> {
    let to = to.map_or_else(|| path.with_extension("html"), PathBuf::from);
    if to == path {
        return Err(format!("cannot write the page over {}", path.display()));
    }
    let (shared, mut runner) = open(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    runner.all()?;
    let book = shared.book();
    for cell in 0..book.document.cells.len() {
        let status = book.status(cell);
        if status != Status::Ready {
            let why = book.error(cell).map(|e| format!("\n{e}")).unwrap_or_default();
            return Err(format!("cannot export: cell {}, from line {}, is {}{why}", book.title(cell), book.document.cells[cell].start_line, status.word()));
        }
    }
    std::fs::write(&to, render(&book)).map_err(|e| format!("cannot write '{}': {}", to.display(), reason(&e)))?;
    Ok(to)
}

/// An artifact inside the page itself.
fn held(artifact: &Artifact) -> String {
    let bytes = match artifact {
        Artifact::Bytes(bytes, _) => bytes.to_vec(),
        Artifact::File(path, _) => std::fs::read(path).unwrap_or_default(),
    };
    format!("data:{};base64,{}", artifact.mime(), BASE64_STANDARD.encode(bytes))
}

pub fn render(book: &Book) -> String {
    let name = book.path.file_name().unwrap_or_default().to_string_lossy();
    let page = Page { urls: &held, live: false };
    let (mut body, mut contents) = (String::new(), String::new());
    let mut title = None;
    for (i, cell) in book.document.cells.iter().enumerate() {
        let label = cell.name.as_ref().map(|n| format!("<code class=\"name\">{}</code>", escape(n))).unwrap_or_default();
        match cell.kind {
            CellKind::Markdown => {
                for (level, text) in headings(&cell.text) {
                    let _ = write!(contents, "<a class=\"level-{level}\" href=\"#cell-{i}\">{}</a>", escape(&text));
                    title.get_or_insert(text);
                }
                let _ = write!(
                    body,
                    "<section class=\"cell markdown\" id=\"cell-{i}\"><aside></aside><div class=\"preview\">{}</div></section>",
                    markdown(&cell.text)
                );
            }
            CellKind::Code => {
                let result = book.results[i].iter();
                let mut outputs: String = result.clone().flat_map(|r| &r.outputs).map(|o| page.output(o)).collect();
                outputs.extend(result.map(|r| provenance(&r.operations)));
                if cell.text.trim().is_empty() && outputs.is_empty() {
                    continue;
                }
                let _ = write!(
                    body,
                    "<section class=\"cell code\" id=\"cell-{i}\"><aside>{label}</aside><div>\
                     <div class=\"editor\"><pre class=\"highlight\">{}</pre></div><div class=\"output\">{outputs}</div></div></section>",
                    highlight(&cell.text)
                );
            }
        }
    }
    let contents = if contents.is_empty() {
        String::new()
    } else {
        format!("<details class=\"contents\"><summary>Contents</summary><div>{contents}</div></details>")
    };
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:; media-src data:\">\
         <title>{}</title><link rel=\"icon\" href=\"{ICON}\"><style>{STYLE}</style></head>\n<body class=\"exported\">\
         <nav><strong>{}</strong>{contents}</nav><main>{body}</main></body></html>\n",
        escape(&title.unwrap_or_else(|| name.to_string())),
        escape(&name),
    )
}
