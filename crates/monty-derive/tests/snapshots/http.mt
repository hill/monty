type User = {
  id: num,
  name: str where len(it) >= 1,
  role: "admin" or "member" = "member",
  boss: num?,
}

type Draft = {name: str where len(it) >= 1}

## The people who use the thing.
@derive(Http)
service Users {
  ## One person.
  ##
  ## id: which one
  @get("/users/{id}")
  fn get(id: num) -> User?

  ## Everyone whose name holds some text.
  @get("/users")
  fn list(q: str?, limit: num = 20, roles: str[] = []) -> User[]

  @post("/users")
  fn add(draft: Draft) -> User

  @put("/users/{id}")
  fn rename(id: num, draft: Draft) -> User

  @delete("/users/{id}")
  fn remove(id: num) -> nil

  @get("/users/{id}/visits")
  fn visits(id: num) -> Stream[num]
}

@derive(Http)
service Pages {
  @get("/fetch")
  fn fetch(http: str, base: str) -> str
}
