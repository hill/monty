# HTTP

Put `@derive(Http)` on a service to serve it. Each operation takes a route, and its parameters come from the path, the query and the body.

```monty
use "http"

type Draft = {
  title: str where len(it) >= 1,
}

type Task = {
  id: num,
  title: str,
}

@derive(Http)
service Tasks {
  @get("/tasks/{id}")
  fn find(id: num) -> Task?

  @post("/tasks")
  fn add(draft: Draft) -> Task
}

layer Memory: Tasks {
  let tasks: Task[] = []

  fn find(id: num) -> Task? => tasks.find(fn(t: Task) => t.id == id)

  fn add(draft: Draft) -> Task {
    let task: Task = {id: len(tasks) + 1, title: draft.title}
    tasks.push(task)
    return task
  }
}
```

`handle` answers a request with no server running. A missing result is a 404, and a body that does not fit is a 400 naming the field.

```monty
test "without a server" {
  provide Memory {
    assert Tasks.handle(http.request("POST", "/tasks", json_of({title: "write"}))).status == 200
    assert Tasks.handle(http.request("GET", "/tasks/9")).status == 404
    let refused = Tasks.handle(http.request("POST", "/tasks", json_of({title: ""})))
    assert refused.status == 400
    assert "draft.title" in refused.body
  }
}
```

`client` is a layer that calls the same service on another machine.

```monty
test "over the network" {
  provide Memory {
    let server = http.start(0, Tasks.handle)
    provide Tasks.client(http.url(server)) {
      assert Tasks.add({title: "ship"}) == {id: 1, title: "ship"}
    }
    http.stop(server)
  }
}
```

`Tasks.serve(8080)` serves until the program is stopped. For pages and other routes, build an `app`. Text in a page is escaped.

```monty
fn home(request: http.Request) -> http.Response {
  let name = http.query(request, "name") ?? "you"
  return http.page("Home", [http.el("h1", {}, "Hello ${name}")])
}

test "a page" {
  let answer = http.app([http.route("GET /", home)])
  assert "Hello &lt;b&gt;" in answer(http.request("GET", "/?name=<b>")).body
}
```

`get`, `post` and `fetch` call other servers. A status outside the 200s is a value from `get` and an error from `fetch`.
