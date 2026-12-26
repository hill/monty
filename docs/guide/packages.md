---
title: Packages
summary: Directories, imports and the search path.
order: 9
---

A package is a directory. Every `.mt` file directly inside it is one module,
loaded in name order. There is no manifest and no version.

```monty
use "sys"

print(sys.md5("abc"))
```

```text
900150983cd24fb0d6963f7d28e17f72
```

## Namespaces

A module is always reached through a namespace, which defaults to the last
path segment. Rename it with `as`.

```monty
use "sys" as os

print(os.sha1("abc"))
```

```text
a9993e364706816aba3e25717850c26c9cd0d89d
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

1. the folder of the importing file
2. every directory in `MONTY_PATH`
3. any `monty_packages` directory beside the importing file or above it
4. `~/.monty/monty_packages`
5. the packages inside `monty` itself, which work with nothing installed

Installing a package is putting it where monty looks. This one would then be
`use "assays"`.

```text
git clone https://example.org/assays ~/.monty/monty_packages/assays
```

## Calling a C library

`foreign` declares what a library offers. The C types say how a value crosses,
and the function you call takes ordinary Monty values.

```monty
foreign "m" {
  fn hypot(x: f64, y: f64) -> f64
}

print(hypot(3, 4))
```

```text
5
```

A `struct` crosses as a record, and a Monty function can be handed over as a
callback. Checking a program never loads the library.
[monty-sqlite](https://github.com/hill/monty-sqlite) is a whole driver written
this way.

## The packages that ship

| For | Packages |
|---|---|
| Evidence | [`stats`](/docs/statistics), [`plot`](/packages/plot), [`linalg`](/packages/linalg), [`math`](/packages/math) |
| Biology and images | [`bio`](/docs/genomes), [`imaging`](/docs/imaging), [`chroma`](/docs/colour) |
| Files and databases | [`csv`](/packages/csv), [`date`](/packages/date), [`sqlite`](/packages/sqlite) |
| The web | [`http`](/packages/http), [`web`](/packages/web) |
| Machines | [`sys`](/packages/sys), [`robot`](/docs/robots) |

`monty doc stats` prints what a package offers.

```monty
use "sys"

print(len(sys.cwd()) > 0)
```

```text
true
```
