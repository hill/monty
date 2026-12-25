# HTTP, from the socket to the page.
#
#     use "http"
#
#     let app = http.app([
#       http.route("GET /", fn(r: http.Request) => http.text("hello")),
#       http.route("GET /users/{id}", fn(r: http.Request) => http.json(find(r.param("id") ?? ""))),
#       http.files("/static", "public"),
#     ])
#     http.serve(8080, app)
#
#     http.fetch("https://api.example/users/1") as User
#
# An app is a function from a request to a response, so it nests in another
# app, runs in a test with no socket, and is what `@derive(Http)` writes.

## A name and a value, which is all a header or a query is.
type Pair = {
  name: str,
  value: str,
}

## One request. Header names are in lower case, and [params] are the parts of
## the path the route named.
type Request = {
  body: str,
  headers: Pair[],
  method: str,
  params: Pair[],
  path: str,
  query: Pair[],
}

## A body that is not text, which is a file or a stream of events.
native type Source

## One response, whether a server gives it or a client gets it.
type Response = {
  body: str,
  headers: Pair[],
  source: Source?,
  status: num,
}

# ---- reading a request ---------------------------------------------

## A header of a request or a response, whatever its case.
native fn header[M](message: M, name: str) -> str?

## A part of the path that the route named, as in `/users/{id}`.
native fn param(request: Request, name: str) -> str?

## A value from the query string.
native fn query(request: Request, name: str) -> str?

## A cookie the visitor sent back.
native fn cookie(request: Request, name: str) -> str?

## A field of a submitted form.
native fn form(request: Request, name: str) -> str?

## Whether another site made the visitor's browser send this. A GET never
## counts, so a GET should change nothing. An app that knows its visitors by
## where they are, or by a cookie, refuses these. `@derive(Http)` already does.
##
##     if http.cross_site(r) { return http.error(403, "that came from another site") }
native fn cross_site(request: Request) -> bool

## The named values of a request, gathered from its path, its query and its
## form, each read as str, num, bool, dur or json. A kind of `body` is the
## JSON body. Nothing is checked until `as`, which then lists every issue.
##
##     let found, issues = http.input(r, {id: "num", draft: "body"}) as Edit
native fn input[K](request: Request, kinds: K) -> Json

# ---- responses -----------------------------------------------------

fn _respond(status: num, kind: str, body: str) -> Response {
  return {body: body, headers: [{name: "content-type", value: kind}], source: missing, status: status}
}

## Plain text.
fn text(body: str, status: num = 200) -> Response {
  return _respond(status, "text/plain; charset=utf-8", body)
}

## Any value as JSON.
fn json[T](value: T, status: num = 200) -> Response {
  return _respond(status, "application/json", json_of(value).text())
}

## A value as JSON, or a 404 when it is missing.
fn found[T](value: T?, status: num = 200) -> Response {
  if value == missing {
    return _respond(404, "application/json", "null")
  }
  return json(value, status)
}

## Done, with nothing to say about it.
fn empty() -> Response {
  return {body: "", headers: [], source: missing, status: 204}
}

## An error a visitor can act on.
fn error(status: num, message: str) -> Response {
  return json({error: message}, status)
}

## A 400 that lists what did not fit, from the issues of an `as`.
fn invalid(issues: {message: str, path: str}[]) -> Response {
  return json({error: "the request does not fit", issues: issues}, 400)
}

## Send the visitor to another page. The browser makes a new GET, which is
## what should follow a form. A page of this site starts with one `/`. Anything
## else stops the program unless [away] is true, so that an address a visitor
## chose cannot send others somewhere they do not expect.
fn redirect(to: str, away: bool = false) -> Response {
  # Browsers drop a tab, and read a backslash as a slash.
  let seen = to.replace("\t", "").replace("\\", "/")
  if not away and (not seen.starts_with("/") or seen.starts_with("//")) {
    fail("${to} is not a page of this site, so a redirect to it needs away: true")
  }
  return empty() |> _status(303) |> with_header("location", to)
}

fn _status(response: Response, status: num) -> Response {
  return {...response, status: status}
}

## The response with a header set, replacing any it had of that name.
native fn with_header(response: Response, name: str, value: str) -> Response

## The response with a cookie that no script can read and no other site can
## send. It lasts until the browser closes unless [age] says longer. Turn
## [secure] off only to try something without TLS.
native fn with_cookie(response: Response, name: str, value: str, age: dur? = missing, secure: bool = true) -> Response

# ---- events --------------------------------------------------------

## The items of a stream as server-sent events, each one JSON. The program
## has one thread, so a stream that waits holds up every other visitor. Use
## a [room] to send events when something happens.
fn feed[T](items: Stream[T]) -> Response {
  return _events(_feed(fn() -> str? { let next = items.take(1).collect().first() if next == missing { return missing } return json_of(next).text() }))
}

fn _events(source: Source) -> Response {
  let headers = [{name: "content-type", value: "text/event-stream"}, {name: "cache-control", value: "no-cache"}]
  return {body: "", headers: headers, source: source, status: 200}
}

native fn _feed(pull: fn() -> str?) -> Source

## A place where visitors listen for what the program has to say.
native type Room

## An empty room.
##
##     let chat = http.room()
##     http.route("GET /chat", fn(r: http.Request) => chat.subscribe())
##     chat.publish({from: "Ada", text: "hello"})
native fn room() -> Room

## Send a value to everyone listening, and return how many that was.
native fn publish[T](room: Room, value: T) -> num

native fn _subscribe[T](room: Room, first: T?) -> Source

## The response that joins a visitor to a room. They hear [first] straight
## away, so a screen that connects late still starts from the present.
fn subscribe[T](room: Room, first: T? = missing) -> Response {
  return _events(_subscribe(room, first))
}

# ---- routes --------------------------------------------------------

## A pattern and what answers it.
type Route = {
  answer: fn(Request) -> Response,
  pattern: str,
}

## A method and a path. `{id}` fills one segment and `{path...}` takes the
## rest. The most exact route wins, whatever order they come in.
fn route(pattern: str, answer: fn(Request) -> Response) -> Route {
  return {answer: answer, pattern: pattern}
}

## Every request below [prefix] handed to another app, which sees the path
## without it.
fn mount(prefix: str, answer: fn(Request) -> Response) -> Route {
  # Counted in segments, since a request may encode the letters of a prefix.
  let depth = len(prefix.split("/"))
  let inner = fn(r: Request) -> Response => answer({...r, path: "/" + r.path.split("/")[depth:].join("/")})
  return {answer: inner, pattern: "* ${prefix}/{rest...}"}
}

## The files in a directory. Nothing outside [root] is ever served, and
## neither is a name that starts with a dot.
fn files(prefix: str, root: str) -> Route {
  let answer = fn(r: Request) -> Response { let source = _file(root, param(r, "path") ?? "") if source == missing { return error(404, "there is nothing here") } return {body: "", headers: [], source: source, status: 200} }
  return {answer: answer, pattern: "GET ${prefix}/{path...}"}
}

native fn _file(root: str, path: str) -> Source? needs { Fs }

native fn _find(request: Request, patterns: str[]) -> {allow: str, at: num, params: Pair[]}

## Answers one request with the route that fits it.
fn dispatch(request: Request, routes: Route[]) -> Response {
  let hit = _find(request, routes.map(fn(r: Route) => r.pattern))
  if hit.at >= 0 {
    let chosen = routes[hit.at]
    return chosen.answer({...request, params: hit.params})
  }
  if hit.allow != "" {
    return error(405, "this address takes ${hit.allow}") |> with_header("allow", hit.allow)
  }
  return error(404, "there is nothing here")
}

## Routes as one app.
fn app(routes: Route[]) -> fn(Request) -> Response {
  return fn(r: Request) -> Response => dispatch(r, routes)
}

native fn _pairs(query: str) -> Pair[]

## A request made up for a test, as a client that sends JSON would make it.
##
##     app(http.request("GET", "/users/1")).status
fn request(method: str, path: str, body: Json = json_of(missing)) -> Request {
  let parts = path.split("?")
  let sent = if body.kind() == "null" { "" } else { body.text() }
  let headers = [{name: "content-type", value: "application/json"}]
  return {body: sent, headers: headers, method: method, params: [], path: parts[0], query: _pairs(parts[1:].join("?"))}
}

# ---- serving -------------------------------------------------------

## A server that is running beside the program.
native type Server

## Serve an app until ctrl-c, which lets the requests in hand finish. Only
## this machine can reach it unless [host] says otherwise, and `0.0.0.0` opens
## it to the network. A body over [max_body] bytes is refused.
##
## A server only this machine can reach answers only to requests for localhost,
## so that a page elsewhere cannot borrow the visitor's browser to read it.
## Behind a proxy on the same machine, put the public name in [names].
native fn serve(port: num, answer: fn(Request) -> Response, host: str = "127.0.0.1", max_body: num = 10_000_000, names: str[] = []) -> nil needs { Net }

## Start a server and carry on. It answers whenever the program is waiting on
## a call of its own, or in [run]. Port 0 picks a free one.
##
##     let server = http.start(0, app)
##     http.get("${server.url()}/users/1")
native fn start(port: num, answer: fn(Request) -> Response, host: str = "127.0.0.1", max_body: num = 10_000_000, names: str[] = []) -> Server needs { Net }

## Give the program over to a server until ctrl-c or [stop].
native fn run(server: Server) -> nil needs { Net }

## Let the requests in hand finish, then close.
native fn stop(server: Server) -> nil

## The address of a server.
native fn url(server: Server) -> str

# ---- pages ---------------------------------------------------------

## Markup. A `str` turns into it only by being escaped.
native type Html

## An element. The attributes are a record, where `true` writes a bare
## attribute and `missing` or `false` leaves it out. The children are text,
## a number, an element, or a list of either kind.
##
##     http.el("ul", {class: "names"}, users.map(fn(u: User) => http.el("li", {}, u.name)))
native fn el[A, C](tag: str, attributes: A, children: C) -> Html

## Text as markup, for a list that mixes it with elements.
native fn escape(text: str) -> Html

## Markup written by hand. Nothing in it is escaped, so nothing in it may
## come from a visitor.
native fn raw(markup: str) -> Html

## The markup as text.
native fn markup(node: Html) -> str

native fn _document(title: str, body: Html[], head: Html[]) -> Html

## A piece of markup as a response.
fn html(node: Html, status: num = 200) -> Response {
  return _respond(status, "text/html; charset=utf-8", markup(node))
}

## A whole page as a response. What goes in [head] is for styles and scripts.
fn page(title: str, body: Html[], head: Html[] = [], status: num = 200) -> Response {
  return html(_document(title, body, head), status)
}

# ---- asking --------------------------------------------------------

native fn _send(method: str, url: str, headers: Pair[], body: str, timeout: dur) -> Response needs { Net }

## One exchange with everything spelt out. A status that is not a success is
## data, not a failure, so look at [ok].
fn send(method: str, url: str, body: str = "", headers: Pair[] = [], timeout: dur = 30s) -> Response {
  return _send(method, url, headers, body, timeout)
}

## GET an address.
fn get(url: str, headers: Pair[] = [], timeout: dur = 30s) -> Response {
  return _send("GET", url, headers, "", timeout)
}

## POST a value as JSON.
fn post[T](url: str, value: T, headers: Pair[] = [], timeout: dur = 30s) -> Response {
  let kind = [{name: "content-type", value: "application/json"}]
  return _send("POST", url, kind + headers, json_of(value).text(), timeout)
}

## Whether a response is a success.
fn ok(response: Response) -> bool {
  return response.status >= 200 and response.status < 300
}

## Call a JSON service and give back what it answers. Anything but a success
## stops the program with what the service said about it.
native fn call(method: str, url: str, body: Json = json_of(missing), headers: Pair[] = [], timeout: dur = 30s) -> Json needs { Net }

## GET an address that answers with JSON.
##
##     http.fetch("https://api.example/users/1") as User
fn fetch(url: str, headers: Pair[] = [], timeout: dur = 30s) -> Json {
  return call("GET", url, json_of(missing), headers, timeout)
}

native type _Lines

native fn _open(method: str, url: str, headers: Pair[], body: str, timeout: dur, idle: dur?) -> _Lines needs { Net }

native fn _line(lines: _Lines) -> str?

native fn _event(lines: _Lines) -> str?

## The lines of a body as they arrive. The body is never held whole, and may
## never end. A silence longer than [idle] stops the program.
fn lines(url: str, headers: Pair[] = [], timeout: dur = 30s, idle: dur? = missing) -> Stream[str] {
  let body = _open("GET", url, headers, "", timeout, idle)
  while true {
    let line = _line(body)
    if line == missing {
      break
    } else {
      yield line
    }
  }
}

## The data of each server-sent event at an address, as it arrives. Going
## [idle] without one stops the program, even while the server says it is still
## there. `idle: missing` waits for good.
fn events(url: str, headers: Pair[] = [], idle: dur? = 60s) -> Stream[str] {
  let body = _open("GET", url, [{name: "accept", value: "text/event-stream"}] + headers, "", 30s, idle)
  while true {
    let data = _event(body)
    if data == missing {
      break
    }
    yield data
  }
}

## Save what is at an address to a file, returning its size in bytes.
native fn download(url: str, path: str, headers: Pair[] = [], timeout: dur = 30s) -> num needs { Fs, Net }

## A value made safe for one segment of an address.
##
##   encode("a b/é")  #=> "a%20b%2F%C3%A9"
native fn encode[T](value: T) -> str

## The query string for a record, with missing fields left out.
##
##   search({q: "tea & cake", page: 2})  #=> "?q=tea%20%26%20cake&page=2"
native fn search[T](values: T) -> str

# ---- tests ---------------------------------------------------------

fn _demo() -> fn(Request) -> Response {
  let inner = app([route("GET /ping", fn(r: Request) => text("pong"))])
  return app([
    route("GET /", fn(r: Request) => page("Home", [el("p", {}, "1 < 2")])),
    route("GET /hello/{name}", fn(r: Request) => text("hello ${param(r, "name") ?? "you"}")),
    route("GET /hello/ada", fn(r: Request) => text("countess")),
    route("POST /echo", fn(r: Request) => json(input(r, {body: "body"}))),
    mount("/api", inner),
  ])
}

test "the most exact route answers" for {path, want} in [
  {path: "/hello/bob", want: "hello bob"},
  {path: "/hello/a%20b", want: "hello a b"},
  {path: "/hello/ada", want: "countess"},
  {path: "/api/ping", want: "pong"},
] {
  let answer = _demo()
  assert answer(request("GET", path)).body == want
}

test "an unknown path is a 404 and an unknown method a 405" {
  let answer = _demo()
  assert answer(request("GET", "/nope")).status == 404
  let refused = answer(request("GET", "/echo"))
  assert refused.status == 405
  assert header(refused, "Allow") == "POST"
}

test "text in a page is escaped" {
  let answer = _demo()
  assert "<p>1 &lt; 2</p>" in answer(request("GET", "/")).body
  assert markup(el("a", {href: "/x", title: "\"hi\""}, "go")) == "<a href=\"/x\" title=\"&quot;hi&quot;\">go</a>"
}

test "markup that would run a value is refused" {
  assert fails {
    el("a", {href: "javascript:alert(1)"}, "go")
  }
}

test "a header cannot carry a second one" {
  assert fails {
    with_header(text("hi"), "x-name", "a\r\nset-cookie: b=c")
  }
}

test "a server answers its own program" {
  let server = start(0, _demo())
  assert get("${url(server)}/hello/bob").body == "hello bob"
  assert call("POST", "${url(server)}/echo", json_of({n: 1})).text() == "{\"body\": {\"n\": 1}}"
  stop(server)
}

fn _three() -> Stream[num] {
  for n in range(3) {
    yield n
  }
}

test "a room greets a visitor and then speaks to them" {
  let chat = room()
  let server = start(0, app([route("GET /chat", fn(r: Request) => subscribe(chat, "welcome"))]))
  let heard: str[] = []
  for event in events("${url(server)}/chat").take(2) {
    heard.push(event)
    publish(chat, "hello")
  }
  assert heard == ["\"welcome\"", "\"hello\""]
  assert subscribe(chat).status == 200
  stop(server)
}

test "a stream arrives as events" {
  let server = start(0, app([route("GET /count", fn(r: Request) => feed(_three()))]))
  assert events("${url(server)}/count").collect() == ["0", "1", "2"]
  stop(server)
}

test "a visitor is kept on this site" for to in [
  "https://evil.example",
  "//evil.example",
  "/\\evil.example",
  "/\t/evil.example",
  "evil",
  "",
] {
  assert fails {
    redirect(to)
  }
}

test "a redirect goes where it is told" {
  assert header(redirect("/a?to=//b"), "location") == "/a?to=//b"
  assert header(redirect("https://example.org", away: true), "location") == "https://example.org"
}

test "a mounted app sees the path below its prefix" for {asked, seen} in [
  {asked: "/a/b/x", seen: "/x"},
  {asked: "/a/b", seen: "/"},
  {asked: "/%61/b/x", seen: "/x"},
] {
  let outer = app([mount("/a/b", fn(r: Request) => text(r.path))])
  assert outer(request("GET", asked)).body == seen
}

fn _from(method: str, name: str, value: str) -> bool {
  let headers = [{name: "host", value: "a.example"}, {name: name, value: value}]
  return cross_site({...request(method, "/"), headers: headers})
}

test "a request another site made is told apart" {
  assert _from("POST", "sec-fetch-site", "cross-site")
  assert _from("DELETE", "sec-fetch-site", "same-site")
  assert not _from("POST", "sec-fetch-site", "same-origin")
  assert not _from("POST", "sec-fetch-site", "none")
  assert not _from("GET", "sec-fetch-site", "cross-site")
  assert _from("POST", "origin", "https://evil.example")
  assert _from("POST", "origin", "null")
  assert not _from("POST", "origin", "https://a.example")
  assert not cross_site(request("POST", "/"))
}

test "waiting for an event that never comes ends" {
  let chat = room()
  let server = start(0, app([route("GET /chat", fn(r: Request) => subscribe(chat))]))
  assert fails {
    events("${url(server)}/chat", idle: 0.2s).collect()
  }
  stop(server)
}
