# A poll that moves on every open screen as the votes come in.
# Run: monty run demos/apps/poll/main.mt [port]

use "http"
use "sys"

type Choice = str in ["Beach", "Forest", "City", "Home"]

let CHOICES = ["Beach", "Forest", "City", "Home"] as Choice[]

type Tally = {
  name: Choice,
  votes: num,
}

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
  return http.page("Saturday", body, head: [
    http.el("link", {rel: "stylesheet", href: "/public/style.css"}, []),
    http.el("script", {src: "/public/live.js", defer: true}, []),
  ])
}

fn site(poll: Poll) -> fn(http.Request) -> http.Response {
  return http.app([
    http.files("/public", "demos/apps/poll/public"),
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
