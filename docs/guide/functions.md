---
title: Functions
summary: Parameters, defaults, named arguments, closures and generics.
order: 3
---

Parameters need annotations. Return types are optional and inferred.

```monty
fn double(x: num) -> num {
  return x * 2
}

print(double(21))
```

```text
42
```

## Defaults and named arguments

A caller may name any argument, which removes the boolean-flag problem.

```monty
fn greet(who: str, greeting: str = "hello", loud: bool = false) -> str {
  let line = "${greeting}, ${who}"
  if loud {
    return line.upper()
  }
  return line
}

print(greet("tom"))
print(greet("tom", greeting: "hi"))
print(greet("tom", loud: true))
```

```text
hello, tom
hi, tom
HELLO, TOM
```

## One expression

`=>` gives a body that is a single expression. An `if` with both branches is one.

```monty
fn size(n: num) -> str => if n > 100 { "large" } else { "small" }

print(size(250), size(3))
```

```text
large small
```

## Functions are values

```monty
fn apply_twice(f: fn(num) -> num, x: num) -> num {
  return f(f(x))
}

let inc = fn(x: num) -> num { return x + 1 }

print(apply_twice(inc, 10))
print([1, 2, 3].map(inc))
```

```text
12
[2, 3, 4]
```

## Closures

A function closes over the environment where it was written.

```monty
fn counter_from(start: num) -> fn() -> num {
  let n = start
  return fn() -> num {
    n = n + 1
    return n
  }
}

let next = counter_from(10)
print(next(), next(), next())
```

```text
11 12 13
```

## Type parameters

```monty
fn first_of[T](items: T[]) -> T {
  return items[0]
}

print(first_of([3, 1, 2]), first_of(["a", "b"]))
```

```text
3 a
```

`ord` asks for a type that can be put in order. A caller with any other type is
refused.

```monty
fn best[T: ord](items: T[]) -> T? => items.max()

print(best(["pear", "fig"]), best([3, 9, 4]))
```

```text
pear 9
```

## Chaining your own functions

`x |> f(a)` calls `f(x, a)`. A dot finds a method and a pipe finds a function.

```monty
fn double(n: num) -> num => n * 2
fn add(n: num, more: num) -> num => n + more

print(3 |> double |> add(10))
```

```text
16
```

## Destructuring a parameter

```monty
fn label(o: {sku: str, qty: num}) -> str {
  let {sku, qty} = o
  return "${qty} x ${sku}"
}

print(label({sku: "A-11", qty: 3}))
```

```text
3 x A-11
```
