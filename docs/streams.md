# Streams

> Design note. Implemented, including sockets.

> A stream is a lazy, single-use sequence. A `for` loop pulls one element at a
> time, allowing you to process unbounded sources with an ordinary loop.

Most values in Monty are eager. A list exists completely in memory, a `Dist`
holds a fixed sample vector, and a notebook cell is a rerunnable unit. Eager
evaluation works well for data at rest, but it does not fit data that arrives
over time: a growing log file, lines piped into a process, new files appearing
in a directory, or frames coming from a camera. This note introduces the
smallest value type that handles incoming data and explains where laziness
ends.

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

`Stream[T]` is a built-in generic type, alongside `T[]` and `Dist[T]`. Three
builtins produce a `Stream[str]`:

- `stdin()` yields each line piped into the process and stops at EOF.
- `tail(path)` follows a file from its current end and yields each complete
  line as it is written. It never ends. It does not re-read existing lines; for
  that, use `read(path).lines()`. The two compose naturally.
- `watch(pattern)` polls a glob pattern and yields each matching path once. It
  yields existing files first and then yields new files as they appear. It
  never ends.

Streams support exactly two operations: `for` pulls elements one at a time, and
`take(n)` returns a new stream limited to at most `n` elements. While `take`
bounds a stream from the outside, `break` exits a loop from the inside. That
lets you write combinators such as take-while:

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

Without `break`, that loop would keep pulling from an endless source long
after receiving the last value that it wanted. When you genuinely want a
monitor to run indefinitely, write an ordinary loop without `break` and stop it
with Ctrl-C—just as you would stop `tail(1)`.

Strings also gained the splitting methods needed for text files: `s.lines()`
and `s.split(sep)` both return `str[]`. `read(path).lines()` is the eager
counterpart to `tail(path)`.

## Generators

Any function that contains `yield` returns a `Stream`. Generators let you
define streams in user code instead of relying exclusively on `stdin`, `tail`,
and `watch`:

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

A generator's return type is `Stream[T]`, either written explicitly or inferred
from its `yield` statements. A generator finishes when execution reaches the
end of its body or hits a bare `return`. Writing `return value` inside a
generator is a checker error because stream values must be produced with
`yield`. Using `yield` outside a function is also an error. Generator bodies
run lazily: nothing runs until the first pull, and calling `.take(2)` never
executes the body past its second `yield`.

Because Monty has no `while` loop, a generator can run no longer than its input
streams allow. User-defined generators transform and filter streams, while
unbounded sources remain limited to the three builtins. That keeps unbounded
iteration explicit until general unbounded loops justify themselves.

## Rules

1. A stream SHOULD be pull-based and single-use. The consumer's loop controls
   the pace, nothing buffers indefinitely, and looping over an already-consumed
   stream yields no elements. Streams print with their label, such as
   `<stream tail server.log>`, making it visually obvious that a stream is not
   a list.
2. A stream SHOULD NOT support `len`, indexing, slicing, `map`, or arithmetic.
   Operations that require the whole sequence belong on lists; collect the
   stream with a `for` loop first if you need them. That keeps eager semantics
   as the default and laziness as the exception.
3. You SHOULD NOT build a distribution directly from a stream. Calling `count`
   over an unbounded source has no fixed sample vector. The boundary between
   incoming data and statistical evidence is a `for` loop body that processes
   one bounded item at a time.
4. In a notebook, a cell that contains an unbounded loop never finishes and
   blocks every cell that depends on it. That behaviour is honest. Use `take`
   in a notebook, or run a long-lived monitor as a script instead.
5. Model calls inside a stream loop SHOULD use the standard cache, and they
   already do. If a `watch` loop crashes and you rerun it, Monty skips every
   model call that previously succeeded. That applies the "let it crash"
   principle from `docs/errors.md` to long-running monitors.

## Sockets

A socket is a two-way conversation rather than a one-way sequence of lines. It
therefore has its own type (`Socket`):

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

This design resolves the questions that this note originally left open and
identifies what remains deferred:

1. **Framing belongs to the caller.** `send` writes the exact text that you
   pass and appends nothing. `lines()` performs newline-framed reading as one
   straightforward default for v1. Byte- and length-framed operations sit
   alongside it: `read_line()`, `read(n)`, `read_all()`, `read_raw(n)`, and
   `send_raw(bytes)` share one underlying buffer and leave `send` unchanged.
   `docs/web.md` builds HTTP on top of these primitives.
2. **Timeouts are explicit.** `connect` accepts `timeout:` for establishing the
   connection (defaulting to ten seconds). `lines(idle: 5s)` fails the read if
   the peer sends nothing for longer than that duration. An unresponsive peer
   is treated as a failure that stops the cell, matching `errors.md`.
3. **Closing ends the stream.** When the remote end closes the connection,
   `lines()` yields any remaining data and then stops, just like `stdin()` at
   EOF.
4. **`serve(port)` binds loopback only** and yields one `Socket` per caller
   sequentially, matching every other server that Monty starts. Handling one
   conversation at a time is what a single-threaded interpreter can support
   cleanly. Concurrent connections wait for future evaluator work.
5. **`connect` and `serve` are effectful.** A notebook cell that opens a
   network socket runs only when you explicitly ask it to run.

Three areas remain deferred: concurrency, higher-level request/response
protocols above raw lines, and whether a served notebook and a served socket
share the same abstraction. Those topics belong with the lazy-evaluator work
referenced in the README under LOTUS and Palimpzest.

## Proposed next steps

- Add `stream.map(f)` and `stream.filter(f)` as convenience methods; a
  three-line generator can already express either operation.
- Support `video(path, live: true)` returning `Stream[Image]` from a camera,
  which will test rule 3 directly.
- Add concurrent `serve` after the evaluator work lands.

## Sources

- McIlroy, Pinson and Tague,
  [UNIX Time-Sharing System: Foreword](https://archive.org/details/bstj57-6-1899)
  (Bell System Technical Journal, 1978). Introduces streams of lines piped
  between processes, the model that `stdin` and `tail` follow.
- Griswold and Griswold,
  [The Icon Programming Language](https://www2.cs.arizona.edu/icon/books.htm)
  (3rd edition, 1996). Describes generators as lazy sequences driven by loops.
- Hoare,
  [Communicating Sequential Processes](https://www.cs.cmu.edu/~crary/819-f09/Hoare78.pdf)
  (Communications of the ACM, 1978). Explains why a conversation over a
  channel differs from a sequence, motivating a dedicated `Socket` type.
- Czaplicki and Chong,
  [Asynchronous Functional Reactive Programming for GUIs](https://people.seas.harvard.edu/~chong/pubs/pldi13-elm.pdf)
  (PLDI 2013). Describes the push-based model that this design rejects; Elm
  later removed signals for similar reasons.
- Patel et al., [LOTUS](https://arxiv.org/abs/2407.11418) (2024), and
  Liu et al., [Palimpzest](https://arxiv.org/abs/2405.14696) (2024).
  Explore lazy, batched evaluation over model calls—machinery that streams
  should eventually share.
