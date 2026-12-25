# The machine outside the program: environment, paths and processes.
#
# Reading and running are effects, so notebook cells that use them wait
# for an explicit run.
#
#     use "sys"
#     sys.env("HOME")
#     sys.sh("git rev-parse HEAD")

## The environment variable [name], or missing when it is unset.
native fn env(name: str) -> str? needs { Proc }

## What followed the program's name on the command line.
native fn args() -> str[] needs { Proc }

## End the program now with an exit [code], where 0 means it went well.
native fn exit(code: num where it >= 0) -> nil needs { Proc }

## The current working directory.
native fn cwd() -> str needs { Proc }

## Write [text] to [path], creating or replacing the file and making any
## directory it needs on the way.
native fn write(path: str, text: str) -> nil needs { Fs }

## Whether [path] is there at all, as a file or as a directory.
native fn exists(path: str) -> bool needs { Fs }

## Make [path] a directory, and its parents with it. A directory that is
## already there is success, so this needs no guard in front of it.
native fn mkdir(path: str) -> nil needs { Fs }

## Move [source] onto [dest], making the parent of [dest] on the way.
## An existing [dest] is refused, because the file that would go under
## the wheels is not the one the caller named. Ask [exists] first and
## pick another name.
native fn move(source: str, dest: str) -> nil needs { Fs }

## Copy [source] to [dest], under the same rules as [move].
native fn copy(source: str, dest: str) -> nil needs { Fs }

## Run [command] through the shell and capture what it did. It is stopped
## after two minutes. Never build a command out of text a program was
## handed, because the shell runs whatever that text says.
native fn sh(command: str) -> {code: num, err: str, out: str} needs { Proc }

## [n] bytes of entropy from the operating system, each 0 to 255. The
## in-language distributions are seeded and repeatable on purpose, so a
## nonce or key must come from here.
native fn random(n: num where it >= 1) -> num[] needs { Random }

## The MD5 digest of a string's UTF-8 bytes, as lowercase hex. For change
## detection, not for security.
native fn md5(text: str) -> str

## The SHA-1 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha1(text: str) -> str

## The SHA-256 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha256(text: str) -> str

# ---- command lines -------------------------------------------------

## One value a command line may carry. The kind is str, num, bool, dur or
## json, with `[]` when it repeats and `?` when it may be left out. A value
## that has to be there is given by position or by name, and everything
## else by name alone.
type Option = {
  help: str,
  kind: str,
  name: str,
}

## A command and the options it takes. `@derive(Args)` writes one of these
## from a type.
type Command = {
  about: str,
  name: str,
  options: Option[],
}

## One subcommand, for [choose].
type Choice = {
  help: str,
  name: str,
}

## The values on a command line, ready for `as`. Prints the usage and ends
## the program when the line asks for `--help`, and stops with the usage
## when the line does not make sense.
native fn flags(command: Command, args: str[]) -> Json needs { Proc }

## What `--help` prints.
native fn usage(command: Command) -> str

## What to say when the values on a command line did not fit their types.
native fn misuse(command: Command, issues: {message: str, path: str}[]) -> str

## The subcommand a command line asks for, which is its first word.
native fn choose(name: str, about: str, choices: Choice[], args: str[]) -> str needs { Proc }

# ---- tests ---------------------------------------------------------

test "a command line becomes values" {
  let greet = {about: "", name: "greet", options: [
    {help: "who to greet", kind: "str", name: "name"},
    {help: "", kind: "num?", name: "times"},
    {help: "", kind: "bool", name: "loud"},
  ]}
  let line = flags(greet, ["Ada", "--times", "3"]) as {loud: bool, name: str, times: num?}
  assert line == {loud: false, name: "Ada", times: 3}
  assert "--times <num>" in usage(greet)
  assert fails {
    flags(greet, ["Ada", "--tims", "3"])
  }
}

test "a subcommand is the first word" {
  let choices = [{help: "", name: "get"}, {help: "", name: "list_all"}]
  assert choose("users", "", choices, ["list-all", "--limit", "3"]) == "list_all"
  assert fails {
    choose("users", "", choices, ["drop"])
  }
}

# The box is a literal, never a variable, because these tests hand it to
# `rm -rf` and a variable that came out empty would take the root with it.

test "a file moves, and its new parent appears with it" {
  sh("rm -rf /tmp/monty-sys-test")
  mkdir("/tmp/monty-sys-test")
  write("/tmp/monty-sys-test/a.txt", "one")
  assert exists("/tmp/monty-sys-test/a.txt")
  move("/tmp/monty-sys-test/a.txt", "/tmp/monty-sys-test/deep/b.txt")
  assert not exists("/tmp/monty-sys-test/a.txt")
  assert read("/tmp/monty-sys-test/deep/b.txt") == "one"
  sh("rm -rf /tmp/monty-sys-test")
}

test "a copy leaves the original where it was" {
  sh("rm -rf /tmp/monty-sys-test")
  mkdir("/tmp/monty-sys-test")
  write("/tmp/monty-sys-test/a.txt", "one")
  copy("/tmp/monty-sys-test/a.txt", "/tmp/monty-sys-test/b.txt")
  assert read("/tmp/monty-sys-test/a.txt") == "one"
  assert read("/tmp/monty-sys-test/b.txt") == "one"
  sh("rm -rf /tmp/monty-sys-test")
}

test "moving onto something that is already there is refused" {
  sh("rm -rf /tmp/monty-sys-test")
  mkdir("/tmp/monty-sys-test")
  write("/tmp/monty-sys-test/a.txt", "one")
  write("/tmp/monty-sys-test/b.txt", "two")
  assert fails {
    move("/tmp/monty-sys-test/a.txt", "/tmp/monty-sys-test/b.txt")
  }
  assert read("/tmp/monty-sys-test/b.txt") == "two"
  assert fails {
    move("/tmp/monty-sys-test/ghost.txt", "/tmp/monty-sys-test/c.txt")
  }
  sh("rm -rf /tmp/monty-sys-test")
}

test "a digest is the hex of the UTF-8 bytes" {
  assert md5("") == "d41d8cd98f00b204e9800998ecf8427e"
  assert md5("abc") == "900150983cd24fb0d6963f7d28e17f72"
  assert sha1("abc") == "a9993e364706816aba3e25717850c26c9cd0d89d"
  assert sha256("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
}

test "making a directory twice is success both times" {
  sh("rm -rf /tmp/monty-sys-test")
  mkdir("/tmp/monty-sys-test/one/two")
  mkdir("/tmp/monty-sys-test/one/two")
  assert exists("/tmp/monty-sys-test/one/two")
  sh("rm -rf /tmp/monty-sys-test")
}

test "writing asks whatever answers for the disk" {
  provide MemFs(Map()) {
    write("notes/a.txt", "one")
    assert read("notes/a.txt") == "one"
    assert exists("notes/a.txt")
    assert not exists("/tmp")
    assert fails {
      mkdir("/tmp/monty-sys-test")
    }
  }
  assert not exists("notes/a.txt")
}

layer _Shell(line: str[]): Proc {
  fn args() -> str[] => line
  fn env(name: str) -> str? => if name == "HOME" { "/home/ada" } else { missing }
  fn sh(command: str) -> {code: num, out: str, err: str} => {code: 3, out: command, err: "e"}
}

test "a program can be given its command line" {
  provide _Shell(["a", "b"]) {
    assert args() == ["a", "b"]
    assert env("HOME") == "/home/ada"
    assert env("PATH") == missing
    assert sh("true") == {code: 3, err: "e", out: "true"}
    assert fails {
      flags({about: "", name: "x", options: []}, ["--help"])
    }
    assert fails {
      cwd()
    }
  }
}

test "an odd variable name is only missing" for name in ["", "A=B"] {
  assert env(name) == missing
}
