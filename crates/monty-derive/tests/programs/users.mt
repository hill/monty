use "http"

type User = {
  id: num,
  name: str where len(it) >= 1,
  role: "admin" or "member" = "member",
}

type Draft = {
  name: str where len(it) >= 1,
}

@derive(Http)
service Users {
  ## One person.
  @get("/users/{id}")
  fn get(id: num) -> User?

  @get("/users")
  fn list(q: str?, limit: num = 20, roles: str[] = []) -> User[]

  @post("/users")
  fn add(draft: Draft) -> User

  @delete("/users/{id}")
  fn remove(id: num) -> nil

  @get("/ticks")
  fn ticks(upto: num) -> Stream[num]
}

layer Memory(start: User[]): Users {
  let users = start
  fn get(id: num) -> User? => users.find(fn(u: User) => u.id == id)
  fn list(q: str?, limit: num = 20, roles: str[] = []) -> User[] {
    let found = users.filter(fn(u: User) => q ?? "" in u.name and (roles == [] or u.role in roles))
    return found.take(limit)
  }
  fn add(draft: Draft) -> User {
    let made = {id: len(users) + 1, name: draft.name, role: "member"} as User
    users.push(made)
    return made
  }
  fn remove(id: num) -> nil {
    if users.find(fn(u: User) => u.id == id) == missing {
      fail("nobody has the id ${id}")
    }
  }
  fn ticks(upto: num) -> Stream[num] => _count(upto)
}

fn _count(upto: num) -> Stream[num] {
  for i in range(upto) {
    yield i
  }
}

let people = [{id: 1, name: "Ada", role: "admin"}, {id: 2, name: "Bo & Co", role: "member"}] as User[]

test "a request reaches the layer" {
  provide Memory(people) {
    let one = Users.handle(http.request("GET", "/users/1"))
    assert one.status == 200
    assert (json_text(one.body) as User).name == "Ada"
    assert Users.handle(http.request("GET", "/users/9")).status == 404
    assert Users.handle(http.request("PUT", "/users/1")).status == 405
  }
}

test "a request that does not fit lists every issue" {
  provide Memory(people) {
    let bad = Users.handle(http.request("POST", "/users", json_of({name: ""})))
    assert bad.status == 400
    assert "draft.name" in bad.body
    assert Users.handle(http.request("GET", "/users/x")).status == 400
  }
}

test "another site cannot make a change" {
  provide Memory(people) {
    let request = http.request("DELETE", "/users/1")
    let headers = request.headers + [{name: "sec-fetch-site", value: "cross-site"}]
    assert Users.handle({...request, headers: headers}).status == 403
  }
}

test "a remote service is like a local one" {
  provide Memory(people) {
    let server = http.start(0, Users.handle)
    provide Users.client(server.url()) {
      assert (Users.get(1) as User).name == "Ada"
      assert Users.get(9) == missing
      assert Users.list("&").map(fn(u: User) => u.id) == [2]
      assert len(Users.list(missing, limit: 1)) == 1
      assert Users.list(missing, roles: ["admin"]).map(fn(u: User) => u.id) == [1]
      assert Users.add({name: "Cy"}).id == 3
      Users.remove(1)
      assert Users.ticks(3).collect() == [0, 1, 2]
      assert fails {
        Users.remove(99)
      }
    }
    server.stop()
  }
}

test "the description names every route" {
  let text = Users.openapi().text()
  assert "/users/{id}" in text
  assert "#/components/schemas/User" in text
}
