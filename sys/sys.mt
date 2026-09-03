# The machine outside the program: environment, paths and processes.
#
# Reading and running are effects, so notebook cells that use them wait
# for an explicit run.
#
#     use "sys"
#     sys.env("HOME")
#     sys.sh("git rev-parse HEAD")

## The environment variable [name], or missing when it is unset.
native fn env(name: str) -> str?

## The current working directory.
native fn cwd() -> str

## Write [text] to [path], creating or replacing the file.
native fn write(path: str, text: str) -> nil

## Whether [path] is there at all, as a file or as a directory.
native fn exists(path: str) -> bool

## Make [path] a directory, and its parents with it. A directory that is
## already there is success, so this needs no guard in front of it.
native fn mkdir(path: str) -> nil

## Move [source] onto [dest], making the parent of [dest] on the way.
## An existing [dest] is refused, because the file that would go under
## the wheels is not the one the caller named. Ask [exists] first and
## pick another name.
native fn move(source: str, dest: str) -> nil

## Copy [source] to [dest], under the same rules as [move].
native fn copy(source: str, dest: str) -> nil

## Run [command] through the shell and capture what it did.
native fn sh(command: str) -> {code: num, err: str, out: str}

## [n] bytes of entropy from the operating system, each 0 to 255. The
## in-language distributions are seeded and repeatable on purpose, so a
## nonce or key must come from here.
native fn random(n: num where it >= 1) -> num[]

## The MD5 digest of a string's UTF-8 bytes, as lowercase hex. For change
## detection, not for security.
native fn md5(text: str) -> str

## The SHA-1 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha1(text: str) -> str

## The SHA-256 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha256(text: str) -> str

# The box is a literal, never a variable, because these tests hand it to
# `rm -rf` and a variable that came out empty would take the root with it.

test "a file moves, and its new parent appears with it" {
  sh("rm -rf /tmp/monty-sys-test")
  write("/tmp/monty-sys-test/a.txt", "one")
  assert exists("/tmp/monty-sys-test/a.txt")
  move("/tmp/monty-sys-test/a.txt", "/tmp/monty-sys-test/deep/b.txt")
  assert not exists("/tmp/monty-sys-test/a.txt")
  assert read("/tmp/monty-sys-test/deep/b.txt") == "one"
  sh("rm -rf /tmp/monty-sys-test")
}

test "a copy leaves the original where it was" {
  sh("rm -rf /tmp/monty-sys-test")
  write("/tmp/monty-sys-test/a.txt", "one")
  copy("/tmp/monty-sys-test/a.txt", "/tmp/monty-sys-test/b.txt")
  assert read("/tmp/monty-sys-test/a.txt") == "one"
  assert read("/tmp/monty-sys-test/b.txt") == "one"
  sh("rm -rf /tmp/monty-sys-test")
}

test "moving onto something that is already there is refused" {
  sh("rm -rf /tmp/monty-sys-test")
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
