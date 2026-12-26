//! What a front end can learn of a picture, a recording or a film.

use monty_vm::{encoded, media, Evidence, Kind, Medium, Program, Rich, Status, Value};
use std::path::Path;

fn value(p: &mut Program, source: &str) -> Value {
    match p.run(source) {
        Ok(v) => v.unwrap(),
        Err(stop) => panic!("{source}\n{stop}"),
    }
}

/// One test, because the fake models are asked for through the environment,
/// which every test in a process shares.
#[test]
fn a_front_end_can_show_what_a_program_holds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    std::env::set_current_dir(&root).unwrap();
    let cache = std::env::temp_dir().join(format!("monty-media-{}", std::process::id()));
    // Safety: no other thread of this process reads the environment.
    unsafe {
        std::env::set_var("MONTY_FAKE", "1");
        std::env::set_var("XDG_CACHE_HOME", &cache);
    }
    let mut p = Program::new(None, monty_std::PACKAGES);

    let bus = value(&mut p, "image(\"examples/bus.jpg\")");
    let shown = media(&bus).unwrap();
    assert_eq!((shown.kind, shown.name.as_str()), (Kind::Image, "bus.jpg"));
    assert_eq!(shown.path, Some(root.join("examples/bus.jpg")));
    assert_eq!((shown.size, shown.area), (Some([810, 1080]), None));
    let file = encoded(&bus).unwrap().unwrap();
    assert_eq!((file.mime, file.bytes), ("image/jpeg", std::fs::read("examples/bus.jpg").unwrap()));

    let hit = value(&mut p, "image(\"examples/bus.jpg\").find(\"person\")[0]");
    let shown = media(&hit).unwrap();
    assert_eq!((shown.kind, shown.area), (Kind::Region, Some([10, 20, 110, 220])));
    assert_eq!(shown.label.as_deref(), Some("person"));
    assert_eq!(shown.evidence, Some(Evidence::Probability { p: 0.9, via: "fake".into() }));
    // A region is cut to its box, which no file on disk holds.
    let file = encoded(&hit).unwrap().unwrap();
    assert_eq!((file.mime, &file.bytes[..4]), ("image/png", &b"\x89PNG"[..]));

    let said = media(&value(&mut p, "audio(\"examples/call.m4a\")[1s:3s].text()")).unwrap();
    assert_eq!((said.kind, said.span), (Kind::Transcript, Some((1.0, Some(3.0)))));
    assert_eq!(said.text.as_deref(), Some("hello world the budget is fine"));
    // Words count from the start of the file, so a player can seek to one.
    assert_eq!((said.words[1].word.as_str(), said.words[1].start), ("world", 2.0));

    assert!(media(&Value::Num(1.0)).is_none());
    assert!(encoded(&Value::Num(1.0)).unwrap().is_none());

    let events: Vec<_> = p.take_events().into_iter().map(|e| (e.operation, e.model, e.status)).collect();
    assert_eq!(
        events,
        [("detect", "fake-1".to_string(), Status::Computed), ("transcribe", "fake-1".into(), Status::Computed)]
    );
    value(&mut p, "image(\"examples/bus.jpg\").find(\"person\")");
    let again = p.take_events();
    assert_eq!((again.len(), again[0].status, again[0].input.len()), (1, Status::Cached, 12));
    // Boxes on one picture are drawn on it together.
    let hits = value(&mut p, "let bus = image(\"examples/bus.jpg\")\nbus.find(\"person\") + bus.find(\"person\")");
    let Some(Rich::Image(drawn)) = p.machine().show(&hits).rich else { panic!("no picture") };
    assert_eq!((drawn.width, drawn.height, drawn.mime), (810, 1080, "image/jpeg"));
    assert_eq!(drawn.regions[0].area, [10.0, 20.0, 110.0, 220.0]);
    assert!(drawn.regions.len() >= 2);
    let cut = value(&mut p, "[bus[0:4, 0:3], bus[0:2, 0:2]]");
    let Some(Rich::Gallery(cut)) = p.machine().show(&cut).rich else { panic!("no gallery") };
    assert_eq!((cut[0].width, cut[0].height, cut[0].mime), (4, 3, "image/png"));
    let clips = value(&mut p, "video(\"examples/street.mp4\").find(\"bus\")");
    let Some(Rich::Player(film)) = p.machine().show(&clips).rich else { panic!("no film") };
    assert!(film.medium == Medium::Video && !film.clips.is_empty() && film.path.ends_with("street.mp4"));
    let call = value(&mut p, "audio(\"examples/call.m4a\")[1s:3s].text()");
    let Some(Rich::Player(call)) = p.machine().show(&call).rich else { panic!("no player") };
    assert_eq!((call.medium, call.start, call.end, call.words[1].label.as_str()), (Medium::Audio, 1.0, Some(3.0), "world"));
    let _ = std::fs::remove_dir_all(&cache);
}
