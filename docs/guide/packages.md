---
title: Packages
summary: Directories, imports and the search path.
order: 9
---

A package is a directory. Every `.mt` file directly inside it is one module,
loaded in name order. There is no manifest and no version.

```monty
use "std"

print(std.collect(std.counting(1).take(4)))
```

```text
[1, 2, 3, 4]
```

## Namespaces

A module is always reached through a namespace, which defaults to the last
path segment. Rename it with `as`.

```monty
use "std" as s

print(s.collect(s.counting(1).take(3)))
```

```text
[1, 2, 3]
```

## What a module exports

Everything declared at the top level, except names beginning with `_`.

```monty
# helpers.mt
fn public(x: num) -> num {
  return _double(x)
}

fn _double(x: num) -> num {
  return x * 2
}
```

## Where a package is found

A spec starting with `./` or `../` is a path, resolved relative to the file
that imports it. Anything else is a package, looked for in order in

1. every directory in `MONTY_PATH`
2. any `monty_packages` directory beside the importing file or above it
3. `~/.monty/monty_packages`
4. the directory beside the interpreter, which is how `std` resolves with
   nothing installed

Installing a package is putting it where monty looks.

```text
git clone https://github.com/hill/monty-sqlite ~/.monty/monty_packages/sqlite
```

## The packages that ship

`std` holds the stream combinators and list helpers. `sys` covers the machine
outside the program, so `sys.env`, `sys.cwd`, `sys.sh` and `sys.write`. `web`
is HTTP, server-sent events and websockets, written in monty.

```monty
use "sys"

print(len(sys.cwd()) > 0)
```

```text
true
```

## Streams

`std` is where laziness lives. A stream is single use, and `for` pulls one
element at a time.

```monty
use "std"

let evens = std.keep(std.counting(1), fn(n: num) -> bool { return n % 2 == 0 })
print(std.collect(evens.take(5)))
```

```text
[2, 4, 6, 8, 10]
```
