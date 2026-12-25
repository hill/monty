# The tasks, the service that changes them, and the table behind it.

use "http"
use "sqlite"

type Title = str where len(it) >= 1 and len(it) <= 200

@derive(Row)
type Task = {
  id: num?,
  title: Title,
  done: bool = false,
}

## Things to do.
@derive(Http)
service Tasks {
  ## Every task, open ones first.
  @get("/tasks")
  fn list() -> Task[]

  @post("/tasks")
  fn add(draft: {title: Title}) -> Task

  ## Tick a task, or untick it.
  @put("/tasks/{id}")
  fn mark(id: num, done: bool) -> Task?

  @delete("/tasks/{id}")
  fn remove(id: num) -> nil
}

layer Stored(db: sqlite.Db): Tasks {
  let ready = Task.create(db)

  fn list() -> Task[] => Task.where(db, "1 = 1 order by done, id", {})
  fn add(draft: {title: Title}) -> Task => Task.insert(db, {id: missing, title: draft.title, done: false})
  fn mark(id: num, done: bool) -> Task? {
    db.execute("update tasks set done = :done where id = :id", {id: id, done: done})
    return Task.find(db, id)
  }
  fn remove(id: num) -> nil {
    Task.delete(db, id)
  }
}

test "finished tasks sink to the bottom" {
  provide Stored(sqlite.memory()) {
    let milk = Tasks.add({title: "milk"})
    Tasks.add({title: "bread"})
    Tasks.mark(milk.id ?? 0, true)
    assert Tasks.list().map(fn(t: Task) => t.title) == ["bread", "milk"]
  }
}

test "the service is the same over the network" {
  provide Stored(sqlite.memory()) {
    let server = http.start(0, Tasks.handle)
    provide Tasks.client(server.url()) {
      let made = Tasks.add({title: "milk"})
      assert (Tasks.mark(made.id ?? 0, true) as Task).done
      Tasks.remove(made.id ?? 0)
      assert Tasks.list() == []
      assert Tasks.mark(99, true) == missing
      assert fails {
        Tasks.add({title: "x".repeat(201)} as {title: Title})
      }
    }
    server.stop()
  }
}
