---
title: Services
summary: Naming what a program reaches outside itself, and answering it another way.
order: 7
---

A service names something outside the program, such as an instrument, a file or
the clock. A layer answers it. The same analysis then runs against the real
thing, a recording of it or a made-up one.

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

`Thermometer.celsius()` goes to the nearest `provide` around it at the time of
the call. A program that reaches a service nobody answers is refused before it
runs.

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

`default` names the layer to use when nothing else is provided. A layer's `let`
bindings run once, when it is provided.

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

A layer that calls its own service reaches the one outside it. That is how to
add a log, a cache or a fault.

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

The checker works out which services each function needs, through everything it
calls, and `monty needs file.mt` prints them. Writing `needs` turns that into a
promise. `needs {}` promises that a function reaches nothing outside.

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

Files, the network, models, time, processes and randomness are the services
`Fs`, `Net`, `Model`, `Clock`, `Proc` and `Random`. Each has a default, so a
script just runs. `MemFs` answers `Fs` from memory, which gives a test its files
without touching the disk.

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

In the [playground](/try) files last as long as the page, because a browser has
no disk to give.
