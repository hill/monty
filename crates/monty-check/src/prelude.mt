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

## The local models, which read what a program cannot. `img.find`, `~` and the
## rest of the media operations go through here, so one layer answers for all
## of them.
service Model {
  ## An answer about a piece of text.
  fn ask(question: str, about: str) -> str
  ## An answer about pictures, in order when they are frames of one video.
  fn look(question: str, pictures: Image[]) -> str
  ## What pictures show.
  fn describe(pictures: Image[]) -> str
  ## The fields a JSON schema names, read off a picture.
  fn extract(picture: Image, schema: Json) -> Json
  ## The text in a picture.
  fn read(picture: Image) -> str
  ## Where something is in a picture, in pixels from its top left corner. A
  ## score only ranks the hits, unless the detector is calibrated. Then it is
  ## the probability that the hit is right.
  fn detect(picture: Image, query: str) -> {
    found: {x: num, y: num, width: num, height: num, score: num}[],
    calibrated: bool = false,
  }
  ## What is said in a recording, timed from where the recording starts.
  fn transcribe(recording: Audio) -> {text: str, words: {word: str, start: dur, end: dur}[]}
  ## A text as a direction. Texts that mean alike point alike.
  fn embed(text: str) -> num[]
  ## A picture as a direction, among the texts that describe it.
  fn embed_image(picture: Image) -> num[]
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
