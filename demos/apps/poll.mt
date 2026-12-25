# A poll that moves on every open screen as the votes come in.
# Run: monty run demos/apps/poll.mt [port]

use "http"
use "sys"

type Choice = str in ["Beach", "Forest", "City", "Home"]

let CHOICES = ["Beach", "Forest", "City", "Home"] as Choice[]

type Tally = {
  name: Choice,
  votes: num,
}

let STYLE = "\n:root {\n  color-scheme: light dark;\n  --page: light-dark(#f7f8f8, #131516);\n  --row: light-dark(#ffffff, #1d2022);\n  --fill: light-dark(#e6e9ea, #2b3033);\n  --text: light-dark(#17191a, #eef0f1);\n  --mine: light-dark(#0b7a5a, #57d3a8);\n}\n* { box-sizing: border-box; }\nbody {\n  margin: 0; min-height: 100dvh; display: grid; align-content: center; justify-content: center;\n  grid-template-columns: min(30rem, 100% - 3rem);\n  font: 1.125rem/1.4 system-ui, sans-serif; color: var(--text); background: var(--page);\n}\nh1 { margin: 0 0 2.5rem; font-size: 2.5rem; line-height: 1.1; letter-spacing: -0.03em; text-wrap: balance; }\nbutton {\n  position: relative; display: flex; justify-content: space-between; width: 100%; margin: 0 0 0.5rem;\n  padding: 1.125rem 1.25rem; border: 0; border-radius: 0.875rem; overflow: hidden; isolation: isolate;\n  font: inherit; color: inherit; text-align: left; background: var(--row); cursor: pointer;\n  transition: transform 160ms cubic-bezier(0.2, 0, 0, 1.6);\n}\nbutton:hover { transform: scale(1.015); }\nbutton:active { transform: scale(0.98); }\nbutton:focus-visible { outline: 3px solid var(--text); outline-offset: 2px; }\nbutton::before {\n  content: ''; position: absolute; inset: 0; z-index: -1; background: var(--fill);\n  transform: scaleX(var(--share)); transform-origin: left;\n  transition: transform 240ms cubic-bezier(0.2, 0, 0, 1);\n}\noutput { font-variant-numeric: tabular-nums; }\n[aria-pressed=true] { font-weight: 650; }\n[aria-pressed=true] output { color: var(--mine); }\n[aria-pressed=true] span::after { content: ' ✓'; }\n@media (prefers-reduced-motion: reduce) { button, button::before { transition: none; } button:is(:hover, :active) { transform: none; } }\n"

let SCRIPT = "\nconst rows = [...document.querySelectorAll('button')];\nconst draw = tallies => {\n  const all = tallies.reduce((sum, t) => sum + t.votes, 0);\n  for (const { name, votes } of tallies) {\n    const row = rows.find(r => r.value === name);\n    row.style.setProperty('--share', all ? votes / all : 0);\n    row.querySelector('output').textContent = votes;\n  }\n};\nconst choose = name => rows.forEach(r => r.setAttribute('aria-pressed', r.value === name));\nlet mine = sessionStorage.vote;\nchoose(mine);\nrows.forEach(row => row.onclick = async () => {\n  if (row.value === mine) return;\n  const was = mine;\n  choose(mine = row.value);\n  const sent = await fetch('/votes', {\n    method: 'POST',\n    headers: { 'content-type': 'application/json' },\n    body: JSON.stringify({ name: mine, was }),\n  }).catch(() => ({ ok: false }));\n  if (sent.ok) sessionStorage.vote = mine; else choose(mine = was);\n});\nnew EventSource('/live').onmessage = e => draw(JSON.parse(e.data));\n"

type Poll = {
  room: http.Room,
  votes: Map[str, num],
}

fn new_poll() -> Poll => {room: http.room(), votes: Map()}

fn tallies(poll: Poll) -> Tally[] => CHOICES.map(fn(c: Choice) => {name: c, votes: poll.votes.get(c) ?? 0})

fn vote(poll: Poll, request: http.Request) -> http.Response {
  let found, issues = http.input(request, {vote: "body"}) as {vote: {name: Choice, was: Choice?}}
  if found == missing {
    return http.invalid(issues)
  }
  let {name, was} = found.vote
  if was != missing {
    poll.votes[was] = max(0, (poll.votes.get(was) ?? 0) - 1)
  }
  poll.votes[name] = (poll.votes.get(name) ?? 0) + 1
  poll.room.publish(tallies(poll))
  return http.empty()
}

fn row(t: Tally, all: num) -> http.Html {
  let share = if all > 0 { t.votes / all } else { 0 }
  let inside = [http.el("span", {}, t.name), http.el("output", {}, t.votes)]
  return http.el("button", {value: t.name, "aria-pressed": "false", style: "--share: ${share}"}, inside)
}

fn screen(poll: Poll) -> http.Response {
  let now = tallies(poll)
  let all = now.sum_by(fn(t: Tally) => t.votes)
  let body = [http.el("h1", {}, "Where to on Saturday?")] + now.map(fn(t: Tally) => row(t, all))
  return http.page("Saturday", body + [http.raw("<script>${SCRIPT}</script>")], head: [http.raw("<style>${STYLE}</style>")])
}

fn site(poll: Poll) -> fn(http.Request) -> http.Response {
  return http.app([
    http.route("GET /", fn(_: http.Request) => screen(poll)),
    http.route("GET /live", fn(_: http.Request) => http.subscribe(poll.room, tallies(poll))),
    http.route("POST /votes", fn(r: http.Request) => vote(poll, r)),
  ])
}

fn main() {
  let port = (sys.args().first() ?? "8080") as num
  http.serve(port, site(new_poll()))
}

test "a vote moves when the voter does" {
  let poll = new_poll()
  let answer = site(poll)
  assert answer(http.request("POST", "/votes", json_of({name: "Beach"}))).status == 204
  assert answer(http.request("POST", "/votes", json_of({name: "City", was: "Beach"}))).status == 204
  assert tallies(poll).map(fn(t: Tally) => t.votes) == [0, 0, 1, 0]
}

test "a place that is not on the list is refused" {
  let poll = new_poll()
  let refused = site(poll)(http.request("POST", "/votes", json_of({name: "Moon"})))
  assert refused.status == 400
  assert "vote.name" in refused.body
  assert poll.votes.keys() == []
}

test "an open screen hears about a vote" {
  let server = http.start(0, site(new_poll()))
  let seen: num[][] = []
  for event in http.events("${server.url()}/live").take(2) {
    seen.push((json_text(event) as Tally[]).map(fn(t: Tally) => t.votes))
    http.post("${server.url()}/votes", {name: "Forest"})
  }
  assert seen == [[0, 0, 0, 0], [0, 1, 0, 0]]
  server.stop()
}

test "the page opens with the votes so far" {
  let poll = new_poll()
  poll.votes["Home"] = 3
  assert "<output>3</output>" in site(poll)(http.request("GET", "/")).body
}
