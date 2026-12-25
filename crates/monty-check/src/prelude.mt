# What a program can reach outside itself. The host answers each of these
# when nothing is provided, and the builtins that touch the world go through
# them, so `read(path)` and `Fs.read(path)` have the same provider.

## Files.
service Fs {
  ## The text of a file.
  fn read(path: str) -> str
  ## The bytes of a file, as numbers from 0 to 255.
  fn read_bytes(path: str) -> num[]
  ## Replaces a file's text.
  fn write(path: str, text: str) -> nil
  ## Whether anything is at a path.
  fn exists(path: str) -> bool
  ## The paths that match a pattern.
  fn files(pattern: str) -> str[]
}

## The network.
service Net {
  ## Opens a connection.
  fn connect(host: str, port: num, timeout: dur = 30s, tls: bool = false) -> Socket
  ## Every connection that arrives at a port.
  fn serve(port: num) -> Stream[Socket]
}

## The local models.
service Model {
  ## An answer about a piece of text.
  fn ask(question: str, about: str) -> str
}

## The time, in seconds since 1970.
service Clock {
  fn now() -> num
  fn sleep(time: dur) -> nil
}

## The process and its environment.
service Proc {
  ## What the program was called with.
  fn args() -> str[]
  ## An environment variable.
  fn env(name: str) -> str?
  ## Runs a shell command.
  fn sh(command: str) -> {code: num, out: str, err: str}
}

## Chance.
service Random {
  ## A number from 0 up to 1.
  fn next() -> num
}
