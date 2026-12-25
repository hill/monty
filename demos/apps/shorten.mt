# A URL shortener. The store is a SQLite table, the API is a service, and the
# short links redirect.
# Run: monty run demos/apps/shorten.mt [port]

use "http"
use "sqlite"
use "sys"

type Address = str where it[:7] == "http://" or it[:8] == "https://"

@derive(Row(key: "code"))
type Link = {
  code: str where len(it) >= 1,
  url: Address,
  visits: num = 0,
}

## Short links.
@derive(Http)
service Links {
  ## Every link, busiest first.
  @get("/links")
  fn list() -> Link[]

  ## Give an address a code.
  @post("/links")
  fn shorten(want: {url: Address}) -> Link

  ## One link.
  @get("/links/{code}")
  fn find(code: str) -> Link?

  ## Count a visit.
  @post("/links/{code}/visits")
  fn visit(code: str) -> Link?
}

# No vowels, so no words, and nothing that looks like something else.
let LETTERS = "bcdfghjkmnpqrstvwxz23456789".chars()

fn random_code() -> str {
  return range(5).map(fn(_: num) => LETTERS[floor(Random.next() * len(LETTERS))]).join("")
}

layer Stored(db: sqlite.Db): Links {
  let ready = Link.create(db)

  fn list() -> Link[] => Link.where(db, "1 = 1 order by visits desc, code", {})

  fn shorten(want: {url: Address}) -> Link {
    let known = Link.where(db, "url = :url", {url: want.url}).first()
    if known != missing {
      return known
    }
    let code = random_code()
    while Link.find(db, code) != missing {
      code = random_code()
    }
    return Link.insert(db, {code: code, url: want.url} as Link)
  }

  fn find(code: str) -> Link? => Link.find(db, code)

  fn visit(code: str) -> Link? {
    db.execute("update links set visits = visits + 1 where code = :code", {code: code})
    return Link.find(db, code)
  }
}

fn follow(request: http.Request) -> http.Response {
  let link = Links.visit(http.param(request, "code") ?? "")
  if link == missing {
    return http.error(404, "no such link")
  }
  return http.redirect(link.url, away: true)
}

fn site(request: http.Request) -> http.Response {
  return http.dispatch(request, [http.route("GET /{code}", follow), http.mount("/api", Links.handle)])
}

fn main() {
  let port = (sys.args().first() ?? "8080") as num
  provide Stored(sqlite.open("links.db")) {
    http.serve(port, site)
  }
}

layer Rolls(left: num[]): Random {
  let at = {next: 0}

  fn next() -> num {
    at.next = at.next + 1
    return left[at.next - 1]
  }
}

fn ask(method: str, path: str, body: Json = json_of(missing)) -> http.Response {
  return site(http.request(method, path, body))
}

test "a short link leads to the long one" {
  provide Stored(sqlite.memory()) {
    let made = json_text(ask("POST", "/api/links", json_of({url: "https://example.org/a/long/page"})).body) as Link
    let sent = ask("GET", "/${made.code}")
    assert sent.status == 303
    assert http.header(sent, "location") == "https://example.org/a/long/page"
    assert Links.list().map(fn(l: Link) => l.visits) == [1]
  }
}

test "an address keeps the code it was given" {
  provide Stored(sqlite.memory()) {
    let first = Links.shorten({url: "https://example.org"})
    assert Links.shorten({url: "https://example.org"}) == first
  }
}

test "a code that is taken is drawn again" {
  provide Rolls([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0.99, 0, 0, 0, 0]) {
    provide Stored(sqlite.memory()) {
      assert Links.shorten({url: "https://example.org/one"}).code == "bbbbb"
      assert Links.shorten({url: "https://example.org/two"}).code == "9bbbb"
    }
  }
}

test "only web addresses are taken" for url in [
  "javascript:alert(1)",
  "example.org",
  "",
] {
  provide Stored(sqlite.memory()) {
    let refused = ask("POST", "/api/links", json_of({url: url}))
    assert refused.status == 400
    assert "want.url" in refused.body
  }
}

test "an unknown code is a 404" {
  provide Stored(sqlite.memory()) {
    assert ask("GET", "/zzzzz").status == 404
  }
}
