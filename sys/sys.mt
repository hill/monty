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

## Run [command] through the shell and capture what it did.
native fn sh(command: str) -> {code: num, err: str, out: str}

## [n] bytes of entropy from the operating system, each 0 to 255. The
## in-language distributions are seeded and repeatable on purpose, so a
## nonce or key must come from here.
native fn random(n: num where it >= 1) -> num[]
