# What the to-do list looks like. It works without a script.

use "http"
use "./store"

fn post(action: str, class: str, children: http.Html[]) -> http.Html {
  return http.el("form", {class: class, method: "post", action: action}, children)
}

fn row(task: store.Task) -> http.Html {
  let at = "/${task.id ?? 0}"
  let tick = if task.done { "open" } else { "done" }
  return http.el("li", {class: if task.done { "done" } else { "" }}, [
    post("${at}/${tick}", "tick", [http.el("button", {"aria-pressed": "${task.done}"}, http.el("span", {}, task.title))]),
    post("${at}/remove", "drop", [http.el("button", {"aria-label": "Remove ${task.title}"}, "Remove")]),
  ])
}

fn show(tasks: store.Task[]) -> http.Response {
  let open = tasks.count(fn(t: store.Task) => not t.done)
  let add = [
    http.el("input", {name: "title", "aria-label": "New task", required: true, maxlength: 200, autofocus: true, autocomplete: "off"}, []),
    http.el("button", {}, "Add"),
  ]
  return http.page("To do", [
    http.el("h1", {}, [http.escape("To do "), http.el("span", {}, open)]),
    post("/", "new", add),
    http.el("ul", {}, tasks.map(row)),
  ], head: [http.el("link", {rel: "stylesheet", href: "/public/style.css"}, [])])
}

test "a title cannot become markup" {
  let shown = show([{id: 1, title: "<script>alert(1)</script>", done: false}])
  assert "&lt;script&gt;" in shown.body
  assert not "<script>" in shown.body
}
