use crate::PACKAGES;
use base64::Engine;
use monty_vm::Program;
use parquet::data_type::{BoolType, FloatType, Int64Type};
use parquet::file::properties::{WriterProperties, WriterVersion};
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;
use rmpv::Value as Pack;
use serde_json::{json, Value as Json};
use sha1::{Digest, Sha1};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn run(source: &str) -> String {
    let mut p = Program::new(None, PACKAGES);
    p.limit(Some(Duration::from_secs(20)));
    match p.run(&format!("use \"robot\"\n{source}")) {
        Ok(Some(v)) => p.machine().pretty(&v),
        Ok(None) => "nothing".into(),
        Err(stop) => stop.to_string(),
    }
}

#[test]
fn what_is_written_in_monty_holds() {
    let mut p = Program::new(None, PACKAGES);
    let tests = p.load_tests(include_str!("tests.mt")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(tests.len(), 20);
    for t in &tests {
        p.test(t, None).unwrap_or_else(|e| panic!("{}: {e}", t.name));
    }
}

// ---- datasets --------------------------------------------------------

/// A folder of its own that goes when the test does.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let at = std::env::temp_dir().join(format!("monty-robot-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        Folder(at)
    }

    fn json(&self, name: &str, value: &Json) {
        let at = self.0.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, value.to_string()).unwrap();
    }

    fn run(&self, source: &str) -> String {
        run(&format!("let root = \"{}\"\n{source}", self.0.display()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

enum Column {
    Whole(Vec<i64>),
    Float(Vec<f32>),
    Bool(Vec<bool>),
    /// Two numbers a row.
    Pairs(Vec<[f32; 2]>),
}

fn write(path: &Path, columns: &[(&str, Column)]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let fields: String = columns
        .iter()
        .map(|(name, c)| match c {
            Column::Whole(_) => format!("required int64 {name};"),
            Column::Float(_) => format!("required float {name};"),
            Column::Bool(_) => format!("required boolean {name};"),
            Column::Pairs(_) => {
                format!("required group {name} (LIST) {{ repeated group list {{ required float element; }} }}")
            }
        })
        .collect();
    let schema = Arc::new(parse_message_type(&format!("message schema {{ {fields} }}")).unwrap());
    let how = WriterProperties::builder().set_writer_version(WriterVersion::PARQUET_1_0).build();
    let mut file = SerializedFileWriter::new(File::create(path).unwrap(), schema, Arc::new(how)).unwrap();
    let mut group = file.next_row_group().unwrap();
    for (_, column) in columns {
        let mut to = group.next_column().unwrap().unwrap();
        match column {
            Column::Whole(v) => to.typed::<Int64Type>().write_batch(v, None, None),
            Column::Float(v) => to.typed::<FloatType>().write_batch(v, None, None),
            Column::Bool(v) => to.typed::<BoolType>().write_batch(v, None, None),
            Column::Pairs(v) => {
                let starts: Vec<i16> = v.iter().flat_map(|_| [0, 1]).collect();
                to.typed::<FloatType>().write_batch(v.as_flattened(), Some(&vec![1; starts.len()]), Some(&starts))
            }
        }
        .unwrap();
        to.close().unwrap();
    }
    group.close().unwrap();
    file.close().unwrap();
}

fn described(version: &str) -> Json {
    let joints = json!(["elbow.pos", "gripper.pos"]);
    let one = json!([1]);
    json!({
        "codebase_version": version, "robot_type": "so100", "fps": 10,
        "total_episodes": 2, "total_frames": 5,
        "data_path": "data/chunk-{chunk_index:03d}/file-{file_index:03d}.parquet",
        "features": {
            "action": {"dtype": "float32", "shape": [2], "names": joints},
            "observation.state": {"dtype": "float32", "shape": [2], "names": {"motors": joints}},
            "extra": {"dtype": "float32", "shape": [2], "names": null},
            "timestamp": {"dtype": "float32", "shape": one, "names": null},
            "next.done": {"dtype": "bool", "shape": one, "names": null},
            "observation.images.up": {"dtype": "video", "shape": [4, 4, 3], "names": null},
        },
    })
}

fn statistics() -> Json {
    json!({
        "action": {"mean": [1, 2], "std": [3, 4], "min": [0, 0], "max": [9, 8], "count": [5]},
        "timestamp": {"mean": [0.1], "std": [0.2], "min": [0], "max": [0.3], "count": [5]},
        "next.done": {"mean": [0.4], "std": [0.5], "min": [false], "max": [true]},
        "observation.images.up": {"mean": [[[0.5]]], "std": [[[0.1]]], "min": [], "max": []},
    })
}

/// Two episodes of 3 and 2 frames that share one data file.
fn dataset() -> Folder {
    let folder = Folder::new();
    folder.json("meta/info.json", &described("v3.0"));
    folder.json("meta/stats.json", &statistics());
    let whole = |v: &[i64]| Column::Whole(v.to_vec());
    write(
        &folder.0.join("meta/episodes/chunk-000/file-000.parquet"),
        &[
            ("episode_index", whole(&[0, 1])),
            ("data/chunk_index", whole(&[0, 0])),
            ("data/file_index", whole(&[0, 0])),
            ("length", whole(&[3, 2])),
        ],
    );
    let pairs = || Column::Pairs((0..5).map(|i| [i as f32, i as f32 * 10.0]).collect());
    write(
        &folder.0.join("data/chunk-000/file-000.parquet"),
        &[
            ("observation.state", pairs()),
            ("action", pairs()),
            ("extra", pairs()),
            ("timestamp", Column::Float(vec![0.0, 0.1, 0.2, 0.0, 0.1])),
            ("next.done", Column::Bool(vec![false, false, true, false, true])),
            ("frame_index", whole(&[0, 1, 2, 0, 1])),
            ("episode_index", whole(&[0, 0, 0, 1, 1])),
        ],
    );
    folder
}

#[test]
fn an_episode_is_a_table() {
    let step = "Table[{timestamp: num[s], action_elbow_pos: num[deg], observation_state: num[], next_done: bool}]";
    assert_eq!(
        dataset().run(&format!("let t = robot.episode(root, 1) as {step}\nt.rows()")),
        "[{timestamp: 0, action_elbow_pos: 3, observation_state: [3, 30], next_done: false}, \
         {timestamp: 0.1, action_elbow_pos: 4, observation_state: [4, 40], next_done: true}]"
    );
}

#[test]
fn a_dataset_describes_itself() {
    let d = dataset();
    assert_eq!(
        d.run("robot.columns(root)"),
        "[\"action\", \"action_elbow_pos\", \"action_gripper_pos\", \"observation_state\", \
         \"observation_state_elbow_pos\", \"observation_state_gripper_pos\", \"extra\", \"extra_0\", \"extra_1\", \
         \"timestamp\", \"next_done\"]"
    );
    assert_eq!(d.run("robot.info(root).fps"), "10");
    assert_eq!(
        d.run("let s = robot.dataset_stats(root)\n[s.keys().join(\" \"), \"${s[\"action_gripper_pos\"]}\"]"),
        "[\"action_elbow_pos action_gripper_pos timestamp\", \"{mean: 2, std: 4, low: 0, high: 8}\"]"
    );
}

#[test]
fn a_dataset_that_does_not_add_up_is_refused() {
    let d = dataset();
    let says = |source: &str, what: &str| {
        let got = d.run(source);
        assert!(got.starts_with("error (line 3)") && got.contains(what), "{got}");
    };
    says("robot.episode(root, 7)", "has no episode 7");
    says("robot.parquet(root + \"/gone.parquet\")", "no file at");
    says("robot.parquet(root + \"/meta/info.json\")", "cannot read");

    let mut short = statistics();
    short["action"]["mean"] = json!([1]);
    d.json("meta/stats.json", &short);
    says("robot.dataset_stats(root)", "action has 2 numbers and statistics for 1");

    let frames = |index: &[i64]| {
        let columns = [("frame_index", Column::Whole(index.to_vec())), ("episode_index", Column::Whole(vec![0; index.len()]))];
        write(&d.0.join("data/chunk-000/file-000.parquet"), &columns);
    };
    frames(&[0]);
    says("robot.episode(root, 0)", "should have 3 frames");
    frames(&[0, 2, 1]);
    says("robot.episode(root, 0)", "out of order");

    let file = d.0.join("data/chunk-000/file-000.parquet");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap();
    says("robot.episode(root, 0)", "cannot read");

    d.json("meta/info.json", &described("v2.1"));
    says("robot.episode(root, 0)", "v2.1");
}

#[test]
fn a_dataset_answers_to_the_provided_disk() {
    let info = described("v3.0").to_string().replace('"', "\\\"");
    let on = |source: &str| run(&format!("provide MemFs({{\"d/meta/info.json\": \"{info}\"}}) {{\n  {source}\n}}"));
    assert_eq!(on("assert robot.info(\"d\").fps as num == 10"), "nothing");
    let got = on("robot.parquet(\"d/x.parquet\")");
    assert!(got.contains("robot.parquet works on the real disk, and Fs is answered by MemFs here"), "{got}");
}

// ---- what the cameras saw --------------------------------------------

/// Episodes of 3 and 4 frames that share one lossless video, in which frame n
/// is a grey of 30 * n. None where there is no ffmpeg.
fn filmed(second: i64) -> Option<Folder> {
    let folder = Folder::new();
    let camera = "videos/observation.images.up";
    folder.json(
        "meta/info.json",
        &json!({
            "codebase_version": "v3.0", "fps": 30,
            "video_path": "videos/{video_key}/chunk-{chunk_index:03d}/file-{file_index:03d}.mkv",
            "features": {"observation.images.up": {"dtype": "video"}, "action": {"dtype": "float32"}},
        }),
    );
    write(
        &folder.0.join("meta/episodes/chunk-000/file-000.parquet"),
        &[
            ("episode_index", Column::Whole(vec![0, 1])),
            ("length", Column::Whole(vec![3, second])),
            (&format!("{camera}/chunk_index"), Column::Whole(vec![0, 0])),
            (&format!("{camera}/file_index"), Column::Whole(vec![0, 0])),
            (&format!("{camera}/from_timestamp"), Column::Float(vec![0.0, 0.1])),
        ],
    );
    let video = folder.0.join(camera).join("chunk-000/file-000.mkv");
    std::fs::create_dir_all(video.parent().unwrap()).unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=16x16:r=30"])
        .args(["-vf", "format=gray,geq=lum=30*N", "-frames:v", "7", "-c:v", "ffv1"])
        .arg(&video)
        .status();
    match made {
        Ok(status) => {
            assert!(status.success(), "ffmpeg could not make the clip");
            Some(folder)
        }
        Err(_) => {
            eprintln!("skipped, because this needs ffmpeg");
            None
        }
    }
}

#[test]
fn a_frame_goes_with_each_row() {
    let Some(d) = filmed(4) else { return };
    let greys = |args: &str| {
        d.run(&format!("robot.frames(root, {args}).map(fn(i: Image) => i[3, 3].r)").replace("CAM", "\"observation.images.up\""))
    };
    assert_eq!(greys("0, CAM"), "[0, 30, 60]");
    assert_eq!(greys("1, CAM"), "[90, 120, 150, 180]");
    assert_eq!(greys("1, CAM, every: 3"), "[90, 180]");
    assert_eq!(d.run("robot.cameras(root)"), "[\"observation.images.up\"]");
    let got = d.run("robot.frames(root, 0, \"action\")");
    assert!(got.contains("no video from action") && got.contains("it has observation.images.up"), "{got}");
}

#[test]
fn a_video_that_ends_early_is_not_passed_off_as_an_episode() {
    let Some(d) = filmed(9) else { return };
    let got = d.run("robot.frames(root, 1, \"observation.images.up\")");
    assert!(got.contains("episode 1 needs 9 frames and") && got.contains("gave 4"), "{got}");
}

// ---- a policy server -------------------------------------------------

/// What one observation is answered with. None hangs up.
type Reply = Box<dyn FnOnce(&mut TcpStream) -> Option<Vec<u8>> + Send>;

/// Speaks the bytes openpi's server does, one scripted reply an observation
/// and a good one once they run out.
struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Pack>>>,
    heads: Arc<Mutex<Vec<String>>>,
    pongs: Arc<Mutex<Vec<Vec<u8>>>>,
}

fn frame(opcode: u8, data: &[u8], last: bool) -> Vec<u8> {
    let mut out = vec![opcode | if last { 128 } else { 0 }];
    if data.len() < 126 {
        out.push(data.len() as u8);
    } else {
        out.push(126);
        out.extend((data.len() as u16).to_be_bytes());
    }
    out.extend(data);
    out
}

fn pack(v: &Pack) -> Vec<u8> {
    let mut out = vec![];
    rmpv::encode::write_value(&mut out, v).unwrap();
    out
}

fn key(name: &str) -> Pack {
    Pack::Binary(name.as_bytes().to_vec())
}

fn array(data: Vec<u8>, dtype: &str, shape: &[usize]) -> Pack {
    Pack::Map(vec![
        (key("__ndarray__"), true.into()),
        (key("data"), Pack::Binary(data)),
        (key("dtype"), dtype.into()),
        (key("shape"), Pack::Array(shape.iter().map(|n| Pack::from(*n as u64)).collect())),
    ])
}

fn actions(rows: &[&[f32]]) -> Vec<u8> {
    let data = rows.iter().flat_map(|r| r.iter().flat_map(|n| n.to_le_bytes())).collect();
    let steps = array(data, "<f4", &[rows.len(), rows[0].len()]);
    pack(&Pack::Map(vec![("actions".into(), steps), ("note".into(), "hi".into())]))
}

fn good() -> Vec<u8> {
    frame(2, &actions(&[&[1.0, 2.0], &[3.0, 4.0]]), true)
}

fn serve(replies: Vec<Reply>) -> Server {
    let hello = pack(&Pack::Map(vec![("name".into(), "stub".into())]));
    greeting_with(frame(2, &hello, true), replies)
}

fn greeting_with(greeting: Vec<u8>, replies: Vec<Reply>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server {
        url: format!("ws://{}", listener.local_addr().unwrap()),
        seen: Arc::default(),
        heads: Arc::default(),
        pongs: Arc::default(),
    };
    let replies = Arc::new(Mutex::new(replies.into_iter()));
    let (seen, heads, pongs) = (server.seen.clone(), server.heads.clone(), server.pongs.clone());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let (seen, heads, pongs) = (seen.clone(), heads.clone(), pongs.clone());
            let (replies, greeting) = (replies.clone(), greeting.clone());
            // Ends with an error once the client has gone.
            std::thread::spawn(move || talk(conn?, &greeting, &replies, &seen, &heads, &pongs));
        }
    });
    server
}

fn talk(
    mut conn: TcpStream,
    greeting: &[u8],
    replies: &Mutex<std::vec::IntoIter<Reply>>,
    seen: &Mutex<Vec<Pack>>,
    heads: &Mutex<Vec<String>>,
    pongs: &Mutex<Vec<Vec<u8>>>,
) -> std::io::Result<()> {
    let mut read = BufReader::new(conn.try_clone()?);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if read.read_line(&mut head)? == 0 {
            return Ok(());
        }
    }
    let key = head.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).unwrap();
    let sum = Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    let accept = base64::engine::general_purpose::STANDARD.encode(sum);
    heads.lock().unwrap().push(head);
    conn.write_all(format!("HTTP/1.1 101 OK\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").as_bytes())?;
    conn.write_all(greeting)?;
    loop {
        let mut head = [0; 2];
        read.read_exact(&mut head)?;
        let mut size = u64::from(head[1] & 127);
        if size > 125 {
            let mut wide = [0; 8];
            read.read_exact(&mut wide[if size == 126 { 6 } else { 0 }..])?;
            size = u64::from_be_bytes(wide);
        }
        let mut mask = [0; 4];
        read.read_exact(&mut mask)?;
        let mut body = vec![0; size as usize];
        read.read_exact(&mut body)?;
        body.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
        if head[0] & 15 == 10 {
            pongs.lock().unwrap().push(body);
            continue;
        }
        seen.lock().unwrap().push(rmpv::decode::read_value(&mut &body[..]).unwrap());
        let next = replies.lock().unwrap().next();
        match next.map_or_else(|| Some(good()), |reply| reply(&mut conn)) {
            Some(bytes) => conn.write_all(&bytes)?,
            None => return conn.shutdown(std::net::Shutdown::Both),
        }
    }
}

impl Server {
    fn run(&self, options: &str, source: &str) -> String {
        run(&format!("let p = robot.openpi(\"{}\", [\"elbow\", \"grip\"]{options})\n{source}", self.url))
    }

    fn calls(&self) -> usize {
        self.heads.lock().unwrap().len()
    }

    fn last(&self) -> Pack {
        self.seen.lock().unwrap().last().unwrap().clone()
    }

    /// Pongs come on their own time.
    fn pongs(&self, n: usize) -> Vec<Vec<u8>> {
        let until = Instant::now() + Duration::from_secs(2);
        while self.pongs.lock().unwrap().len() < n && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.pongs.lock().unwrap().clone()
    }
}

fn answer(bytes: Vec<u8>) -> Reply {
    Box::new(move |_| Some(bytes))
}

const STEP: &str = "type Step = {elbow: num[rad], grip: num}\n";
const ASK: &str = "robot.ask(p, {state: [1, 2], prompt: \"lift\"})";

#[test]
fn a_reply_is_a_table_named_by_the_joints() {
    let source = format!(
        "{STEP}let a = {ASK}\nif a == missing {{ fail(\"late\") }}\nlet quick = (a.took as num) < 10\n\
         [\"${{(a.steps as Table[Step]).elbow.list()}}\", (a.rest as {{note: str}}).note, \"${{quick}}\"]"
    );
    assert_eq!(serve(vec![]).run("", &source), r#"["[1, 3]", "hi", "true"]"#);
}

#[test]
fn an_observation_goes_out_as_numpy_arrays() {
    let server = serve(vec![]);
    let got = server.run(
        "",
        "let shot = paint(3, 2, fn(x: num, y: num) => rgb(x, y, 9))
let state: Column[num[rad]] = Column([0.5, 1.5])
robot.ask(p, {\"observation/state\": state, grid: [[1, 2], [3, 4]], grip: 0.25, images: {top: shot}, on: true, prompt: \"lift\"}) != missing",
    );
    assert_eq!(got, "true");
    let doubles = |v: &[f64]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let top = vec![0, 1, 2, 0, 1, 2, 0, 0, 0, 1, 1, 1, 9, 9, 9, 9, 9, 9];
    let want = Pack::Map(vec![
        ("observation/state".into(), array(doubles(&[0.5, 1.5]), "<f8", &[2])),
        ("grid".into(), array(doubles(&[1.0, 2.0, 3.0, 4.0]), "<f8", &[2, 2])),
        ("grip".into(), array(doubles(&[0.25]), "<f8", &[])),
        ("images".into(), Pack::Map(vec![("top".into(), array(top, "|u1", &[3, 2, 3]))])),
        ("on".into(), true.into()),
        ("prompt".into(), "lift".into()),
    ]);
    assert_eq!(server.last(), want);
}

#[test]
fn an_image_can_go_channels_last_and_a_key_on_the_handshake() {
    let server = serve(vec![]);
    let source = "let shot = paint(2, 1, fn(x: num, y: num) => rgb(x, y, 9))\nrobot.ask(p, {top: shot}) != missing";
    assert_eq!(server.run(", key: \"abc\", channels_first: false", source), "true");
    assert_eq!(server.last(), Pack::Map(vec![("top".into(), array(vec![0, 0, 9, 1, 0, 9], "|u1", &[1, 2, 3]))]));
    assert!(server.heads.lock().unwrap()[0].contains("\r\nAuthorization: Api-Key abc\r\n"));
}

#[test]
fn a_large_observation_arrives_whole() {
    let server = serve(vec![]);
    let source = "let shot = paint(224, 224, fn(x: num, y: num) => rgb(x, y, 9))\nrobot.ask(p, {top: shot}) != missing";
    assert_eq!(server.run("", source), "true");
    let blue = std::iter::repeat_n(9, 224 * 224);
    let red = (0..224).flat_map(|_| 0..224u8);
    let green = (0..224u8).flat_map(|y| std::iter::repeat_n(y, 224));
    let top = array(red.chain(green).chain(blue).collect(), "|u1", &[3, 224, 224]);
    assert!(server.last() == Pack::Map(vec![("top".into(), top)]));
}

#[test]
fn a_late_answer_is_missing_and_never_answers_the_next_question() {
    let server = serve(vec![Box::new(|_| {
        std::thread::sleep(Duration::from_millis(400));
        Some(frame(2, &actions(&[&[99.0, 99.0]]), true))
    })]);
    let source = format!(
        "{STEP}let late = robot.ask(p, {{state: [1]}}, 0.1 as num[s]) == missing\nlet a = {ASK}\n\
         if a == missing {{ fail(\"late\") }}\n[\"${{late}}\", \"${{(a.steps as Table[Step]).grip.list()}}\"]"
    );
    assert_eq!(server.run("", &source), r#"["true", "[2, 4]"]"#);
    assert_eq!(server.calls(), 2);
}

#[test]
fn pings_are_answered_and_a_split_message_is_joined() {
    let data = actions(&[&[1.0, 2.0]]);
    let parts = [
        frame(9, b"there?", true),
        frame(2, &data[..7], false),
        frame(9, b"still?", true),
        frame(0, &data[7..], true),
        // This one waits until the next question.
        frame(9, b"idle?", true),
    ];
    let server = serve(vec![answer(parts.concat())]);
    assert_eq!(server.run("", &format!("{ASK}\n{ASK} != missing")), "true");
    assert_eq!(server.pongs(3), [b"there?".to_vec(), b"still?".to_vec(), b"idle?".to_vec()]);
    assert_eq!(server.calls(), 1);
}

#[test]
fn a_server_that_hung_up_between_questions_is_called_again() {
    let server = serve(vec![answer([good(), frame(8, b"\x03\xe8bye", true)].concat())]);
    let source = format!("{ASK}\nClock.sleep(0.05s)\n{ASK} != missing");
    assert_eq!(server.run("", &source), "true");
    assert_eq!(server.calls(), 2);
}

#[test]
fn a_reply_that_cannot_be_trusted_is_an_error() {
    let whole = |v: &Pack| frame(2, &pack(v), true);
    let steps = |v: Pack| whole(&Pack::Map(vec![("actions".into(), v)]));
    let half = array(vec![0x00, 0x3c, 0x00, 0x7c], "<f2", &[1, 2]);
    let cases: Vec<(Option<Vec<u8>>, &str)> = vec![
        (Some(frame(1, b"Traceback\nValueError: no cam_high", true)), "the policy failed: ValueError: no cam_high"),
        (Some(frame(2, &actions(&[&[1.0, 2.0, 3.0]]), true)), "gives 3 actions a step, and joints names 2"),
        (Some(frame(2, &actions(&[&[1.0, 2.0], &[3.0, f32::NAN]]), true)), "the policy gave nan for grip at step 1"),
        (Some(steps(half)), "the policy gave inf for grip at step 0"),
        (Some(whole(&Pack::Map(vec![("state".into(), 1.into())]))), "no chunk of actions"),
        (Some(steps(array(vec![0; 8], "<f4", &[2, 2]))), "2 numbers for a shape of [2, 2]"),
        (Some(steps(array(vec![0; 7], "<f4", &[1, 2]))), "7 bytes of <f4"),
        (Some(steps(array(vec![0; 8], "<c8", &[1]))), "an array of <c8, which has no reader here"),
        (Some(steps(array(vec![], "<f4", &[usize::MAX, 2]))), "not openpi's"),
        (Some(frame(2, b"\xc1", true)), "not openpi's"),
        (Some(frame(8, b"\x03\xf3full", true)), "closed the connection: full"),
        (None, "it closed the connection"),
    ];
    for (reply, message) in cases {
        let got = serve(vec![Box::new(|_| reply)]).run("", ASK);
        assert!(got.starts_with("error (line 3)") && got.contains(message), "{message}: {got}");
    }
}

#[test]
fn an_observation_a_policy_cannot_read_is_never_sent() {
    let server = serve(vec![]);
    for (seen, message) in [
        ("{names: [\"a\", \"b\"]}", "names holds something that is not a number"),
        ("{grip: missing}", "grip is missing"),
        ("{grip: 1e308 * 10}", "grip holds a number that is not finite"),
        ("{grid: [[1, 2], [3]]}", "not all as long"),
        ("{wait: 2s}", "wait cannot go in an observation"),
        ("[1, 2]", "an observation is a record"),
    ] {
        let got = server.run("", &format!("robot.ask(p, {seen})"));
        assert!(got.starts_with("error (line 3)") && got.contains(message), "{message}: {got}");
    }
    assert!(server.seen.lock().unwrap().is_empty());
}

#[test]
fn a_server_of_another_kind_is_named() {
    let got = greeting_with(frame(2, b"\x01", true), vec![]).run("", "p.about");
    assert!(got.starts_with("error (line 2)") && got.contains("not openpi's"), "{got}");
}

// ---- the real clock --------------------------------------------------

/// A chunk with `rows` for both joints, after a wait.
fn slowly(rows: std::ops::Range<i32>, wait: u64) -> Reply {
    Box::new(move |_| {
        std::thread::sleep(Duration::from_millis(wait));
        let rows: Vec<[f32; 2]> = rows.map(|n| [n as f32; 2]).collect();
        Some(frame(2, &actions(&rows.iter().map(|r| r.as_slice()).collect::<Vec<_>>()), true))
    })
}

fn drive(ticks: usize, ask_at: usize, deadline: f64, act: &str) -> String {
    format!(
        "{STEP}let ran: num[] = []\n\
         let done = robot.drive({ticks}, {{rate: 50 as num[1/s], ask_at: {ask_at}, deadline: {deadline} as num[s]}}, p, \
         fn(tick: num) => {{state: [tick]}}, fn(raw: Json) => raw as Table[Step], fn(old: Step, new: Step) => new, \
         {act})\n"
    )
}

const RECORD: &str = "fn(s: Step?) { ran.push(if s == missing { -1 } else { s.grip }) }";

fn numbers(shown: &str) -> Vec<Vec<f64>> {
    serde_json::from_str(shown).unwrap_or_else(|e| panic!("{e}: {shown}"))
}

/// The one number in an observation's state.
fn state(seen: &Pack) -> f64 {
    let part = |v: &Pack, name: &str| {
        let parts = v.as_map().unwrap();
        parts.iter().find(|(k, _)| *k == key(name) || k.as_str() == Some(name)).unwrap().1.clone()
    };
    let data = part(&part(seen, "state"), "data");
    f64::from_le_bytes(data.as_slice().unwrap().try_into().unwrap())
}

#[test]
fn a_robot_keeps_moving_while_the_policy_thinks() {
    // The second answer is 5 ticks away. The first leaves 26 steps when it is
    // asked for, so a busy machine cannot run them out.
    let server = serve(vec![slowly(0..30, 0), slowly(100..160, 90)]);
    let source = drive(20, 26, 1.0, RECORD) + "[ran, [done.starved, done.late, len(done.took), done.skipped, done.asked]]";
    let got = numbers(&server.run("", &source));
    let (ran, counts) = (&got[0], &got[1]);
    let held = ran.iter().filter(|n| **n == -1.0).count();
    assert!(held as f64 == counts[0] && held < 10 && ran[..held].iter().all(|n| *n == -1.0), "{got:?}");
    assert!(ran.iter().filter(|n| (0.0..100.0).contains(*n)).count() >= 3, "{got:?}");
    // The new chunk starts at the step that is due, and not at its first.
    if counts[3] == 0.0 {
        let first = ran.iter().position(|n| *n >= 100.0).unwrap();
        assert_eq!(ran[first], 100.0 + first as f64 - state(&server.seen.lock().unwrap()[1]), "{got:?}");
    }
    assert_eq!((counts[1], counts[2]), (0.0, 2.0), "{got:?}");
    assert_eq!(server.calls(), 1);
}

#[test]
fn a_late_answer_does_not_stop_the_loop() {
    let server = serve(vec![slowly(0..9, 300)]);
    let source = drive(20, 4, 0.1, RECORD) + "[[done.late, done.starved]]";
    let got = numbers(&server.run("", &source));
    assert!(got[0][0] == 1.0 && (5.0..20.0).contains(&got[0][1]), "{got:?}");
    assert_eq!(server.calls(), 2);
}

#[test]
fn the_robot_is_told_to_hold_before_a_failure_stops_the_program() {
    let server = serve(vec![slowly(0..8, 0), answer(frame(1, b"ValueError: lost camera", true))]);
    let source = drive(50, 4, 0.3, "fn(s: Step?) { print(if s == missing { \"hold\" } else { \"go\" }) }");
    let mut p = Program::new(None, PACKAGES);
    let source = format!("use \"robot\"\nlet p = robot.openpi(\"{}\", [\"elbow\", \"grip\"])\n{source}", server.url);
    let (result, said) = p.captured(|p| p.run(&source).map(|_| ()));
    let error = result.unwrap_err().to_string();
    assert!(error.contains("the policy failed: ValueError: lost camera"), "{error}");
    assert!(said.contains("go") && said.ends_with("hold\n"), "{said}");
}

#[test]
fn ticks_missed_by_a_slow_robot_are_counted_and_not_replayed() {
    let act = "fn(s: Step?) {\n  if s != missing { ran.push(s.grip) }\n  if len(ran) == 3 { Clock.sleep(0.1s) }\n}";
    let source = drive(20, 4, 1.0, act) + "[ran, [done.skipped]]";
    let got = numbers(&serve(vec![slowly(0..40, 0)]).run("", &source));
    let gap = got[0][3] - got[0][2];
    assert!(got[1][0] >= 4.0 && gap >= 5.0, "{got:?}");
}

#[test]
fn ending_with_a_question_open_leaves_the_policy_usable() {
    let server = serve(vec![slowly(0..9, 400)]);
    assert_eq!(server.run("", &(drive(3, 4, 5.0, RECORD) + ASK + " != missing")), "true");
    assert_eq!(server.calls(), 2);
}

#[test]
fn a_server_that_is_slow_to_take_a_new_call_gives_a_late_answer() {
    // It hangs up after the greeting, and then takes calls and says nothing.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let hello = frame(2, &pack(&Pack::Map(vec![])), true);
    let none: Mutex<std::vec::IntoIter<Reply>> = Mutex::new(vec![answer(frame(8, b"", true))].into_iter());
    std::thread::spawn(move || {
        let (first, _) = listener.accept().unwrap();
        let (seen, heads, pongs) = Default::default();
        let greeting = [hello, frame(8, b"\x03\xe8", true)].concat();
        std::thread::spawn(move || talk(first, &greeting, &none, &seen, &heads, &pongs));
        let silent = listener.accept();
        std::thread::sleep(Duration::from_secs(5));
        drop(silent);
    });
    let source = format!(
        "let p = robot.openpi(\"{url}\", [\"elbow\", \"grip\"])\nClock.sleep(0.05s)\n\
         robot.ask(p, {{state: [1]}}, 0.2 as num[s]) == missing"
    );
    assert_eq!(run(&source), "true");
}

#[test]
fn an_address_is_read_as_a_browser_would() {
    let bad = |url: &str| run(&format!("robot.openpi(\"{url}\", [])"));
    for url in ["http://127.0.0.1:1", "ws://", "ws://127.0.0.1:99999", "ws://127.0.0.1:1/a b", "ws://me@127.0.0.1:1"] {
        assert!(bad(url).contains("is not a ws:// or wss:// address"), "{url}: {}", bad(url));
    }
    assert!(bad("ws://127.0.0.1:1/x").contains("could not connect to 127.0.0.1:1"), "{}", bad("ws://127.0.0.1:1/x"));
}
