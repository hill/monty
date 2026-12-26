//! Files off the disk, from inside one directory and nowhere else.

use super::message::{write_head, Length, Pairs, Request};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The file a decoded request path names under `root`, or None when it names
/// nothing a visitor may have. A name with a leading dot is never served,
/// since that is where `.env` and `.git` live.
pub fn inside(root: &Path, asked: &str) -> Option<PathBuf> {
    if asked.contains(['\\', '\0']) {
        return None;
    }
    let mut at = root.to_path_buf();
    for part in Path::new(asked.trim_start_matches('/')).components() {
        match part {
            Component::Normal(name) if !name.to_string_lossy().starts_with('.') => at.push(name),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if at.is_dir() {
        at.push("index.html");
    }
    // A link inside the directory may still point out of it, or at a name that
    // is not served.
    let (root, real) = (root.canonicalize().ok()?, at.canonicalize().ok()?);
    let hidden = real.strip_prefix(root).ok()?.iter().any(|name| name.to_string_lossy().starts_with('.'));
    (!hidden && real.is_file()).then_some(real)
}

pub fn mime(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" | "md" | "mt" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "pdf" => "application/pdf",
        "wasm" => "application/wasm",
        "gz" => "application/gzip",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b` against a file of `size` bytes. None means the whole file, and
/// an error means the range lies outside it.
fn range(header: Option<&str>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((from, to)) = header.and_then(|h| h.strip_prefix("bytes=")).filter(|r| !r.contains(',')).and_then(|r| r.split_once('-')) else {
        return Ok(None);
    };
    let span = match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b.min(size.saturating_sub(1))),
        (Ok(a), Err(_)) if to.trim().is_empty() => (a, size.saturating_sub(1)),
        (Err(_), Ok(n)) if from.trim().is_empty() => (size.saturating_sub(n), size.saturating_sub(1)),
        _ => return Ok(None),
    };
    if span.0 >= size { Err(()) } else { Ok(Some(span)) }
}

pub fn send(to: &mut impl Write, request: &Request, path: &Path, status: u16, mut headers: Pairs, keep: bool) -> io::Result<()> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    let size = meta.len();
    let stamp = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let etag = format!("W/\"{size:x}-{stamp:x}\"");
    if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type")) {
        headers.push(("content-type".into(), mime(path).to_string()));
    }
    part(to, request, file, size, &etag, status, headers, keep)
}

/// Sends the part of `from` that a request asks for, which is all of it when
/// it does not say.
#[allow(clippy::too_many_arguments)]
pub fn part(
    to: &mut impl Write,
    request: &Request,
    mut from: impl Read + Seek,
    size: u64,
    etag: &str,
    status: u16,
    mut headers: Pairs,
    keep: bool,
) -> io::Result<()> {
    let mut add = |name: &str, value: String| {
        if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            headers.push((name.to_string(), value));
        }
    };
    add("etag", etag.to_string());
    add("accept-ranges", "bytes".into());
    add("cache-control", "no-cache".into());
    if request.header("if-none-match").is_some_and(|v| v.split(',').any(|t| t.trim() == etag)) {
        return write_head(to, 304, &headers, Length::None, keep);
    }
    let (status, start, count) = match range(request.header("range"), size) {
        Ok(None) => (status, 0, size),
        Ok(Some((a, b))) => {
            headers.push(("content-range".into(), format!("bytes {a}-{b}/{size}")));
            (206, a, b - a + 1)
        }
        Err(()) => {
            headers.push(("content-range".into(), format!("bytes */{size}")));
            return write_head(to, 416, &headers, Length::Known(0), keep);
        }
    };
    write_head(to, status, &headers, Length::Known(count), keep)?;
    if request.method != "HEAD" {
        from.seek(SeekFrom::Start(start))?;
        let sent = io::copy(&mut from.take(count), to)?;
        if sent < count {
            // The file shrank, and the length is already promised.
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_leave_the_root() {
        let base = std::env::temp_dir().join(format!("monty-files-{}", std::process::id()));
        let root = base.join("public");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        for (name, text) in [("public/index.html", "home"), ("public/sub/a.txt", "a"), ("secret.txt", "s"), ("public/.env", "k")] {
            std::fs::write(base.join(name), text).unwrap();
        }
        std::os::unix::fs::symlink(base.join("secret.txt"), root.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(root.join(".env"), root.join("env.txt")).unwrap();
        std::os::unix::fs::symlink(&base, root.join("up")).unwrap();
        assert!(inside(&root, "").unwrap().ends_with("index.html"));
        assert!(inside(&root, "sub/a.txt").unwrap().ends_with("a.txt"));
        for bad in ["../secret.txt", "sub/../../secret.txt", "/../secret.txt", "..\\secret.txt", ".env", "link.txt", "env.txt", "up/secret.txt", "sub", "nope", "a\0b"] {
            assert_eq!(inside(&root, bad), None, "{bad}");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn ranges_follow_rfc_9110_section_14_1_2() {
        assert_eq!(range(Some("bytes=0-499"), 10_000), Ok(Some((0, 499))));
        assert_eq!(range(Some("bytes=-500"), 10_000), Ok(Some((9500, 9999))));
        assert_eq!(range(Some("bytes=9500-"), 10_000), Ok(Some((9500, 9999))));
        assert_eq!(range(Some("bytes=10000-"), 10_000), Err(()));
        assert_eq!(range(Some("bytes=0-0,-1"), 10_000), Ok(None));
        assert_eq!(range(None, 10), Ok(None));
    }
}
