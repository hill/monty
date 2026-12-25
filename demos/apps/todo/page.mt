# What the to-do list looks like. It works without a script.

use "http"
use "./store"

let STYLE = "\n:root {\n  color-scheme: light dark;\n  --page: light-dark(#f6f7f9, #121417);\n  --card: light-dark(#ffffff, #1c1f24);\n  --text: light-dark(#16181d, #eceef2);\n  --quiet: light-dark(#646b78, #979fad);\n  --line: light-dark(#c9ced7, #434a56);\n  --accent: light-dark(#d6336c, #ff7aa8);\n}\n* { box-sizing: border-box; }\nbody {\n  width: min(34rem, 100% - 2.5rem); margin: 0 auto; padding: 14vh 0 4rem;\n  font: 1.125rem/1.45 system-ui, sans-serif; color: var(--text); background: var(--page);\n}\nh1 { margin: 0 0 2rem; font-size: 2.75rem; line-height: 1; letter-spacing: -0.035em; }\nh1 span { color: var(--quiet); font-weight: 400; font-variant-numeric: tabular-nums; }\nform { margin: 0; }\nbutton { border: 0; font: inherit; color: inherit; background: none; cursor: pointer; }\n:is(button, input):focus-visible { outline: 3px solid var(--accent); outline-offset: 2px; }\n.new { display: flex; gap: 0.5rem; margin-bottom: 1.5rem; }\n.new input {\n  flex: 1; min-width: 0; padding: 0.875rem 1.125rem; border: 0; border-radius: 0.875rem;\n  font: inherit; color: inherit; background: var(--card);\n}\n.new button {\n  padding: 0 1.375rem; border-radius: 0.875rem; font-weight: 600;\n  color: var(--page); background: var(--text); transition: transform 140ms cubic-bezier(0.2, 0, 0, 1.6);\n}\n.new button:active { transform: scale(0.95); }\nul { margin: 0; padding: 0; list-style: none; }\nli { display: flex; align-items: center; gap: 0.25rem; }\n.tick { display: flex; flex: 1; min-width: 0; }\n.tick button { display: flex; gap: 0.875rem; width: 100%; padding: 0.625rem 0.25rem; border-radius: 0.5rem; text-align: left; overflow-wrap: anywhere; }\n.tick button::before {\n  content: '✓'; flex: none; display: grid; place-items: center; width: 1.625rem; height: 1.625rem;\n  border-radius: 50%; box-shadow: inset 0 0 0 2px var(--line); color: transparent;\n  font-size: 0.9375rem; font-weight: 700; transition: transform 160ms cubic-bezier(0.2, 0, 0, 1.8), box-shadow 160ms;\n}\n.tick button:hover::before { box-shadow: inset 0 0 0 2px var(--accent); }\n.tick button:active::before { transform: scale(0.8); }\n.done .tick { color: var(--quiet); }\n.done .tick span { text-decoration: line-through; }\n.done .tick button::before { background: var(--accent); box-shadow: none; color: var(--page); }\n.drop button { padding: 0.375rem 0.625rem; border-radius: 0.5rem; color: var(--quiet); opacity: 0; transition: opacity 120ms; }\nli:is(:hover, :focus-within) .drop button { opacity: 1; }\n.drop button:hover { color: var(--text); }\n@media (hover: none) { .drop button { opacity: 1; } }\n@media (prefers-reduced-motion: reduce) { * { transition: none !important; } button:active, button:active::before { transform: none !important; } }\n"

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
  ], head: [http.raw("<style>${STYLE}</style>")])
}

test "a title cannot become markup" {
  let shown = show([{id: 1, title: "<script>alert(1)</script>", done: false}])
  assert "&lt;script&gt;" in shown.body
  assert not "<script>" in shown.body
}
