# Streams

> Design note. Implemented, including sockets.

> A stream is a lazy, single-use sequence. `for` pulls one element at a
> time, so an unbounded source is an ordinary loop.

Monty's values are eager. A list exists all at once, a `Dist` is a fixed
sample vector, a notebook cell is a rerunnable unit. That is right for
data at rest and wrong for data that arrives: a log that grows, lines
piped into a process, files landing in a folder, frames from a camera.
This note adds the smallest value kind that covers arrival, and draws
the line where laziness stops.

## What is implemented

```monty
for line in stdin() {                       # lines piped into monty run
  print(line)
}

for line in tail("server.log") {            # follow a growing file
  if "ERROR" in line {
    print(line)
  }
}

for path in watch("inbox/*.jpg") {          # files as they land
  let hits = image(path).find("person") @ 0.8
  print(path, len(hits))
}

for line in stdin().take(100) { }           # bound an unbounded source
```

`Stream[T]` is a type like `T[]` and `Dist[T]`. Three builtins produce
one, all `Stream[str]`:

- `stdin()` yields each line piped to the process, and ends at EOF.
- `tail(path)` follows a file from its current end, yielding each
  complete line as it is written. It never ends. History is not
  re-read; that is `read(path).lines()`, and the two compose.
- `watch(pattern)` polls a glob and yields each path once, existing
  files first, then new ones as they appear. It never ends.

A stream supports exactly two things. `for` pulls elements one at a
time, and `take(n)` returns the stream bounded to n elements. `take`
bounds a stream from outside; `break` leaves a loop from inside, which
is what makes a combinator like take-while expressible:

```monty
fn until[T](source: Stream[T], stop: fn(T) -> bool) -> Stream[T] {
  for value in source {
    if stop(value) {
      break
    }
    yield value
  }
}
```

Without `break` that loop would keep pulling an endless source forever
after the last value it wanted. A monitor that should run forever simply
loops forever, and ctrl-c is the supervisor, as it is for tail(1).

Strings gained the decomposition that files need: `s.lines()` and
`s.split(sep)` return `str[]`. `read(path).lines()` is the eager
counterpart of `tail(path)`.

## Generators

A function that contains `yield` returns a `Stream`, so streams have a
user-space constructor and stdin, tail and watch stop being special.

```monty
fn errors(lines: Stream[str]) -> Stream[str] {
  for line in lines {
    if "ERROR" in line {
      yield line
    }
  }
}

for line in errors(tail("server.log")).take(10) {
  print(line)
}
```

The return type is `Stream[T]`, written or inferred from the yields. A
generator ends by falling off its body or by a bare `return`; `return
value` inside one is a checker error, because a stream's values arrive
by yield. `yield` outside a function is an error. The body runs lazily:
nothing executes until the first pull, and a `take(2)` never runs the
body past its second yield.

Because monty has no `while`, a generator is as bounded as its inputs.
It transforms and filters streams; the unbounded sources stay the three
builtins. That is a constraint today and a feature until an unbounded
loop earns its place.

## Rules

1. A stream SHOULD be pull-based and single-use. The consumer's loop
   sets the pace, nothing buffers unboundedly, and a second loop over a
   consumed stream sees nothing. The label prints in the value's
   presentation, `<stream tail server.log>`, so a stream is visibly not
   a list.
2. A stream SHOULD NOT support `len`, indexing, slicing, `map`, or
   arithmetic. Anything that needs the whole sequence at once belongs to
   lists; a program that wants those collects with `for` first. This
   keeps eager semantics the default and laziness the exception.
3. A distribution SHOULD NOT be built from a stream. `count` over an
   unbounded source has no sample vector. The boundary between arrival
   and evidence is a `for` body that processes one bounded item at a
   time.
4. In a notebook, a cell holding an unbounded loop never becomes ready,
   and blocks its dependents. That is honest, and the fix is `take` or
   a script. The notebook is not the place for a resident monitor.
5. Model calls inside a stream loop SHOULD go through the ordinary
   cache, and do. A watch loop that re-runs after a crash repeats no
   call that already succeeded; this is the let-it-crash story from
   `docs/errors.md` applied to monitors.

## Sockets

A socket is not a stream of lines, it is a conversation, so it is a value
of its own.

```monty
let sock = connect("127.0.0.1", 8080, timeout: 5s)
sock.send("ping\n")
for line in sock.lines(idle: 10s) {
  print(line)
}
sock.close()

for caller in serve(8080) {
  for line in caller.lines().take(1) {
    caller.send("got ${line}\n")
  }
  caller.close()
}
```

The design answers the questions this note once left open, and names what
it does not answer.

1. Framing is the caller's. `send` writes exactly its text and nothing
   more. Reading is newline-framed through `lines()`, one honest choice
   for v1 rather than the only one forever. Byte and length-framed
   reads exist beside it, `read_line()`, `read(n)`, `read_all()`,
   `read_raw(n)` and `send_raw(bytes)` share one buffer and leave
   `send` unchanged. `docs/web.md` builds HTTP on them.
2. Timeouts are explicit. `connect` takes `timeout:` for establishment,
   ten seconds by default, and `lines(idle: 5s)` fails the read when the
   far end goes silent for longer. A misbehaving far end is a failure and
   stops the cell, per `errors.md`.
3. A closed far end ends the stream. `lines()` yields what remains and
   stops, the same shape as `stdin()` at EOF.
4. `serve(port)` binds loopback only, like every server monty starts, and
   yields one `Socket` per caller, sequentially. One conversation at a
   time is what a single-threaded interpreter can honestly offer, and
   concurrent connections wait for the evaluator work, as before.
5. `connect` and `serve` are effectful calls, so a notebook cell that
   opens a conversation runs only when asked.

What still waits is concurrency, request and response protocols above the
line level, and whether a served notebook and a served socket are the same
thing. Those stay with the lazy-evaluator work the README names under
LOTUS and Palimpzest.

## Proposed next steps

- `stream.map(f)` and `stream.filter(f)` as sugar; a three-line
  generator already does both jobs.
- `video(path, live: true)` yielding `Stream[Image]` from a camera,
  which makes rule 3 load-bearing.
- concurrent `serve`, after the evaluator work.

## Sources

- McIlroy, Pinson and Tague,
  [UNIX Time-Sharing System: Foreword](https://archive.org/details/bstj57-6-1899)
  (Bell System Technical Journal, 1978). Streams of lines between
  processes, the model stdin and tail copy.
- Griswold and Griswold,
  [The Icon Programming Language](https://www2.cs.arizona.edu/icon/books.htm)
  (3rd edition, 1996). Generators as lazy sequences a loop drives.
- Hoare,
  [Communicating Sequential Processes](https://www.cs.cmu.edu/~crary/819-f09/Hoare78.pdf)
  (Communications of the ACM, 1978). Why a conversation over a channel
  is a different object from a sequence, the reason sockets wait.
- Czaplicki and Chong,
  [Asynchronous Functional Reactive Programming for GUIs](https://people.seas.harvard.edu/~chong/pubs/pldi13-elm.pdf)
  (PLDI 2013). The push model this note rejects; Elm later removed
  signals for the same reason monty avoids them.
- Patel et al., [LOTUS](https://arxiv.org/abs/2407.11418) (2024), and
  Liu et al., [Palimpzest](https://arxiv.org/abs/2405.14696) (2024).
  Lazy, batched evaluation over model calls, the machinery streams
  ultimately want to share.
