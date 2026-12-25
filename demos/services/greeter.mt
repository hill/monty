# A service names what a program reaches, a layer answers it, and a test
# swaps the layer.
# Run: monty run demos/services/greeter.mt

type User = {
  id: num,
  name: str,
}

service Users default Staff {
  ## The user with this id, or missing.
  fn find(id: num) -> User?
}

layer Staff: Users {
  let people = [{id: 1, name: "Ada"}, {id: 2, name: "Grace"}]

  fn find(id: num) -> User? {
    for p in people {
      if p.id == id {
        return p
      }
    }
    return missing
  }
}

layer Everyone(name: str): Users {
  fn find(id: num) -> User? => {id: id, name: name}
}

layer Nobody: Users {
  fn find(id: num) -> User? => missing
}

## A greeting. Nothing here says where a user comes from.
fn greet(id: num) -> str {
  let user = Users.find(id)
  if user == missing {
    return "Who is ${id}?"
  }
  return "Hello, ${user.name}."
}

print(greet(1))
print(greet(9))

test "greets whoever the layer returns" {
  provide Everyone("Lin") {
    assert greet(40) == "Hello, Lin."
  }
}

test "an unknown user is asked about" {
  provide Nobody {
    assert greet(1) == "Who is 1?"
  }
}
