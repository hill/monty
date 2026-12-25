//! LeRobot v3 datasets: JSON that describes them, and Parquet that holds the
//! frames of many episodes in one file.

use crate::sys::path_of;
use crate::wire::{brief, fail, json, json_num};
use monty_vm::native::Host;
use monty_vm::value::Json;
use monty_vm::{check_interrupt, stills, Error, Result, Value};
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::statistics::Statistics;
use parquet::record::Field;
use parquet::schema::types::Type;
use serde_json::{json, Map};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

type Columns = Vec<(String, Vec<Json>)>;

/// The column that says which episode a row belongs to.
const EPISODE: &str = "episode_index";

pub fn parquet(_: &mut dyn Host, a: &[Value]) -> Result<Value> {
    Ok(object(read(&path_of(a[0].as_str()?), None, None)?))
}

fn object(columns: Columns) -> Value {
    json(Json::Object(columns.into_iter().map(|(name, values)| (name, Json::Array(values))).collect()))
}

/// The columns of a Parquet file, only those in `names` and only the rows of
/// one episode when there is one.
fn read(path: &Path, names: Option<&[&str]>, episode: Option<i64>) -> Result<Columns> {
    if !path.is_file() {
        return fail(format!("no file at {}", path.display()));
    }
    let broken = |e: String| Error::new(format!("cannot read {}: {e}", path.display()), 0);
    let file = File::open(path).map_err(|e| broken(e.to_string()))?;
    let reader = SerializedFileReader::new(file).map_err(|e| broken(e.to_string()))?;
    let schema = reader.metadata().file_metadata().schema();
    let has = |name: &str| schema.get_fields().iter().any(|f| f.name() == name);
    let wanted = names.unwrap_or_default().iter().copied().chain(episode.map(|_| EPISODE));
    if let Some(gone) = wanted.into_iter().find(|name| !has(name)) {
        return Err(broken(format!("it has no column '{gone}'")));
    }
    let kept = |name: &str| names.is_none_or(|n| n.contains(&name));
    let fields: Vec<_> =
        schema.get_fields().iter().filter(|f| kept(f.name()) || episode.is_some() && f.name() == EPISODE).cloned().collect();
    let mut out: Columns = fields.iter().map(|f| (f.name().to_string(), vec![])).collect();
    let some = Type::group_type_builder(schema.name()).with_fields(fields).build().map_err(|e| broken(e.to_string()))?;
    for i in 0..reader.num_row_groups() {
        let group = reader.get_row_group(i).map_err(|e| broken(e.to_string()))?;
        if episode.is_some_and(|wanted| {
            group.metadata().columns().iter().any(|c| {
                c.column_path().string() == EPISODE && c.statistics().is_some_and(|s| !may_hold(s, wanted))
            })
        }) {
            continue;
        }
        for row in group.get_row_iter(Some(some.clone())).map_err(|e| broken(e.to_string()))? {
            let row = row.map_err(|e| broken(e.to_string()))?;
            let other = |(name, field): (&String, &Field)| name == EPISODE && whole(field) != episode;
            if episode.is_some() && row.get_column_iter().any(other) {
                continue;
            }
            for ((_, values), (_, field)) in out.iter_mut().zip(row.get_column_iter()) {
                values.push(cell(field));
            }
        }
    }
    out.retain(|(name, _)| kept(name));
    Ok(out)
}

fn may_hold(s: &Statistics, wanted: i64) -> bool {
    match s {
        Statistics::Int64(s) => s.min_opt().is_none_or(|m| *m <= wanted) && s.max_opt().is_none_or(|m| *m >= wanted),
        _ => true,
    }
}

fn whole(field: &Field) -> Option<i64> {
    match field {
        Field::Int(n) => Some((*n).into()),
        Field::Long(n) => Some(*n),
        Field::UInt(n) => Some((*n).into()),
        Field::ULong(n) => i64::try_from(*n).ok(),
        _ => None,
    }
}

fn cell(field: &Field) -> Json {
    let num = |n: f64| json_num(n).unwrap_or(Json::Null);
    match field {
        Field::Null => Json::Null,
        Field::Bool(b) => Json::Bool(*b),
        Field::Byte(n) => json!(n),
        Field::Short(n) => json!(n),
        Field::Int(n) => json!(n),
        Field::Long(n) => json!(n),
        Field::UByte(n) => json!(n),
        Field::UShort(n) => json!(n),
        Field::UInt(n) => json!(n),
        Field::ULong(n) => json!(n),
        Field::Float16(n) => num(n.to_f64()),
        Field::Float(n) => num((*n).into()),
        Field::Double(n) => num(*n),
        Field::Str(s) => Json::String(s.clone()),
        Field::Bytes(b) => Json::Array(b.data().iter().map(|b| json!(b)).collect()),
        Field::ListInternal(items) => Json::Array(items.elements().iter().map(cell).collect()),
        Field::Group(row) => Json::Object(row.get_column_iter().map(|(name, f)| (name.clone(), cell(f))).collect()),
        // Dates, times, decimals and maps, as Parquet's own tools show them.
        other => Json::String(other.to_string()),
    }
}

pub fn read_json(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    Ok(json(load(host, a[0].as_str()?)?))
}

fn load(host: &mut dyn Host, path: &str) -> Result<Json> {
    let text = host.op("Fs", "read", &[Value::str(path)])?;
    serde_json::from_str(text.as_str()?).map_err(|e| Error::new(format!("{path} is not JSON: {e}"), 0))
}

/// What a dataset says of itself, once it is known to be one this reads.
struct Info {
    features: Map<String, Json>,
    data_path: String,
    video_path: String,
    fps: Option<f64>,
}

impl Info {
    fn cameras(&self) -> Vec<&str> {
        self.features.iter().filter(|(_, f)| is_a(f, &["video"])).map(|(name, _)| name.as_str()).collect()
    }
}

fn info(host: &mut dyn Host, root: &str) -> Result<Info> {
    let mut held = load(host, &format!("{root}/meta/info.json"))?;
    match &held["codebase_version"] {
        Json::String(v) if v.starts_with("v3") => {}
        Json::String(v) => return fail(format!("{root} is a LeRobot {v} dataset, and this reads v3")),
        _ => return fail(format!("{root} does not say which version of LeRobot wrote it, and this reads v3")),
    }
    let Json::Object(features) = held["features"].take() else {
        return fail(format!("{root}/meta/info.json has no features"));
    };
    let text = |name: &str| held[name].as_str().unwrap_or_default().to_string();
    Ok(Info { features, data_path: text("data_path"), video_path: text("video_path"), fps: held["fps"].as_f64() })
}

/// A dataset's name for something as a name monty can write.
fn field_name(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
}

fn is_a(feature: &Json, kinds: &[&str]) -> bool {
    feature["dtype"].as_str().is_some_and(|d| kinds.contains(&d))
}

/// How many numbers a stored vector holds, 0 for anything else.
fn width(feature: &Json) -> usize {
    match feature["shape"].as_array().map(Vec::as_slice) {
        Some([n]) if !is_a(feature, &["video", "image", "string"]) => match n.as_u64() {
            Some(n) if n > 1 => n as usize,
            _ => 0,
        },
        _ => 0,
    }
}

/// The column of each position of a vector, by what the dataset calls it or
/// by its number when the dataset does not say.
fn parts(name: &str, feature: &Json) -> Vec<String> {
    let names = match &feature["names"] {
        Json::Object(o) if o.len() == 1 => o.values().next(),
        names => Some(names),
    };
    let width = width(feature);
    let names = names.and_then(Json::as_array).filter(|n| n.len() == width);
    (0..width)
        .map(|i| {
            let part = match names.map(|n| &n[i]) {
                Some(Json::String(s)) => field_name(s),
                Some(other) => field_name(&other.to_string()),
                None => i.to_string(),
            };
            format!("{}_{part}", field_name(name))
        })
        .collect()
}

pub fn columns(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let mut out = vec![];
    for (name, feature) in &info(host, a[0].as_str()?)?.features {
        if !is_a(feature, &["video", "image"]) {
            out.push(field_name(name));
            out.extend(parts(name, feature));
        }
    }
    Ok(Value::list(out.into_iter().map(Value::str).collect()))
}

pub fn stats(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let root = a[0].as_str()?;
    let held = load(host, &format!("{root}/meta/stats.json"))?;
    let mut out = Map::new();
    for (name, feature) in &info(host, root)?.features {
        // A true or false column has statistics too, with true as its largest.
        let Some(found) = held.get(name).filter(|_| !is_a(feature, &["video", "image", "bool"])) else { continue };
        let mut parts = parts(name, feature);
        if parts.is_empty() {
            parts.push(field_name(name));
        }
        let of = |what: &str| match found[what].as_array() {
            Some(numbers) if numbers.len() == parts.len() => Ok(numbers),
            Some(numbers) => fail(format!("{name} has {} numbers and statistics for {}", parts.len(), numbers.len())),
            None => fail(format!("{name} has no {what} in {root}/meta/stats.json")),
        };
        let (mean, std, low, high) = (of("mean")?, of("std")?, of("min")?, of("max")?);
        for (i, part) in parts.iter().enumerate() {
            out.insert(part.clone(), json!({"mean": mean[i], "std": std[i], "low": low[i], "high": high[i]}));
        }
    }
    Ok(json(Json::Object(out)))
}

/// Every Parquet file below a folder, in order.
fn below(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    found.sort();
    for path in found {
        if path.is_dir() {
            below(&path, out);
        } else if path.extension().is_some_and(|e| e == "parquet") {
            out.push(path);
        }
    }
}

/// What the episode metadata says of one episode, a number for each column
/// asked for.
fn place<const N: usize>(root: &str, index: i64, wanted: [&str; N]) -> Result<[f64; N]> {
    let mut files = vec![];
    below(&path_of(root).join("meta/episodes"), &mut files);
    for path in files {
        let row = read(&path, Some(&wanted), Some(index))?;
        let first = |name: &str| row.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.first()?.as_f64());
        if row.iter().any(|(_, v)| !v.is_empty()) {
            let mut out = [0.0; N];
            for (slot, name) in out.iter_mut().zip(wanted) {
                *slot = first(name)
                    .ok_or_else(|| Error::new(format!("{} has no number for {name}", path.display()), 0))?;
            }
            return Ok(out);
        }
    }
    fail(format!("{root} has no episode {index}"))
}

/// Fills in a path such as `data/chunk-{chunk_index:03d}/file.parquet`.
fn fill(pattern: &str, camera: &str, chunk: f64, file: f64) -> Result<String> {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        let slot = after.split_once('}').and_then(|(slot, tail)| {
            let (name, format) = slot.split_once(':').unwrap_or((slot, "0d"));
            let value = match name {
                "video_key" => return Some((camera.to_string(), tail)),
                "chunk_index" => chunk as u64,
                "file_index" => file as u64,
                _ => return None,
            };
            let digits: usize = format.strip_suffix('d')?.parse().ok().filter(|n| *n < 32)?;
            Some((format!("{value:0digits$}"), tail))
        });
        let Some((value, tail)) = slot else {
            return fail(format!("the dataset keeps its files at '{pattern}', which this cannot follow"));
        };
        out += before;
        out += &value;
        rest = tail;
    }
    Ok(out + rest)
}

pub fn episode(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let (root, index) = (a[0].as_str()?, a[1].as_count("an episode's number")? as i64);
    let info = info(host, root)?;
    let [chunk, file, length] = place(root, index, ["data/chunk_index", "data/file_index", "length"])?;
    let length = length as usize;
    let path = path_of(root).join(fill(&info.data_path, "", chunk, file)?);
    let raw = read(&path, None, Some(index))?;
    let Some((_, frames)) = raw.iter().find(|(name, _)| name == "frame_index") else {
        return fail(format!("{} has no column 'frame_index'", path.display()));
    };
    if frames.len() != length {
        return fail(format!(
            "episode {index} should have {length} frames and {} holds {}",
            path.display(),
            frames.len()
        ));
    }
    if !frames.is_sorted_by_key(Json::as_i64) {
        return fail(format!("episode {index}'s frames are out of order in {}", path.display()));
    }
    let mut out = Columns::new();
    for (name, values) in raw {
        let feature = info.features.get(&name).unwrap_or(&Json::Null);
        let parts = parts(&name, feature);
        let mut split: Vec<Vec<Json>> = parts.iter().map(|_| Vec::with_capacity(values.len())).collect();
        for row in values.iter().filter(|_| !parts.is_empty()) {
            let Some(row) = row.as_array().filter(|r| r.len() == parts.len()) else {
                return fail(format!("{name} should hold {} numbers a frame in {}", parts.len(), path.display()));
            };
            split.iter_mut().zip(row).for_each(|(column, v)| column.push(v.clone()));
        }
        out.push((field_name(&name), values));
        out.extend(parts.into_iter().zip(split));
    }
    Ok(object(out))
}

pub fn cameras(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    Ok(Value::list(info(host, a[0].as_str()?)?.cameras().into_iter().map(Value::str).collect()))
}

pub fn frames(host: &mut dyn Host, a: &[Value]) -> Result<Value> {
    let (root, index) = (a[0].as_str()?, a[1].as_count("an episode's number")? as i64);
    let (camera, every) = (a[2].as_str()?, a[3].as_count("every")?.max(1));
    let info = info(host, root)?;
    let known = info.cameras();
    if !known.contains(&camera) {
        let known = if known.is_empty() { "none".to_string() } else { known.join(", ") };
        return Err(Error::new(format!("{root} has no video from {camera}"), 0).hint(format!("it has {known}")));
    }
    let Some(fps) = info.fps.filter(|f| *f > 0.0) else { return fail(format!("{root} does not say its fps")) };
    let part = |name: &str| format!("videos/{camera}/{name}");
    let names = [part("chunk_index"), part("file_index"), part("from_timestamp")];
    let [chunk, file, from, length] = place(root, index, [&names[0], &names[1], &names[2], "length"])?;
    let path = path_of(root).join(fill(&info.video_path, camera, chunk, file)?);
    if !path.is_file() {
        return fail(format!("no file at {}", path.display()));
    }
    let want = (length as usize).div_ceil(every);
    // Several episodes share a video. Half a frame early, so that rounding in
    // the stored time cannot lose the first frame or let in the one before it.
    let start = (from - 0.5 / fps).max(0.0);
    let folder = scratch()?;
    let made = ffmpeg(&[
        "-ss".into(),
        format!("{start:.6}").into(),
        "-i".into(),
        // Named as a file, or ffmpeg would read a colon as another protocol.
        [OsStr::new("file:"), path.as_os_str()].into_iter().collect(),
        "-vf".into(),
        format!("select=not(mod(n\\,{every}))").into(),
        "-fps_mode".into(),
        "passthrough".into(),
        "-frames:v".into(),
        want.to_string().into(),
        "-compression_level".into(),
        "1".into(),
        folder.join("f%06d.png").into(),
    ]);
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&folder);
        return Err(e);
    }
    let images = stills(folder)?;
    if images.len() != want {
        return fail(format!("episode {index} needs {want} frames and {} gave {}", path.display(), images.len()));
    }
    Ok(Value::list(images))
}

/// A new folder that only this user can look into.
fn scratch() -> Result<PathBuf> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let at = std::env::temp_dir().join(format!("monty-frames-{}-{n}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&at)
        .map_err(|e| Error::new(format!("cannot make {}: {e}", at.display()), 0))?;
    Ok(at)
}

fn ffmpeg(args: &[OsString]) -> Result<()> {
    let start = Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match start {
        Ok(child) => child,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err(Error::new("ffmpeg is not installed", 0).hint("brew install ffmpeg"));
        }
        Err(e) => return fail(format!("ffmpeg could not start: {e}")),
    };
    // Read while it runs, or a long complaint fills the pipe and it waits for
    // ever.
    let said = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut text = vec![];
            let _ = pipe.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        })
    });
    let status = loop {
        if let Err(stop) = check_interrupt() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(stop);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return fail(format!("ffmpeg was lost: {e}")),
        }
    };
    let said = said.and_then(|s| s.join().ok()).unwrap_or_default();
    if status.success() { Ok(()) } else { fail(format!("ffmpeg failed: {}", brief(&said))) }
}
