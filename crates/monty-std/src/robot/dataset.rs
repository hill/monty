//! LeRobot v3 datasets: JSON that describes them, and Parquet that holds the
//! frames of many episodes in one file.

use crate::sys::path_of;
use crate::wire::{fail, json, json_num};
use monty_vm::native::Host;
use monty_vm::value::Json;
use monty_vm::{Error, Result, Value};
use parquet::file::reader::{FileReader, SerializedFileReader};
use parquet::file::statistics::Statistics;
use parquet::record::Field;
use parquet::schema::types::Type;
use serde_json::{json, Map};
use std::fs::File;
use std::path::{Path, PathBuf};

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
    Ok(Info { features, data_path: held["data_path"].as_str().unwrap_or_default().to_string() })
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

struct Place {
    chunk: u64,
    file: u64,
    length: usize,
}

/// Where one episode is stored, which the episode metadata says.
fn place(root: &str, index: i64) -> Result<Place> {
    let mut files = vec![];
    below(&path_of(root).join("meta/episodes"), &mut files);
    for path in files {
        let row = read(&path, Some(&["data/chunk_index", "data/file_index", "length"]), Some(index))?;
        let first = |name: &str| row.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.first()?.as_u64());
        if let (Some(chunk), Some(file), Some(length)) =
            (first("data/chunk_index"), first("data/file_index"), first("length"))
        {
            return Ok(Place { chunk, file, length: length as usize });
        }
    }
    fail(format!("{root} has no episode {index}"))
}

/// Fills in a path such as `data/chunk-{chunk_index:03d}/file.parquet`.
fn fill(pattern: &str, at: &Place) -> Result<String> {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        let slot = after.split_once('}').and_then(|(slot, tail)| {
            let (name, format) = slot.split_once(':').unwrap_or((slot, "0d"));
            let value = match name {
                "chunk_index" => at.chunk,
                "file_index" => at.file,
                _ => return None,
            };
            let digits: usize = format.strip_suffix('d')?.parse().ok().filter(|n| *n < 32)?;
            Some((format!("{value:0digits$}"), tail))
        });
        let Some((value, tail)) = slot else {
            return fail(format!("the dataset's data_path is '{pattern}', which this cannot follow"));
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
    let at = place(root, index)?;
    let path = path_of(root).join(fill(&info.data_path, &at)?);
    let raw = read(&path, None, Some(index))?;
    let Some((_, frames)) = raw.iter().find(|(name, _)| name == "frame_index") else {
        return fail(format!("{} has no column 'frame_index'", path.display()));
    };
    if frames.len() != at.length {
        return fail(format!(
            "episode {index} should have {} frames and {} holds {}",
            at.length,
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
