# A receiver for payment events. It checks the caller, lists everything wrong
# with a payload at once, and counts a repeated delivery only the first time.
# Run: HOOK_TOKEN=secret monty run demos/apps/webhook.mt [port]

use "http"
use "sqlite"
use "sys"

@derive(Row)
type Event = {
  id: str where len(it) >= 1,
  kind: "charge" or "refund",
  cents: num where it > 0 and it == floor(it),
  currency: "AUD" or "EUR" or "USD",
  customer: {email: str where "@" in it, name: str?},
}

# Digests give away nothing about how much of a wrong token was right.
fn trusted(request: http.Request, token: str) -> bool {
  let given = http.header(request, "authorization") ?? ""
  return sys.sha256(given) == sys.sha256("Bearer ${token}")
}

fn balance(db: sqlite.Db, currency: str) -> num {
  let events = Event.where(db, "currency = :currency", {currency: currency})
  return events.sum_by(fn(e: Event) => if e.kind == "charge" { e.cents } else { -e.cents })
}

fn receive(db: sqlite.Db, request: http.Request) -> http.Response {
  let found, issues = http.input(request, {event: "body"}) as {event: Event}
  if found == missing {
    return http.invalid(issues)
  }
  let event = found.event
  if Event.find(db, event.id) != missing {
    return http.json({id: event.id, repeated: true})
  }
  Event.insert(db, event)
  return http.json({id: event.id, repeated: false}, status: 201)
}

fn receiver(db: sqlite.Db, token: str) -> fn(http.Request) -> http.Response {
  Event.create(db)
  let routes = [
    http.route("POST /events", fn(r: http.Request) => receive(db, r)),
    http.route("GET /balance/{currency}", fn(r: http.Request) => http.json(balance(db, http.param(r, "currency") ?? ""))),
  ]
  return fn(r: http.Request) -> http.Response { return if trusted(r, token) { http.dispatch(r, routes) } else { http.error(401, "who is asking?") } }
}

fn main() {
  let token = sys.env("HOOK_TOKEN") ?? ""
  if token == "" {
    fail("HOOK_TOKEN is not set")
  }
  let port = (sys.args().first() ?? "8080") as num
  http.serve(port, receiver(sqlite.open("events.db"), token))
}

fn deliver(answer: fn(http.Request) -> http.Response, event: Json, token: str = "secret") -> http.Response {
  let request = http.request("POST", "/events", event)
  return answer({...request, headers: request.headers + [{name: "authorization", value: "Bearer ${token}"}]})
}

fn charge(id: str, cents: num, kind: str = "charge") -> Json {
  return json_of({id: id, kind: kind, cents: cents, currency: "AUD", customer: {email: "ada@example.org"}})
}

test "a delivery counts once" {
  let db = sqlite.memory()
  let answer = receiver(db, "secret")
  assert deliver(answer, charge("a", 1200)).status == 201
  assert deliver(answer, charge("a", 1200)).status == 200
  assert deliver(answer, charge("b", 200, kind: "refund")).status == 201
  assert balance(db, "AUD") == 1000
}

test "every mistake comes back at once" {
  let answer = receiver(sqlite.memory(), "secret")
  let bad = json_of({id: "a", kind: "gift", cents: 1.5, currency: "AUD", customer: {email: "nobody"}})
  let refused = deliver(answer, bad)
  assert refused.status == 400
  let {issues} = json_text(refused.body) as {issues: {message: str, path: str}[]}
  assert issues.map(fn(i: {message: str, path: str}) => i.path).sort() == ["event.cents", "event.customer.email", "event.kind"]
}

test "a stranger is turned away" for token in ["", "secre", "secret "] {
  let db = sqlite.memory()
  assert deliver(receiver(db, "secret"), charge("a", 1), token: token).status == 401
  assert Event.all(db) == []
}
