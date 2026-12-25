type Draft = {
  name: str,
  admin: bool = false,
}

type User = {
  id: num,
  name: str,
  admin: bool,
}

## Look after the people who use the thing.
@derive(Cli)
service Users {
  ## One person.
  ## id: which one
  fn get(id: num) -> User?

  ## Add a person.
  ## name: what to call them
  fn add_one(draft: Draft) -> User

  fn all(limit: num = 2) -> Stream[num]
}

fn _count(upto: num) -> Stream[num] {
  for i in range(upto) {
    yield i
  }
}

layer Fixed: Users {
  fn get(id: num) -> User? => {id: id, name: "Ada", admin: true}
  fn add_one(draft: Draft) -> User => {id: 7, name: draft.name, admin: draft.admin}
  fn all(limit: num = 2) -> Stream[num] => _count(limit)
}

test "a line that does not fit is refused" {
  provide Fixed {
    Users.cli(["get", "1"])
    Users.cli(["add-one", "Bo", "--admin"])
    assert fails {
      Users.cli(["get", "x"])
    }
    assert fails {
      Users.cli(["gte", "1"])
    }
  }
}

fn main() {
  provide Fixed {
    Users.cli()
  }
}
