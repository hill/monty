# Types

A record type names its fields. `where` limits a value, with `it` standing for the value. A field with a default can be left out of data.

```monty
type Role = "admin" or "member"

type User = {
  id: num,
  name: str where len(it) >= 1,
  role: Role = "member",
  email: str?,
}
```

`as` is how data gets a type. It checks every field and stops with each problem it finds. `as?` gives `missing` when the data does not fit.

```monty
let ada = json_text("""{"id": 1, "name": "Ada"}""") as User

test "data is checked" {
  assert ada == {id: 1, name: "Ada", role: "member", email: missing}
  assert json_text("""{"id": 1}""") as? User == missing
}
```

Text with quotes of its own goes in `"""`, where nothing needs an escape and nothing is interpolated.

`T?` is a value or `missing`. A comparison with `missing` narrows it, and `??` gives a fallback.

```monty
fn contact(user: User) -> str {
  if user.email == missing {
    return "no address for ${user.name}"
  }
  return user.email
}

test "missing has to be handled" {
  assert contact(ada) == "no address for Ada"
  assert ada.email ?? "none" == "none"
}
```

`match` covers every case of a union.

```monty
fn badge(role: Role) -> str {
  return match role {
    "admin"  => "*"
    "member" => ""
  }
}

test "a spread copies a record" {
  let boss = {...ada, role: "admin"} as User
  assert badge(boss.role) == "*"
}
```

A type parameter goes in square brackets, and a function type is written like a function.

```monty
fn twice[T](value: T, change: fn(T) -> T) -> T {
  return change(change(value))
}

test "a parameter takes its type from the call" {
  assert twice(3, fn(n: num) => n * 2) == 12
}
```
