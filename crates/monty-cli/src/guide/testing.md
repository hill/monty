# Testing

A `test` block sits beside the code it checks. `monty test` runs them all, and `monty run` skips them.

```monty
## The price after a discount.
##
##     discount(50, 0.1)  #=> 45
fn discount(price: num, rate: num) -> num {
  if rate < 0 or rate > 1 {
    fail("a rate is between 0 and 1, got ${rate}")
  }
  return price * (1 - rate)
}

test "a tenth off" {
  assert discount(50, 0.1) == 45
}
```

The `#=>` line in the comment is a test as well.

`assert fails` passes when its block stops with an error. `near` compares within a tolerance.

```monty
test "a bad rate is refused" {
  assert fails {
    discount(50, 2)
  }
}

test "close enough" {
  assert discount(10, 1 / 3) near 6.667 within 0.001
}
```

`for` runs a test once for each case, and a failure names the case.

```monty
test "known prices" for {price, rate, want} in [
  {price: 100, rate: 0, want: 100},
  {price: 100, rate: 1, want: 0},
] {
  assert discount(price, rate) == want
}
```

Over a distribution, the test runs on many draws and reports the smallest one that fails.

```monty
test "a discount never raises the price" for rate in uniform(0, 1) {
  assert discount(80, rate) <= 80
}
```

A layer stands in for the outside world.

```monty
fn title(path: str) -> str => read(path).lines()[0]

test "a file that is not there" {
  provide MemFs({"a.txt": "Emma\n1815"}) {
    assert title("a.txt") == "Emma"
    assert fails {
      title("b.txt")
    }
  }
}
```

`monty test pricing.mt` runs one file, `monty test src` runs a folder, and `monty test "a tenth"` runs the tests with that in their name.
