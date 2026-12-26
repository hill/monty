use super::*;
use crate::wire::tests::{as_json, TestHost};
use serde_json::json as j;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn text(s: &str) -> Value {
    Value::str(s)
}

fn answer(status: u16, headers: &[(&str, &str)], body: &str) -> Value {
    let headers: Pairs = headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    response_value(status, &headers, body)
}

fn with_source(source: Value) -> Value {
    record([("body", text("")), ("headers", Value::list(vec![])), ("source", source), ("status", Value::Num(200.0))])
}

/// A small app, and a function that counts to three for `/count`.
fn host() -> TestHost {
    let mut left = 3;
    let mut seen = 0;
    TestHost::calling(move |_, args| {
        let Some(request) = args.first() else {
            left -= 1;
            return Ok(if left < 0 { Value::Missing } else { text(&left.to_string()) });
        };
        seen += 1;
        let path = text_field(request, "path")?;
        let sent = text_field(request, "body")?;
        Ok(match path.as_str() {
            "/echo" => answer(200, &[("x-seen", &seen.to_string())], &format!("{} {sent}", text_field(request, "method")?)),
            "/json" => answer(200, &[], &to_json(&input(&mut TestHost::new(), &[request.clone(), record([("body", text("body"))])])?)?.to_string()),
            "/split" => answer(200, &[("x-a", "1\r\nx-b: 2")], ""),
            "/count" => with_source(feed(&mut TestHost::new(), &[Value::Nil])?),
            "/away" => answer(302, &[("location", "/echo")], ""),
            "/loop" => answer(302, &[("location", "/loop")], ""),
            "/none" => answer(404, &[], "null"),
            "/bad" => answer(400, &[], "{\"error\":\"no\",\"issues\":[{\"path\":\"id\",\"message\":\"missing\"}]}"),
            _ => return fail("the reason stays on this side"),
        })
    })
}

fn begin(host: &str, max: usize) -> Value {
    let args = [Value::Num(0.0), Value::Nil, text(host), Value::Num(max as f64), Value::list(vec![text("app.example")])];
    start(&mut TestHost::new(), &args).unwrap()
}

/// Sends raw bytes and gives back all that came before the server hung up.
fn raw(app: &mut TestHost, server: &Value, bytes: &[u8]) -> String {
    let at = server.downcast::<Handle>().unwrap().0.url().replace("http://", "");
    let bytes = bytes.to_vec();
    server::while_serving(app, move || {
        let mut s = TcpStream::connect(at).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(&bytes).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    })
    .unwrap()
}

fn ask(app: &mut TestHost, method: &str, server: &Value, path: &str, body: &str) -> Result<Value> {
    let at = server.downcast::<Handle>().unwrap().0.url() + path;
    client::send(app, &[text(method), text(&at), Value::list(vec![]), text(body), Value::Dur(5.0)])
}

#[test]
fn one_connection_carries_many_requests() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let two = "GET /echo HTTP/1.1\r\nHost: localhost\r\n\r\nPOST /echo HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
    let out = raw(app, &server, two.as_bytes());
    assert_eq!(out.matches("HTTP/1.1 200 OK").count(), 2, "{out}");
    assert!(out.contains("GET ") && out.ends_with("POST abcde"), "{out}");
    assert!(out.contains("connection: keep-alive") && out.contains("connection: close"));
    stop(app, &[server]).unwrap();
}

#[test]
fn a_request_the_server_will_not_read_is_answered_and_dropped() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 10));
    let mut status = |bytes: &str| raw(app, &server, bytes.as_bytes()).split(' ').nth(1).unwrap_or("none").to_string();
    assert_eq!(status("POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 11\r\n\r\nhello world"), "413");
    assert_eq!(status("POST /echo HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\nff\r\n"), "413");
    assert_eq!(status("POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n"), "400");
    assert_eq!(status("nonsense\r\n\r\n"), "400");
    assert_eq!(status(&format!("GET /echo HTTP/1.1\r\nHost: localhost\r\nX: {}\r\n\r\n", "a".repeat(40_000))), "431");
    stop(app, &[server]).unwrap();
}

#[test]
fn a_failure_is_a_500_that_keeps_its_reason() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    for path in ["/boom", "/split"] {
        let reply = as_json(&ask(app, "GET", &server, path, "").unwrap());
        assert_eq!(reply["status"], 500, "{path}");
        assert_eq!(reply["body"], "{\"error\":\"something went wrong\"}");
    }
    stop(app, &[server]).unwrap();
}

#[test]
fn a_client_follows_redirects_so_far() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    assert_eq!(as_json(&ask(app, "GET", &server, "/away", "").unwrap())["body"], "GET ");
    assert!(ask(app, "GET", &server, "/loop", "").err().unwrap().message.contains("redirects more than 5"));
    assert_eq!(as_json(&ask(app, "HEAD", &server, "/echo", "").unwrap())["body"], "");
    stop(app, &[server]).unwrap();
}

#[test]
fn a_call_speaks_json_both_ways() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let at = server.downcast::<Handle>().unwrap().0.url();
    let mut call = |path: &str, body: Json| {
        client::call(app, &[text("POST"), text(&format!("{at}{path}")), json(body), Value::list(vec![]), Value::Dur(5.0)])
    };
    assert_eq!(as_json(&call("/json", j!({"n": 1})).unwrap()), j!({"body": {"n": 1}}));
    assert_eq!(as_json(&call("/none", Json::Null).unwrap()), Json::Null);
    let e = call("/bad", Json::Null).err().unwrap();
    assert!(e.message.ends_with("answered 400: no\n  id: missing"), "{e}");
    stop(app, &[server]).unwrap();
}

#[test]
fn a_feed_ends_when_its_stream_does() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let at = server.downcast::<Handle>().unwrap().0.url() + "/count";
    let lines = client::open(app, &[text("GET"), text(&at), Value::list(vec![]), text(""), Value::Dur(5.0)]).unwrap();
    let mut got = Vec::new();
    while let Value::Str(line) = client::line(app, &[lines.clone()]).unwrap() {
        got.push(line.as_str().to_string());
    }
    assert_eq!(got.join("|"), "data: 2||data: 1||data: 0|");
    stop(app, &[server]).unwrap();
}

#[test]
fn a_stopped_server_answers_nobody() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    ask(app, "GET", &server, "/echo", "").unwrap();
    let began = std::time::Instant::now();
    stop(app, &[server.clone()]).unwrap();
    assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
    assert!(ask(app, "GET", &server, "/echo", "").is_err());
}

#[test]
fn a_client_refuses_what_would_break_the_request() {
    let app = &mut host();
    let mut why = |url: &str, name: &str, value: &str| {
        let headers = pairs_value(&[(name.to_string(), value.to_string())]);
        client::send(app, &[text("GET"), text(url), headers, text(""), Value::Dur(1.0)]).err().unwrap().message
    };
    assert!(why("http://127.0.0.1:1/", "x-a", "1\r\nx-b: 2").contains("would break the request"));
    assert!(why("file:///etc/passwd", "x-a", "1").contains("not a web address"));
    assert!(why("http://127.0.0.1:1/", "x-a", "1").contains("GET http://127.0.0.1:1/"));
}

#[test]
fn a_room_reaches_everyone_in_it() {
    let host = &mut TestHost::new();
    let chat = room(host, &[]).unwrap();
    let join = || {
        let source = subscribe(&mut TestHost::new(), &[chat.clone(), text("welcome")]).unwrap();
        match answer_of(&with_source(source)).unwrap().0 {
            Answer::Events { from, here, .. } => (from, here),
            _ => panic!("a room answers with events"),
        }
    };
    let (a, b) = (join(), join());
    let mut say = |v: Value| publish(host, &[chat.clone(), v]).unwrap().as_num().unwrap();
    assert_eq!(say(text("hi\n")), 2.0);
    assert_eq!(a.0.recv().unwrap(), "data: \"welcome\"\n\n");
    assert_eq!(a.0.recv().unwrap(), "data: \"hi\\n\"\n\n");
    drop(b);
    assert_eq!(say(Value::Num(1.0)), 1.0);
}

#[test]
fn input_gathers_and_a_foreign_form_cannot_post_json() {
    let request = |kind: &str, body: &str| {
        let mut r = Request { path: "/".into(), body: body.into(), ..Request::default() };
        r.query = pairs("id=7&tag=a&tag=b&name=");
        r.headers = vec![("content-type".into(), kind.into())];
        request_value(&r)
    };
    let read = |r: Value, kinds: &[(&str, &str)]| {
        let names: Vec<&str> = kinds.iter().map(|(n, _)| *n).collect();
        let kinds = kinds.iter().map(|(_, k)| text(k)).collect();
        let kinds = Value::record(&monty_vm::value::Shape::new(&names), kinds);
        as_json(&input(&mut TestHost::new(), &[r, kinds]).unwrap())
    };
    let all = read(request("application/json; charset=utf-8", "{\"a\":1}"), &[("id", "num"), ("tag", "str[]"), ("name", "str?"), ("user", "body"), ("no", "num")]);
    assert_eq!(all, j!({"id": 7, "tag": ["a", "b"], "name": null, "user": {"a": 1}, "no": null}));
    assert!(read(request("text/plain", "{\"a\":1}"), &[("user", "body")])["user"].is_string());
    assert!(read(request("application/json", "{"), &[("user", "body")])["user"].is_string());
    let form = request("application/x-www-form-urlencoded", "title=a+b&done=true");
    assert_eq!(read(form, &[("title", "str"), ("done", "bool")]), j!({"title": "a b", "done": true}));
}

#[test]
fn a_cookie_is_shut_away_from_scripts() {
    let host = &mut TestHost::new();
    let plain = answer(200, &[("x-a", "1")], "");
    let set = with_cookie(host, &[plain, text("id"), text("a;b"), Value::Dur(60.0), Value::Bool(true)]).unwrap();
    let cookie = header(host, &[set, text("Set-Cookie")]).unwrap();
    assert_eq!(cookie.as_str().unwrap(), "id=a%3Bb; Path=/; HttpOnly; SameSite=Lax; Max-Age=60; Secure");
}

#[test]
fn search_leaves_out_what_is_missing() {
    let host = &mut TestHost::new();
    let values = record([("q", text("a&b")), ("page", Value::Num(2.0)), ("none", Value::Missing), ("tag", Value::list(vec![text("x"), text("y")]))]);
    assert_eq!(search(host, &[values]).unwrap().as_str().unwrap(), "?q=a%26b&page=2&tag=x&tag=y");
    assert_eq!(search(host, &[Value::Missing]).unwrap().as_str().unwrap(), "");
}

#[test]
fn a_chunk_line_two_readers_would_split_differently_is_refused() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let head = "POST /echo HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
    for size in ["1;a\nb", "1;a\rb", " 1", "+1", "0x1", "1 "] {
        let out = raw(app, &server, format!("{head}{size}\r\na\r\n0\r\n\r\n").as_bytes());
        assert!(out.starts_with("HTTP/1.1 400"), "{size:?} {out}");
    }
    stop(app, &[server]).unwrap();
}

#[test]
fn a_cookie_is_not_mistaken_for_one_with_a_longer_name() {
    let sent = |header: &str| {
        let request = request_value(&Request { headers: vec![("cookie".into(), header.into())], ..Request::default() });
        cookie(&mut TestHost::new(), &[request, text("__Host-id")]).unwrap()
    };
    assert_eq!(sent("a=1; __Host-id=x%20y").as_str().unwrap(), "x y");
    for odd in ["\u{a0}__Host-id=evil", "\u{2000}__Host-id=evil", "\u{85}__Host-id=evil"] {
        assert!(matches!(sent(odd), Value::Missing), "{odd:?}");
    }
}

/// A page elsewhere can point its own name at this machine, and then reads
/// whatever a server here says to it.
#[test]
fn a_server_for_this_machine_answers_only_to_its_names() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let mut status = |name: &str| {
        let out = raw(app, &server, format!("GET /echo HTTP/1.1\r\nHost: {name}\r\nConnection: close\r\n\r\n").as_bytes());
        out.split(' ').nth(1).unwrap_or("none").to_string()
    };
    for ours in ["localhost", "localhost:80", "127.0.0.1:9", "[::1]:80", "app.localhost", "LOCALHOST", "localhost.", "app.example:443"] {
        assert_eq!(status(ours), "200", "{ours}");
    }
    for theirs in ["evil.example", "evil.example:80", "localhost.evil.example", "127.0.0.1.evil.example", "", "192.168.0.9"] {
        assert_eq!(status(theirs), "421", "{theirs}");
    }
    stop(app, &[server]).unwrap();
}

#[test]
fn a_room_forgets_who_left() {
    let host = &mut TestHost::new();
    let chat = room(host, &[]).unwrap();
    for _ in 0..1000 {
        let source = subscribe(host, &[chat.clone(), Value::Missing]).unwrap();
        drop(answer_of(&with_source(source)).unwrap());
    }
    assert!(chat.downcast::<Room>().unwrap().0.borrow().len() < 10);
    assert_eq!(publish(host, &[chat, text("hi")]).unwrap().as_num().unwrap(), 0.0);
}

/// A server of one answer, whose body is remarks for as long as it is read.
fn only_remarks(gap: Duration) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        let _ = peer.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n");
        while peer.write_all(b": still here\n\n").is_ok() {
            std::thread::sleep(gap);
        }
    });
    url
}

#[test]
fn a_remark_is_not_an_event() {
    let host = &mut TestHost::new();
    let args = [text("GET"), text(&only_remarks(Duration::from_millis(20))), pairs_value(&[]), text(""), Value::Dur(5.0), Value::Dur(0.2)];
    let lines = client::open(host, &args).unwrap();
    let began = std::time::Instant::now();
    let why = client::event(host, &[lines.clone()]).err().unwrap().message;
    assert!(why.contains("no event came for 0.2s"), "{why}");
    assert!(began.elapsed() < Duration::from_secs(2));
    assert!(matches!(client::event(host, &[lines]), Ok(Value::Missing)));
}

#[test]
fn a_redirect_elsewhere_does_not_carry_secrets() {
    let (app, server) = (&mut TestHost::calling(|_, args| {
        let headers = pairs_of(&field(&args[0], "headers")?)?;
        let named = |n: &str| headers.iter().any(|(h, _)| h == n);
        Ok(match text_field(&args[0], "path")?.as_str() {
            "/seen" => answer(200, &[], &format!("{} {}", named("authorization"), named("cookie"))),
            _ => answer(302, &[("location", &headers.iter().find(|(n, _)| n == "x-to").unwrap().1)], ""),
        })
    }), begin("127.0.0.1", 100));
    let at = server.downcast::<Handle>().unwrap().0.url();
    let to = format!("{}/seen", at.replace("127.0.0.1", "localhost"));
    let headers = [("authorization", "Bearer s"), ("cookie", "a=1"), ("x-to", to.as_str())];
    let headers = pairs_value(&headers.map(|(a, b)| (a.to_string(), b.to_string())));
    let got = client::send(app, &[text("GET"), text(&at), headers, text(""), Value::Dur(5.0)]).unwrap();
    assert_eq!(as_json(&got)["body"], "false false");
    stop(app, &[server]).unwrap();
}

#[test]
fn a_segment_cannot_climb_the_path() {
    for bad in [".", ".."] {
        assert!(encode_value(&mut TestHost::new(), &[text(bad)]).is_err(), "{bad}");
    }
}

#[test]
fn a_crowd_of_idle_visitors_shuts_nobody_out() {
    let (app, server) = (&mut host(), begin("127.0.0.1", 100));
    let at = server.downcast::<Handle>().unwrap().0.url().replace("http://", "");
    // Some say nothing and some never finish what they say. Each is let go in
    // turn, the silent ones first, and the last to arrive are still there.
    let crowd = server::while_serving(app, move || {
        let knock = |i: usize| {
            let mut s = TcpStream::connect(&at).unwrap();
            if i.is_multiple_of(2) {
                s.write_all(b"GET /echo HT").unwrap();
            }
            s
        };
        (0..400).map(knock).collect::<Vec<_>>()
    })
    .unwrap();
    for _ in 0..3 {
        let out = raw(app, &server, b"GET /echo HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(out.starts_with("HTTP/1.1 200 OK"), "{out}");
    }
    let mut last = crowd.last().unwrap();
    last.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    assert!(last.read(&mut [0]).is_err(), "it was let go");
    drop(crowd);
    stop(app, &[server]).unwrap();
}
