---
title: Packages
summary: Directories, imports and the search path.
order: 9
---

In Monty, a package is simply a directory. Monty loads every `.mt` file
directly inside that directory as a module in alphabetical order. There is no
manifest file and no version field.

```monty
use "sys"

print(sys.md5("abc"))
```

```text
900150983cd24fb0d6963f7d28e17f72
```

## Namespaces

You always access imported declarations through a namespace, which defaults to
the final segment of the import path. Use `as` to choose a different name.

```monty
use "sys" as os

print(os.sha1("abc"))
```

```text
a9993e364706816aba3e25717850c26c9cd0d89d
```

## What a module exports

A module exports every top-level declaration whose name does not start with
`_`.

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

An import string that starts with `./` or `../` is treated as a file path and
resolved relative to the importing file. Any other import string is treated as
a package name. Monty searches for packages in the following order:

1. the directory containing the importing file
2. each directory listed in `MONTY_PATH`
3. any `monty_packages` directory beside the importing file or in a parent directory
4. `~/.monty/monty_packages`
5. the built-in packages bundled inside `monty`, which require no installation

To install a third-party package, place its directory in one of those search
locations. After running the command below, you can import it with
`use "assays"`.

```text
git clone https://example.org/assays ~/.monty/monty_packages/assays
```

## Calling a C library

Use a `foreign` block to declare functions exported by a native C library. The
C parameter and return types specify how values are converted across the
boundary, while callers pass and receive ordinary Monty values.

```monty
foreign "m" {
  fn hypot(x: f64, y: f64) -> f64
}

print(hypot(3, 4))
```

```text
5
```

C structs map to Monty records, and you can pass a Monty function as a C
callback. Type-checking a program never loads the dynamic library. See
[monty-sqlite](https://github.com/hill/monty-sqlite) for a complete database
driver written using `foreign`.

## The packages that ship

| Area | Packages |
|---|---|
| Statistics and maths | [`stats`](/docs/statistics), [`plot`](/packages/plot), [`linalg`](/packages/linalg), [`math`](/packages/math) |
| Biology and images | [`bio`](/docs/genomes), [`imaging`](/docs/imaging), [`chroma`](/docs/colour) |
| Files and databases | [`csv`](/packages/csv), [`date`](/packages/date), [`sqlite`](/packages/sqlite) |
| Web and HTTP | [`http`](/packages/http), [`web`](/packages/web) |
| System and robotics | [`sys`](/packages/sys), [`robot`](/docs/robots) |

Run `monty doc stats` to print the API documentation for a package.

```monty
use "sys"

print(len(sys.cwd()) > 0)
```

```text
true
```
