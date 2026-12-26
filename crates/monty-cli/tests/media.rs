//! Pictures, recordings and films through the built command, with scripts in
//! place of the models.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// A folder that is also the home, the cache and the runtime, so nothing
/// installed for the user can answer. It holds one picture, `a.ppm`, 8 by 6.
struct Desk {
    dir: PathBuf,
    env: Vec<(String, String)>,
}

impl Desk {
    fn new() -> Desk {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("monty-desk-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let pixels: String = (0..48).map(|i| format!("{i} {} 7\n", i * 5)).collect();
        std::fs::write(dir.join("a.ppm"), format!("P3\n8 6\n255\n{pixels}")).unwrap();
        Desk { dir, env: vec![] }
    }

    fn with(mut self, name: &str, value: &str) -> Desk {
        self.env.push((name.into(), value.into()));
        self
    }

    fn script(&self, name: &str, text: &str) -> String {
        let at = self.dir.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, format!("#!/bin/sh\n{text}")).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        at.to_string_lossy().into()
    }

    /// A worker that answers hello, notes each later request in `asked`, and
    /// runs `rest` with the request in `$line` and its id in `$id`.
    fn worker(self, rest: &str) -> Desk {
        let hello = r#"{"models":{"ocr":{"id":"o-1","name":"reader"},"detect":{"id":"d-1","name":"finder"},"transcribe":{"id":"t-1","name":"ear"}}}"#;
        let script = format!(
            "while read -r line; do\n  id=${{line##*\\\"id\\\":}}; id=${{id%%,*}}\n  case \"$line\" in\n    \
             *'\"op\":\"hello\"'*) echo '{{\"id\":'$id',\"result\":{hello}}}' ;;\n    \
             *) echo \"$line\" >> asked\n{rest}\n    ;;\n  esac\ndone\n"
        );
        let at = self.script("worker", &script);
        self.with("MONTY_WORKER", &at)
    }

    fn asked(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.join("asked")).unwrap_or_default();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_monty"));
        c.args(args).current_dir(&self.dir).env("HOME", &self.dir);
        for name in ["MONTY_FAKE", "MONTY_VLM", "MONTY_VLM_URL", "MONTY_WORKER", "MONTY_RUNTIME", "XDG_CACHE_HOME", "XDG_DATA_HOME"] {
            c.env_remove(name);
        }
        // Nothing listens on the discard port, whatever runs on this machine.
        c.env("OLLAMA_HOST", "http://127.0.0.1:9");
        c.envs(self.env.iter().cloned());
        c
    }

    fn cli(&self, args: &[&str]) -> (bool, String) {
        let out = self.command(args).stdin(Stdio::null()).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap();
        assert!(!text.contains("itself failed"), "{text}");
        (out.status.success(), text)
    }

    #[track_caller]
    fn prints(&self, source: &str, want: &str) {
        std::fs::write(self.dir.join("main.mt"), source).unwrap();
        assert_eq!(self.cli(&["run", "main.mt"]), (true, format!("{want}\n")));
    }

    #[track_caller]
    fn fails(&self, source: &str, want: &str) {
        std::fs::write(self.dir.join("main.mt"), source).unwrap();
        let (fine, said) = self.cli(&["run", "main.mt"]);
        assert!(!fine && said.contains(want), "{said}");
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A server that gives each request the next answer and passes on what it was
/// asked, as the path and the body.
fn server(answers: Vec<(u16, Value)>) -> (String, Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let (tell, told) = channel();
    std::thread::spawn(move || {
        for (status, answer) in answers {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut from = BufReader::new(stream);
            let (mut first, mut length) = (String::new(), 0);
            from.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                from.read_line(&mut line).unwrap();
                if let Some(n) = line.strip_prefix("Content-Length: ") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            from.read_exact(&mut body).unwrap();
            let path = first.split(' ').nth(1).unwrap().to_string();
            let _ = tell.send((path, serde_json::from_slice(&body).unwrap_or_default()));
            let text = answer.to_string();
            // In two chunks, as a server that streams does.
            let (a, b) = text.split_at(text.len() / 2);
            let _ = write!(
                from.get_mut(),
                "HTTP/1.1 {status} Said\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
                a.len(),
                b.len()
            );
        }
    });
    (at, told)
}

fn ollama(text: &str) -> (u16, Value) {
    (200, json!({"message": {"role": "assistant", "content": text}}))
}

const VERSION: (u16, Value) = (200, Value::Null);

// ---- layers -----------------------------------------------------------

const DETECTOR: &str = "layer Mine(score: num, sure: bool): Model {\n  \
    fn detect(picture, query) => {found: [{x: 1, y: 2, width: 3, height: 2, score: score}], calibrated: sure}\n  \
    fn read(picture) => \"${picture.width} by ${picture.height}\"\n  \
    fn embed(text) => [1, 0]\n  fn embed_image(picture) => [3, 4]\n  \
    fn look(question, pictures) => \"${question} of ${len(pictures)}\"\n  \
    fn extract(picture, schema) => json_text(\"{\\\"total\\\": -4}\")\n  \
    fn transcribe(recording) => {text: \"so far so good\", words: [{word: \"So\", start: 0s, end: 1s}, {word: \"far.\", start: 1s, end: 2s}]}\n}\n\
    let img = image(\"a.ppm\")\n";

#[test]
fn a_program_can_provide_its_own_model() {
    let desk = Desk::new();
    let source = "provide Mine(0.75, true) {
  let hit = img[2:8, 1:6].find(\"cat\")[0]
  print(hit, hit.label, hit.score, hit @ 0.7, hit @ 0.8)
  print(img[hit], img.text(), img ~ \"cat\", \"cat\" in img)
  print(mean(img.count(\"cat\")) > 0.7, img.ask(\"what\"))
}";
    let want = "<cat 3,3 6,5> ~ bernoulli(0.75) via Mine cat 0.75 true false
<image a.ppm[3,3 6,5]> 8 by 6 0.6 bernoulli(0.75) via Mine
true what of 1";
    desk.prints(&format!("{DETECTOR}{source}"), want);
}

#[test]
fn a_score_never_passes_as_a_probability() {
    let desk = Desk::new();
    let run = |rest: &str| format!("{DETECTOR}provide Mine(0.75, false) {{ {rest} }}");
    desk.prints(&run("print(img.find(\"cat\")[0])"), "<cat 1,2 4,4> ~ score(0.75) via Mine");
    desk.fails(&run("img.count(\"cat\")"), "count needs a calibrated detector before scores can become probabilities");
    desk.fails(&run("print(\"cat\" in img)"), "image containment needs a calibrated detector");
    // A layer that says nothing of calibration has claimed none.
    let silent = "layer Silent: Model { fn detect(picture, query) => {found: [{x: 0, y: 0, width: 1, height: 1, score: 1}]} }\n";
    desk.fails(&format!("{silent}provide Silent {{ image(\"a.ppm\").count(\"cat\") }}"), "needs a calibrated detector");
    let wild = format!("{DETECTOR}provide Mine(3, true) {{ img.find(\"cat\") }}");
    desk.fails(&wild, "Mine calls its scores probabilities, and gave one of 3");
}

#[test]
fn an_answer_that_does_not_fit_the_type_gives_its_issues() {
    let desk = Desk::new();
    let ty = "type Bill = {total: num where it >= 0, who: str}\n";
    let bound = format!("{ty}{DETECTOR}provide Mine(1, true) {{\n  let b, issues = img.ask(Bill) as Bill\n  print(b, issues.map(fn(i) => i.path))\n}}");
    desk.prints(&bound, "missing [\"who\", \"total\"]");
    let bare = format!("{ty}{DETECTOR}provide Mine(1, true) {{ img.ask(Bill) }}");
    desk.fails(&bare, "the extraction does not fit the schema\n  who: missing\n  total: -4 fails total >= 0");
    let loose = format!("{DETECTOR}provide Mine(1, true) {{ print(img.ask({{total: \"num\", who: \"str\"}})) }}");
    desk.prints(&loose, "{total: -4, who: missing}");
}

#[test]
fn sound_can_come_from_a_provided_disk() {
    let desk = Desk::new();
    let source = "let words = provide MemFs({\"a.wav\": \"not sound\"}) {
  provide Mine(1, true) {
    let t = audio(\"a.wav\")[2s:9s].text()
    print(t, t.find(\"so far\"), t.words()[1], \"FAR\" in t, t.start)
  }
}";
    let want = "<transcript \"so far so good\" (2 words)> [2s] {word: \"far.\", start: 3s, end: 4s} true 2s";
    desk.prints(&format!("{DETECTOR}{source}"), want);
}

#[test]
fn needs_tells_what_perception_reaches() {
    let desk = Desk::new();
    let source = "fn look(i: Image) => i.find(\"cat\")\nfn listen(a: Audio) => \"cat\" in a\n\
        fn watch(v: Video) => v ~ \"cat\"\nfn cut(v: Video) => v.frames(every: 1s)\nfn size(i: Image) => i.width\n";
    std::fs::write(desk.dir.join("main.mt"), source).unwrap();
    let said = desk.cli(&["needs", "main.mt"]).1;
    let services = |name: &str| said.lines().find(|l| l.starts_with(name)).unwrap().split_once("needs").unwrap().1.trim();
    assert_eq!(services("look"), "{ Model }", "{said}");
    assert_eq!(services("listen"), "{ Model }", "{said}");
    assert_eq!(services("watch"), "{ Model, Proc }", "{said}");
    assert_eq!(services("cut"), "{ Proc }", "{said}");
    assert_eq!(services("size"), "{}", "{said}");
}

#[test]
fn a_saved_image_reads_back_the_same() {
    let desk = Desk::new();
    desk.prints(
        "let a = image(\"a.ppm\")\na.save(\"new/all.png\")\na[2:5, 1:4].save(\"part.PNG\")\n\
         let part = image(\"part.PNG\")\n\
         print(image(\"new/all.png\") near a within 0, part near a[2:5, 1:4] within 0, part.width, part.height)",
        "true true 3 3",
    );
    desk.fails("image(\"a.ppm\").save(\"a.jpg\")", "an image saves as PNG, and 'a.jpg' does not end in .png");
    desk.fails("image(\"a.ppm\").save(\"a.ppm/b.png\")", "could not write a.ppm/b.png");
    desk.fails(
        "let a = image(\"a.ppm\")\nprovide MemFs({}) {\n  a.save(\"kept.png\")\n}",
        "save writes to the real disk, and a layer answers Fs here",
    );
    assert!(!desk.dir.join("kept.png").exists());
}

#[test]
fn a_measurement_file_is_not_written_past_a_layer() {
    let desk = Desk::new();
    desk.fails(
        "use \"imaging\"\nprovide MemFs({}) {\n  imaging.blank(4, 4).save(\"kept.tif\")\n}",
        "Fs",
    );
    assert!(!desk.dir.join("kept.tif").exists());
    std::fs::write(desk.dir.join("bad.tif"), "II*\0 and then nothing").unwrap();
    desk.fails("use \"imaging\"\nimaging.open(\"bad.tif\")", "bad.tif");
    desk.fails("use \"imaging\"\nimaging.open(\"none.tif\")", "none.tif");
}

#[test]
fn mistakes_with_media_are_told_plainly() {
    let desk = Desk::new().with("MONTY_FAKE", "1");
    std::fs::write(desk.dir.join("b.m4a"), "x").unwrap();
    desk.fails("audio(\"none.m4a\")", "no such audio file: none.m4a");
    desk.fails("video(\"none.mp4\")", "no such video file: none.mp4");
    desk.fails("print(audio(\"b.m4a\")[3s:1s])", "a media slice needs a valid time range");
    desk.fails("print(audio(\"b.m4a\")[1s:3s][1s:5s])", "a media slice must stay inside its parent");
    desk.fails("audio(\"b.m4a\").find(\"\")", "a phrase to listen for has at least one word");
    desk.fails(
        "let hit = image(\"a.ppm\").find(\"cat\")[0]\nprint(paint(8, 6, fn(x, y) => rgb(0, 0, 0))[hit])",
        "an image and its region must have the same source image",
    );
    desk.prints(
        "type Node = {name: str, kids: Node[], next: Node?}\nprint(image(\"a.ppm\").ask(Node).kids[0].next?.name)",
        "fake name",
    );
    desk.fails("print(image(\"a.ppm\")[3:3, 0:2].text())", "is empty, so there is nothing in it to read");
}

#[test]
fn a_media_that_ffmpeg_cannot_read_says_why() {
    let desk = Desk::new().with("MONTY_FAKE", "1").with("PATH", "/nowhere");
    std::fs::write(desk.dir.join("b.mp4"), "x").unwrap();
    desk.fails("video(\"b.mp4\").frames(every: 1s)", "ffmpeg is not installed\n  try: brew install ffmpeg");
    desk.fails("video(\"b.mp4\").duration()", "ffprobe is not installed");
    let desk = Desk::new().with("PATH", "bin:/usr/bin:/bin");
    desk.script("bin/ffmpeg", "echo 'moov atom not found' >&2; exit 1\n");
    std::fs::write(desk.dir.join("b.mp4"), "x").unwrap();
    desk.fails("video(\"b.mp4\").frames(every: 1s)", "ffmpeg failed: moov atom not found");
}

// ---- the worker -------------------------------------------------------

const FINDS: &str = r#"echo '{"id":'$id',"result":[{"box":[1.4,1,3.6,2],"conf":0.8}]}'"#;

#[test]
fn a_worker_answers_once_for_each_picture_and_question() {
    let desk = Desk::new().worker(FINDS);
    let source = "let img = image(\"a.ppm\")\nprint(img.find(\"cat\"), img[1:5, 1:5].find(\"cat\"))";
    let want = "[<cat 1,1 4,2> ~ score(0.80) via finder] [<cat 2,2 5,3> ~ score(0.80) via finder]";
    desk.prints(source, want);
    desk.prints(source, want);
    let asked = desk.asked();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!((&asked[0]["op"], &asked[0]["query"]), (&json!("detect"), &json!("cat")));
    let lent = asked[0]["path"].as_str().unwrap();
    assert!(lent.ends_with(".png") && !std::path::Path::new(lent).exists(), "{lent}");
    // The same picture under another name is the same question.
    std::fs::copy(desk.dir.join("a.ppm"), desk.dir.join("b.ppm")).unwrap();
    desk.prints("print(len(image(\"b.ppm\").find(\"cat\")))", "1");
    assert_eq!(desk.asked().len(), 2);
}

#[test]
fn an_uncalibrated_worker_is_not_asked_to_count() {
    let desk = Desk::new().worker(FINDS);
    desk.fails("image(\"a.ppm\").count(\"cat\")", "count needs a calibrated detector");
    assert!(desk.asked().is_empty());
}

#[test]
fn a_worker_that_goes_wrong_is_reported() {
    let ask = "print(image(\"a.ppm\").text())";
    Desk::new().worker("exit 3").fails(ask, "the media worker died");
    Desk::new().worker("echo nonsense").fails(ask, "the media worker sent an invalid reply");
    Desk::new().worker("echo '{\"id\":99,\"result\":1}'").fails(ask, "the media worker replied to the wrong request");
    Desk::new().worker("echo '{\"id\":'$id',\"result\":1}'").fails(ask, "o-1 gave an answer to read that monty cannot read");
    let sorry = "echo '{\"id\":'$id',\"error\":\"no such weights\"}'";
    Desk::new().worker(sorry).fails(ask, "media worker: no such weights");
    // A refusal leaves the worker ready for the next question.
    let desk = Desk::new().worker(sorry);
    desk.prints(&format!("assert fails {{ {ask} }}\nassert fails {{ {ask} }}\nprint(1)"), "1");
    assert_eq!(desk.asked().iter().map(|a| a["id"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3]);
    Desk::new().fails(ask, "are not installed\n  try: monty setup");
    Desk::new().with("MONTY_WORKER", "exit 1").fails(ask, "the media worker died");
}

#[test]
fn an_interrupt_stops_a_worker_in_the_middle() {
    let desk = Desk::new().worker("echo $$ > pid; sleep 60");
    std::fs::write(desk.dir.join("main.mt"), "image(\"a.ppm\").text()").unwrap();
    let mut child = desk.command(&["run", "main.mt"]).stdin(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let began = Instant::now();
    let pid = loop {
        let pid = std::fs::read_to_string(desk.dir.join("pid")).unwrap_or_default();
        if let Ok(pid) = pid.trim().parse::<i32>() {
            break pid;
        }
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    };
    // Safety: a signal to a process this test started.
    unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
    assert!(!child.wait().unwrap().success());
    assert!(began.elapsed() < Duration::from_secs(20));
    // Safety: signal 0 sends nothing and only asks whether the process is there.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_stretch_of_sound_is_cut_before_it_is_heard() {
    let heard = r#"echo '{"id":'$id',"result":{"text":" hello there ","words":[{"word":"hello","start":0.5,"end":1}]}}'"#;
    let desk = Desk::new().with("PATH", "bin:/usr/bin:/bin").worker(heard);
    desk.script("bin/ffmpeg", "echo \"$@\" > cut\nfor out; do :; done\necho sound > \"$out\"\n");
    std::fs::write(desk.dir.join("b.m4a"), "x").unwrap();
    desk.prints("let t = audio(\"b.m4a\")[2s:4.5s].text()\nprint(t, t.find(\"Hello!\"))", "<transcript \"hello there\" (1 words)> [2.5s]");
    let cut = std::fs::read_to_string(desk.dir.join("cut")).unwrap();
    assert!(cut.contains("b.m4a -ss 2 -t 2.5 "), "{cut}");
    assert!(desk.asked()[0]["path"].as_str().unwrap().ends_with(".wav"));
}

// ---- the model server -------------------------------------------------

#[test]
fn ollama_answers_about_text_and_pictures() {
    let (at, told) = server(vec![VERSION, ollama(" Two. "), VERSION, ollama("A grid."), VERSION, ollama("{\"total\": 12.5}")]);
    let desk = Desk::new().with("OLLAMA_HOST", &at).with("MONTY_VLM", "tiny");
    let source = "type Bill = {total: num where it >= 0, tax: num?}\nlet img = image(\"a.ppm\")
print(Model.ask(\"How many?\", \"One and one.\"), img.describe(), img.ask(Bill))";
    desk.prints(source, "Two. A grid. {total: 12.5, tax: missing}");
    let chats: Vec<Value> = told.iter().filter(|(path, _)| path == "/api/chat").map(|(_, body)| body).collect();
    assert_eq!(chats[0]["model"], "tiny");
    assert_eq!(chats[0]["messages"][0], json!({"role": "user", "content": "One and one.\n\nQuestion: How many?"}));
    // The first bytes of any PNG, in base64.
    assert!(chats[1]["messages"][0]["images"][0].as_str().unwrap().starts_with("iVBORw0KGgo"));
    let schema = json!({
        "type": "object",
        "properties": {"total": {"type": "number", "minimum": 0}, "tax": {"type": "number"}},
        "required": ["total"],
    });
    assert_eq!(chats[2]["format"], schema);
}

#[test]
fn any_server_that_speaks_the_openai_api_will_do() {
    let said = |text: &str| (200, json!({"choices": [{"message": {"content": text}}]}));
    let (at, told) = server(vec![(200, json!({"data": [{"id": "local-1"}]})), said("Blue.")]);
    let desk = Desk::new().with("MONTY_VLM_URL", &format!("{at}/v1/"));
    desk.prints("print(image(\"a.ppm\").ask(\"what colour\"))", "Blue.");
    assert_eq!(told.recv().unwrap().0, "/v1/models");
    let (path, body) = told.recv().unwrap();
    assert_eq!((path.as_str(), &body["model"]), ("/v1/chat/completions", &json!("local-1")));
    let parts = &body["messages"][0]["content"];
    assert_eq!(parts[0], json!({"type": "text", "text": "what colour"}));
    assert!(parts[1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
}

#[test]
fn a_server_that_cannot_answer_says_what_to_do() {
    let ask = "print(Model.ask(\"why\", \"\"))";
    let gone = Desk::new().with("MONTY_VLM_URL", "http://127.0.0.1:9/v1");
    gone.fails(ask, "cannot list models at http://127.0.0.1:9/v1");
    gone.with("MONTY_VLM", "m").fails(ask, "cannot reach the model server at http://127.0.0.1:9/v1");
    let (at, _told) = server(vec![VERSION, (404, json!({"error": "model 'big' not found"}))]);
    let desk = Desk::new().with("OLLAMA_HOST", &at).with("MONTY_VLM", "big");
    desk.fails(ask, "ollama refused the request: model 'big' not found\n  try: ollama pull big");
    let (at, _told) = server(vec![VERSION, ollama("{\"total\": ")]);
    let desk = Desk::new().with("OLLAMA_HOST", &at);
    desk.fails("type T = {total: num}\nprint(image(\"a.ppm\").ask(T))", "the model returned invalid JSON: {\"total\":");
}

// ---- setup ------------------------------------------------------------

#[test]
fn setup_builds_a_runtime_that_answers() {
    // Keep host installations of uv and ffmpeg out of both setup checks.
    let desk = Desk::new().with("PATH", "bin");
    let (fine, said) = desk.cli(&["setup"]);
    assert!(!fine && said.contains("monty setup needs uv") && said.contains("try: "), "{said}");
    assert!(!desk.dir.join(".local").exists());

    // Stands in for uv, and for the Python it would install.
    let python = r#"while read -r line; do
  case "$line" in
    *hello*) echo '{"id":1,"result":{"models":{}}}' ;;
    *) echo '{"id":2,"result":{"text":"read in '${PWD##*/}'"}}' ;;
  esac
done"#;
    desk.script("python", python);
    let home = desk.dir.display().to_string();
    desk.script("bin/uv", &format!("echo \"uv $@\"; /bin/mkdir -p .venv/bin && /bin/cp {home}/python .venv/bin/python\n"));
    let (fine, said) = desk.cli(&["setup"]);
    assert!(fine && said.contains("uv sync") && said.contains("models         ok"), "{said}");
    assert!(said.contains("ffmpeg         missing"), "{said}");
    let runtime = desk.dir.join(".local/share/monty/runtime");
    assert!(std::fs::read_to_string(runtime.join("pyproject.toml")).unwrap().contains("open_clip_torch"));

    // A worker from another version of monty is brought up to date.
    std::fs::write(runtime.join("worker.py"), "old").unwrap();
    desk.prints("print(image(\"a.ppm\").text())", "read in runtime");
    assert!(std::fs::read_to_string(runtime.join("worker.py")).unwrap().contains("def transcribe"));

    desk.script("bin/uv", "echo 'no network' >&2; exit 2\n");
    let (fine, said) = desk.cli(&["setup"]);
    assert!(!fine && said.contains("no network") && said.contains("uv sync failed"), "{said}");
}
