# Services

A service names what a program reaches outside itself. A layer answers it. `default` is the layer to use when nothing else is provided.

```monty
service Rates default Fixed {
  ## How many units of a currency one pound buys.
  fn rate(currency: str) -> num?
}

layer Fixed: Rates {
  let known = [{code: "EUR", rate: 1.2}, {code: "USD", rate: 1.3}]

  fn rate(currency: str) -> num? {
    let found = known.find(fn(k) => k.code == currency)
    return if found == missing { missing } else { found.rate }
  }
}

fn convert(pounds: num, currency: str) -> num? {
  let rate = Rates.rate(currency)
  if rate == missing {
    return missing
  }
  return pounds * rate
}
```

`provide` swaps the layer for a block. A layer takes arguments, so a test can say what the answer is.

```monty
layer Always(answer: num): Rates {
  fn rate(currency: str) -> num? => answer
}

test "a test brings its own layer" {
  assert convert(10, "EUR") == 12
  assert convert(10, "XXX") == missing
  provide Always(2) {
    assert convert(10, "XXX") == 20
  }
}
```

A layer that calls its own service reaches the one outside it. That is how to add a log or a cache.

```monty
layer Counted(seen: str[]): Rates {
  fn rate(currency: str) -> num? {
    seen.push(currency)
    return Rates.rate(currency)
  }
}

test "a layer wraps another" {
  let seen: str[] = []
  provide Counted(seen) {
    convert(10, "EUR")
  }
  assert seen == ["EUR"]
}
```

The checker works out what each function needs, and `monty needs file.mt` prints it. Writing `needs` makes it a promise. `needs {}` promises that the function reaches nothing.

```monty
fn total(prices: num[]) -> num needs {} {
  return prices.sum()
}
```

Files, network, models, time, processes and randomness are the services `Fs`, `Net`, `Model`, `Clock`, `Proc` and `Random`. `MemFs` answers `Fs` from memory.

```monty
fn first_line(path: str) -> str needs { Fs } {
  return read(path).lines()[0]
}

test "no disk" {
  provide MemFs({"notes.txt": "milk\neggs"}) {
    assert first_line("notes.txt") == "milk"
    assert total([1, 2]) == 3
  }
}
```
