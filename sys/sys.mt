## The machine outside the program: environment, paths and processes.
## Reading and running are effects, so notebook cells that use them wait
## for an explicit run.
## The environment variable [name], or missing when it is unset.
native fn env(name: str) -> str?

## The current working directory.
native fn cwd() -> str

## Write [text] to [path], creating or replacing the file.
native fn write(path: str, text: str) -> nil

## Run [command] through the shell and capture what it did.
native fn sh(command: str) -> {code: num, err: str, out: str}
