# A to-do list with a page for people and an API for programs, over one
# service. The page posts ordinary forms, and every change ends in a redirect.
# Run: monty run demos/apps/todo/main.mt [port]

use "http"
use "sqlite"
use "sys"
use "./page"
use "./store"

fn id_of(request: http.Request) -> num => (http.param(request, "id") ?? "") as? num ?? 0

fn add(request: http.Request) -> http.Response {
  let draft, issues = json_of({title: (http.form(request, "title") ?? "").trim()}) as {title: store.Title}
  if draft == missing {
    return http.invalid(issues)
  }
  store.Tasks.add(draft)
  return http.redirect("/")
}

fn mark(done: bool) -> fn(http.Request) -> http.Response {
  return fn(request: http.Request) -> http.Response { store.Tasks.mark(id_of(request), done) return http.redirect("/") }
}

fn remove(request: http.Request) -> http.Response {
  store.Tasks.remove(id_of(request))
  return http.redirect("/")
}

# Another site can make a browser post a form here, but cannot hide that it
# did.
fn ours(request: http.Request) -> bool {
  let from = http.header(request, "sec-fetch-site") ?? "none"
  return request.method == "GET" or from == "same-origin" or from == "none"
}

fn site(request: http.Request) -> http.Response {
  if not ours(request) {
    return http.error(403, "that came from another site")
  }
  return http.dispatch(request, [
    http.files("/public", "demos/apps/todo/public"),
    http.route("GET /", fn(_: http.Request) => page.show(store.Tasks.list())),
    http.route("POST /", add),
    http.route("POST /{id}/done", mark(true)),
    http.route("POST /{id}/open", mark(false)),
    http.route("POST /{id}/remove", remove),
    http.mount("/api", store.Tasks.handle),
  ])
}

fn main() {
  let port = (sys.args().first() ?? "8080") as num
  provide store.Stored(sqlite.open("todo.db")) {
    http.serve(port, site)
  }
}

fn submit(path: str, body: str = "", from: str = "same-origin") -> http.Response {
  let headers = [
    {name: "content-type", value: "application/x-www-form-urlencoded"},
    {name: "sec-fetch-site", value: from},
  ]
  return site({...http.request("POST", path), body: body, headers: headers})
}

test "a form changes what the API lists" {
  provide store.Stored(sqlite.memory()) {
    assert submit("/", body: "title=Buy+milk").status == 303
    assert submit("/1/done").status == 303
    let listed = site(http.request("GET", "/api/tasks"))
    assert json_text(listed.body) as store.Task[] == [{id: 1, title: "Buy milk", done: true}]
    submit("/1/remove")
    assert store.Tasks.list() == []
  }
}

test "a blank title is refused" {
  provide store.Stored(sqlite.memory()) {
    assert submit("/", body: "title=+++").status == 400
  }
}

test "another site cannot post here" {
  provide store.Stored(sqlite.memory()) {
    assert submit("/", body: "title=spam", from: "cross-site").status == 403
    assert store.Tasks.list() == []
  }
}
