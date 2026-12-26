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

1. every directory in `MONTY_PATH`
2. any `monty_packages` directory beside the importing file or above it
3. `~/.monty/monty_packages`
4. the packages that ship beside the interpreter, `sys` and `web`, which
   is how they resolve with nothing installed

Installing a package is putting it where monty looks.

```text
git clone https://github.com/hill/monty-sqlite ~/.monty/monty_packages/sqlite
```

## The packages that ship

`sys` covers the machine outside the program, so `sys.env`, `sys.cwd`,
`sys.sh` and `sys.write`, and the digests `sys.md5`, `sys.sha1` and
`sys.sha256`. `web` is HTTP, server-sent events and websockets. `math` is
powers, roots, logs and trigonometry. `date` is days on the
calendar, for data that comes with dates. `chroma` is colour spaces, from
linear light to OKLab. All but the C library and the syscalls are written
in monty, so each package reads as an example of the language.

```monty
use "sys"

print(len(sys.cwd()) > 0)
```

```text
true
```
