# The builtins, as declarations.
#
# monty's builtins live in the checker and the interpreter, which means their
# signatures are Python and their descriptions were nowhere. This file is
# where they are written down. It is ordinary monty, so the checker validates
# every [name] reference in it and tests/test_doc.py fails when a builtin is
# added without a description here.
#
# Nothing here is executed. `native fn` declares a name and a type, and the
# implementation is the interpreter itself.
#
#     monty doc monty/builtins.mt
#     monty doc --json monty/builtins.mt

# ---- core ---------------------------------------------------------------

## Write values to standard output, separated by spaces, with a trailing
## newline. Every value prints in its canonical presentation, the same one the
## repl uses, so a distribution prints as a distribution.
native fn print(value: str) -> nil

## How many elements a list holds, characters a string holds, or samples a
## distribution carries.
##
##     len([1, 2, 3])
##     len("héllo")
##
## Characters, not bytes. A non-ASCII string is shorter than its encoding.
native fn len(value: str) -> num

## The field names of a record, in the order they were written. A record's
## fields are part of its type, so this is for code that must work over a
## shape it discovers at run time, such as a database driver building a query.
native fn fields(record: str) -> str[]

## Stop the program with a message. Failure is not absence. Use [missing] for
## a value that is not there and `fail` for a program that cannot go on.
native fn fail(message: str) -> nil

## The whole numbers from zero up to, and not including, a bound. With two
## arguments it starts at the first instead, which is what a loop over a band
## of an image wants.
##
##     range(3)
##     range(150, 190)
native fn range(bound: num) -> num[]

## The text of a value in its canonical presentation.
native fn str(value: num) -> str

## Read a number out of text. Fails when the text is not a number, so guard
## it with [is_null] style checks or validate through [as] instead.
native fn num(text: str) -> num

# ---- collections --------------------------------------------------------

## An empty, mutable map. A key must have an order, so records cannot key a
## map. `m[k]` fails on an absent key and `m.get(k)` hands back [missing], so
## a program says which absence it can live with.
##
##     let counts = Map()
##     counts["the"] = 2
native fn Map[K: ord, V]() -> Map[K, V]

## A mutable set. With no argument it starts empty. A list seeds it, and
## duplicates fall away.
##
##     let seen = Set([1, 1, 2])
native fn Set[T: ord](items: T[]) -> Set[T]

# ---- numbers ------------------------------------------------------------

## Distance from zero. Lifts over a distribution, so `abs` of a `Dist[num]`
## is a `Dist[num]`.
native fn abs(x: num) -> num

## The largest whole number that is not greater than x.
native fn floor(x: num) -> num

## The nearest whole number. A half rounds to the even neighbour, so
## `round(2.5)` is 2 and `round(3.5)` is 4. This is Python's rule, and it
## keeps a long column of rounded numbers from drifting upward.
native fn round(x: num) -> num

## The smallest element of a list of numbers.
native fn min(values: num[]) -> num

## The largest element of a list of numbers.
native fn max(values: num[]) -> num

## The total of a list of numbers.
native fn sum(values: num[]) -> num

# ---- distributions ------------------------------------------------------

## A distribution over the elements of a list, each equally likely.
##
##     let die = choice([1, 2, 3, 4, 5, 6])
native fn choice(options: num[]) -> Dist[num]

## A normal distribution with the given mean and standard deviation.
##
##     gauss(100, 15)
native fn gauss(mean: num, sd: num) -> Dist[num]

## A uniform distribution over a range, lower bound included.
native fn uniform(low: num, high: num) -> Dist[num]

## A coin that comes up true with the given probability.
native fn bernoulli(chance: num) -> Dist[bool]

## Condition a distribution on evidence, keeping only the samples where the
## evidence held. The result is the posterior. Use [ess] to see how many
## samples survived, because a narrow condition leaves few.
##
##     given(gauss(100, 15), gauss(100, 15) > 110)
native fn given(prior: Dist[num], evidence: Dist[bool]) -> Dist[num]

## The probability that evidence holds, as a number between zero and one.
##
##     p(gauss(0, 1) > 0)
native fn p(evidence: Dist[bool]) -> num

## The probability that evidence holds. The same as [p], kept because it reads
## better beside a slider in a notebook.
native fn prob(evidence: Dist[bool]) -> num

## The average of a distribution's samples.
native fn mean(d: Dist[num]) -> num

## The standard deviation of a distribution's samples. Samples pair by index,
## so `sd(d - d)` is exactly zero for any d.
native fn sd(d: Dist[num]) -> num

## One draw from a distribution.
native fn sample(d: Dist[num]) -> num

## The effective sample size, which is how many samples still carry weight
## after conditioning. A low number means the answer rests on few samples and
## should not be trusted.
native fn ess(d: Dist[num]) -> num

## Fix the seed for every distribution in the process, so a run repeats.
## Tests seed themselves, so this is for a script that wants the same answer
## twice.
native fn seed(value: num) -> nil

## Record an observation against a distribution in a notebook, so a cell can
## show how evidence moved a belief. Takes named arguments.
native fn observe(d: Dist[num]) -> nil

# ---- views --------------------------------------------------------------

## A histogram of a distribution. A `View` renders in the repl, a notebook and
## the website, and carries no further operations.
##
##     hist(gauss(0, 1))
native fn hist(d: Dist[num]) -> View

## A box plot of a distribution, showing the quartiles and the whiskers.
native fn boxplot(d: Dist[num]) -> View

## A smoothed density curve for a distribution.
native fn density(d: Dist[num]) -> View

## A number a reader can move in a notebook. Every cell that depends on it
## recomputes. Takes named arguments for `value`, `step` and `label`.
##
##     slider(0, 1, value: 0.5, step: 0.05, label: "Cutoff")
native fn slider(low: num, high: num) -> num

# ---- media --------------------------------------------------------------

## An image on disk. The path resolves against the working directory, because
## data is an input to a program. Nothing loads until an operation needs it.
##
##     let photo = image("desk.jpg")
native fn image(path: str) -> Image

## An audio file on disk. Slicing gives a clip that keeps its offset, so
## `call[10s:45s]` knows where it came from.
native fn audio(path: str) -> Audio

## A video file on disk. Needs ffmpeg for frames and for slicing.
native fn video(path: str) -> Video

## A colour from its channels, each a whole number from 0 to 255. A fourth
## argument is the alpha, which defaults to opaque. A channel outside the
## range fails rather than clamping, because a clamp is information thrown
## away in silence.
##
##     rgb(30, 30, 46)
##     rgb(30, 30, 46, 128)
native fn rgb(red: num, green: num, blue: num) -> Colour

## A colour from CSS hex notation, in the `#rgb`, `#rgba`, `#rrggbb` and
## `#rrggbbaa` forms. There is no colour literal in monty because `#` opens a
## comment, so this is how a colour is written down.
##
##     colour("#1e1e2e")
native fn colour(hex: str) -> Colour

# ---- files and input ----------------------------------------------------

## Every path matching a glob, sorted.
##
##     files("receipts/*.jpg")
native fn files(pattern: str) -> str[]

## The whole contents of a text file.
native fn read(path: str) -> str

## Standard input as a lazy stream of lines, so a program can start work
## before the input ends.
native fn stdin() -> Stream[str]

## A file as a stream of lines that does not end, the way `tail -f` follows a
## log. The stream yields each new line as it is written.
native fn tail(path: str) -> Stream[str]

## A path as a stream that yields once per change, for a program that should
## rerun when a file is edited.
native fn watch(path: str) -> Stream[str]

# ---- json ---------------------------------------------------------------

## Read a JSON file. The result is [Json], which has no fields and no methods
## until it passes through [as], the one door into typed code.
##
##     let orders = json("orders.json") as Order[]
native fn json(path: str) -> Json

## Read JSON out of a string, rather than off disk.
native fn json_text(text: str) -> Json

## Turn any monty value into [Json], for a program that has to send data
## rather than read it.
native fn json_of(value: num) -> Json

## Serialise [Json] to text, ready to write or POST.
native fn json_str(value: Json) -> str

## The names in a JSON object, sorted. This opens the [Json] box on purpose,
## for a driver that must read data whose shape it discovers at run time.
## Prefer [as] wherever the shape is known.
native fn json_names(value: Json) -> str[]

## One member of a JSON object, or [missing] when it is absent.
native fn json_at(value: Json, name: str) -> Json?

## Build a JSON object from a list of names and a matching list of values.
## For a driver assembling a row whose columns are known only at run time.
native fn json_object(names: str[], values: Json[]) -> Json

## The kind of a [Json] value, one of "null", "bool", "number", "string",
## "array" or "object". For a driver that must branch on a shape it discovers
## at run time. Prefer [as] wherever the shape is known.
native fn json_kind(value: Json) -> str

## The elements of a JSON array, each still [Json]. Anything that is not an
## array stops the program.
native fn json_items(value: Json) -> Json[]

# ---- digests ------------------------------------------------------------

## The MD5 digest of a string's UTF-8 bytes, as lowercase hex. monty has no
## bytes type, so the encoding is fixed here. For change detection, not for
## security.
native fn md5_hex(text: str) -> str

## The SHA-1 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha1_hex(text: str) -> str

## The SHA-256 digest of a string's UTF-8 bytes, as lowercase hex.
native fn sha256_hex(text: str) -> str

# ---- network ------------------------------------------------------------

## Open a TCP connection, wrapped in TLS against the platform trust store when
## asked. Takes named arguments for `port` and `tls`. A refused connection, a
## timeout or a TLS failure stops the program.
##
##     connect("example.org", port: 443, tls: true)
native fn connect(host: str) -> Socket

## Listen on a port and yield each connection as it arrives. Loopback only.
native fn serve(port: num) -> Stream[Socket]

# ---- foreign memory -----------------------------------------------------

## A one-word box that a foreign function can write into, for a C API that
## returns a value through an out parameter.
native fn cell() -> cell

## The address of a cell, to pass where C wants a pointer.
native fn cell_ptr(box: cell) -> ptr

## Read a cell back as text, or [missing] when it holds no string.
native fn cell_str(box: cell) -> str?

## A pointer built from an address.
native fn ptr_of(address: num) -> ptr

## The null pointer.
native fn null() -> ptr

## Whether a pointer is null. C reports failure by handing back nothing, so
## this is the check after a foreign call that allocates.
native fn is_null(p: ptr) -> bool

## The code point of the first character of a string, so monty can do its own
## byte arithmetic.
native fn ord(text: str) -> num

## The one-character string for a code point.
native fn chr(code: num) -> str
