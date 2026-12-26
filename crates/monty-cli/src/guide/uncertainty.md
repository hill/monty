# Uncertainty

`Dist[T]` is a value that is not known exactly. `5 to 9` holds 90% of its weight in that range, and leans low when both ends are above zero. Arithmetic on it gives another distribution.

```monty
let trips = 900 to 1100
let fare = 2.5 to 3.5
let takings = trips * fare

test "arithmetic keeps the doubt" {
  assert mean(takings) near 3000 within 50
  assert sd(takings) > 100
}
```

A comparison gives `Dist[bool]`, which cannot be an `if` condition on its own. `@` says how sure the program has to be.

```monty
fn plan(income: Dist[num]) -> str {
  if (income > 2000) @ 0.95 {
    return "go"
  }
  return "wait"
}

test "the threshold decides" {
  assert plan(takings) == "go"
  assert plan(1500 to 2500) == "wait"
}
```

`p` gives the probability itself.

```monty
test "a fair die" {
  let die = choice([1, 2, 3, 4, 5, 6])
  assert p(die > 4) near 0.333 within 0.05
}
```

`|` conditions on evidence. `ess` says how many samples the answer still rests on.

```monty
let prior = gauss(10, 2)
let after = prior | observe(prior, 13, sd: 1)

test "a measurement moves the estimate" {
  assert mean(after) near 12.4 within 0.2
  assert sd(after) < sd(prior)
  assert ess(after) > 100
}
```

Two uses of one name share their samples. Two calls to `gauss` do not.

```monty
test "a value minus itself" {
  assert sd(prior - prior) == 0
  assert sd(gauss(10, 2) - gauss(10, 2)) > 2
}
```

`map` puts a function over every sample, and the answer stays paired.

```monty
use "math"

test "a logarithm of an estimate" {
  let size = 10 to 1000
  assert mean(size.map(math.log10)) near 2 within 0.05
  assert sd(size.map(math.sqrt) ** 2 - size) near 0 within 0.001
}
```

A test seeds its own draws. A program that has to repeat calls `seed`.
