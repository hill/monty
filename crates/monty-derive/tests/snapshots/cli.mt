type Draft = {name: str, admin: bool = false}

type User = {id: num} & Draft

## Look after the people who use the thing.
@derive(Cli)
service Users {
  ## One person.
  ## id: which one
  fn get(id: num) -> User?

  ## Add a person.
  ## name: what to call them
  fn add_one(draft: Draft) -> User

  fn remove(id: num, force: bool = false) -> nil

  fn all() -> Stream[User]
}
