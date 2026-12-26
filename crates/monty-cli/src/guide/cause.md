# Causes

`cause` takes a picture of what causes what and says which questions the data can answer.

```monty
use "cause"

let g = cause.graph("size -> surgery, size -> cured, surgery -> cured")

test "what to adjust for" {
  assert cause.adjustments(g, "surgery", "cured") == [["size"]]
  assert not cause.enough(g, "surgery", "cured", [])
}
```

`a <-> b` means that something nobody measured causes both. Name an unmeasured cause of your own with `hidden:`. An empty list of adjustments then means that no set is enough, and the front door may still be open.

```monty
test "a cause that was not measured" {
  let smoking = cause.graph("smoking <-> cancer, smoking -> tar -> cancer")
  assert cause.adjustments(smoking, "smoking", "cancer") == []
  assert cause.frontdoor(smoking, "smoking", "cancer") == ["tar"]
}
```

A graph makes claims that data can refute.

```monty
test "what the graph claims" {
  let chain = cause.graph("rain -> river -> flood")
  let claims = cause.independences(chain)
  assert claims == [{a: "rain", b: "flood", given: ["river"]}]
}
```

`cause.check(g, data)` tests every claim. Passing is weak support, because other graphs claim the same.

`cause.effect` finds the adjustment by itself, and stops when the graph says the effect cannot be had.

```monty
test "an effect" {
  let size = range(200).map(fn(i) => i % 2 == 0)
  let surgery = range(200).map(fn(i) => i % 10 < (if i % 2 == 0 { 7 } else { 4 }))
  let cured = range(200).map(fn(i) => (i * 7) % 20 < (if i % 2 == 0 { 9 } else { 14 }))
  let e = cause.effect(g, {size: size, surgery: surgery, cured: cured}, "surgery", "cured")
  assert e.adjusted == ["size"] and e.method == "robust"
  assert e.low < e.estimate and e.estimate < e.high
}
```

The `method` may be `"adjustment"`, `"weighting"`, `"robust"` or `"frontdoor"`. An E-value says how strong something unmeasured would have to be to explain a risk ratio away.

```monty
test "how strong a hidden cause" {
  assert cause.e_value(3.9).estimate near 7.26 within 0.01
}
```

`monty doc cause` lists the rest.
