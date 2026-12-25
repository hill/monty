# A layer may call the service it answers, which reaches the provider outside
# it. Caching and counting then wrap any source without editing it.
# Run: monty run demos/services/caching.mt

service Rates default Fixed {
  ## Units of the currency that one dollar buys.
  fn rate(code: str) -> num
}

layer Fixed: Rates {
  fn rate(code: str) -> num => match code {
    "AUD" => 1.5
    "EUR" => 0.9
    _     => fail("no rate for ${code}")
  }
}

layer Counted(calls: str[]): Rates {
  fn rate(code: str) -> num {
    calls.push(code)
    return Rates.rate(code)
  }
}

layer Cached: Rates {
  let seen: Map[str, num] = Map()

  fn rate(code: str) -> num {
    if not seen.has(code) {
      seen[code] = Rates.rate(code)
    }
    return seen[code]
  }
}

fn total(prices: num[], code: str) -> num => prices.map(fn(p) => p * Rates.rate(code)).sum()

print("AUD", total([10, 20, 30], "AUD"))

test "the cache asks once" {
  let calls: str[] = []
  provide Counted(calls) {
    provide Cached {
      assert total([10, 20, 30], "AUD") == 90
    }
  }
  assert calls == ["AUD"]
}

test "without it every price asks" {
  let calls: str[] = []
  provide Counted(calls) {
    assert total([10, 20, 30], "EUR") == 54
  }
  assert len(calls) == 3
}

test "an unknown currency fails" {
  assert fails {
    total([1], "XYZ")
  }
}
