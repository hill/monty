---
title: Services
summary: Naming what a program reaches outside itself, and answering it another way.
order: 7
---

A service declares an external dependency such as an instrument, a filesystem,
or the clock. A layer provides an implementation for that service. Separating
the interface from the implementation lets you run the exact same code against
real hardware, recorded data, or test stubs.

```monty
service Thermometer {
  ## The reading now, in degrees Celsius.
  fn celsius() -> num
}

layer Fixed(degrees: num): Thermometer {
  fn celsius() -> num => degrees
}

fn freezing() -> bool => Thermometer.celsius() <= 0

provide Fixed(-4) {
  print(freezing())
}
```

```text
true
```

When your code calls `Thermometer.celsius()`, Monty dispatches the call to the
innermost enclosing `provide` block at runtime. If a program can reach a
service that has no provider or default layer, the type checker rejects it
before execution begins.

```monty-error
service Thermometer {
  fn celsius() -> num
}

fn freezing() -> bool => Thermometer.celsius() <= 0

print(freezing())
```

```text
error (line 7, col 7): nothing provides Thermometer, reached through freezing
  try: provide a layer around it, or declare service Thermometer default SomeLayer
```

## A default

Use `default` to specify a fallback layer that runs when no caller overrides
the service with `provide`. Any `let` bindings inside a layer are evaluated
once when the layer is provided.

```monty
service Activity default Sheet {
  ## Counts a second from a sealed source.
  fn rate(isotope: str) -> num?
}

# Made-up rates.
layer Sheet: Activity {
  let known = [{name: "cobalt", rate: 120}, {name: "caesium", rate: 85}]

  fn rate(isotope: str) -> num? {
    let found = known.find(fn(k) => k.name == isotope)
    return if found == missing { missing } else { found.rate }
  }
}

print(Activity.rate("cobalt"), Activity.rate("radium"))
```

```text
120 missing
```

## Wrapping a layer

When a layer calls methods on its own service, Monty delegates those calls to
the outer `provide` block. You can use this pattern to wrap an existing layer
with logging, caching, retries, or fault injection.

```monty
service Thermometer {
  fn celsius() -> num
}

layer Fixed(degrees: num): Thermometer {
  fn celsius() -> num => degrees
}

layer Logged(seen: num[]): Thermometer {
  fn celsius() -> num {
    let now = Thermometer.celsius()
    seen.push(now)
    return now
  }
}

let seen: num[] = []
provide Fixed(21) {
  provide Logged(seen) {
    Thermometer.celsius()
    Thermometer.celsius()
  }
}
print(seen)
```

```text
[21, 21]
```

## What a function reaches

The type checker automatically infers which services each function reaches
transitively across all of its calls. Run `monty needs file.mt` to inspect
those requirements. Adding a `needs` clause turns that inference into a
checked contract; `needs {}` guarantees that a function uses no external
services at all.

```monty-error
fn first_line(path: str) -> str needs {} {
  return read(path).lines()[0]
}
```

```text
error (line 1, col 4): first_line reaches Fs, and its needs does not list it
  try: needs { Fs }
```

## The ones that ship

Monty ships with six built-in services: `Fs` (files), `Net` (networking),
`Model` (AI models), `Clock` (time), `Proc` (subprocesses), and `Random`
(randomness). Each service has a default layer so scripts work without extra
setup. In tests, provide `MemFs` to supply in-memory files instead of writing
to disk.

```monty
fn total(path: str) -> num {
  return read(path).lines().map(fn(line: str) => num(line)).sum()
}

test "a column of numbers adds up" {
  provide MemFs({"run.txt": "1.5\n2.5"}) {
    assert total("run.txt") == 4
  }
}
```

In the [playground](/try), `Fs` uses browser memory because a web page does
not have direct disk access. Any files that you create last until you reload
the page.
