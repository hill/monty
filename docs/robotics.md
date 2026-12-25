# Units, frames and learned policies

> Design note. Implemented, apart from what "Not built" lists.

A learned policy fails without an error. It takes joint angles in the wrong
unit, or a quaternion in the wrong order, and answers with a plausible motion.
[vla-eval](https://arxiv.org/abs/2603.13966) reports one wrong source of robot
state that took a model from 97.8% to 42%. These rules move that class of
mistake to the checker.

## Units

1. `num[m/s^2]` is a number type. A unit is any name, and nothing declares it.
2. `*` and `/` combine units. `+`, `-`, `%` and the comparisons want the same
   unit on both sides. Factors that cancel leave a plain `num`.
3. `m` and `mm` are unrelated. A conversion is a number whose unit is a rate,
   `num[m/mm]`.
4. A number written out takes the unit of an annotation on a `let`, a
   parameter's default or a `where`. It does not take one from the parameter
   it is passed to, because the unit is out of sight there.
5. `0` fits any unit. So does a number after `within`.
6. `as` puts a unit on a plain number or takes one off. It refuses to turn one
   into another.
7. `num[U]` with `U` a type parameter is any unit. The checker solves for one
   open unit at a time.
8. `sum`, `mean`, `sd`, `min` and `max` of a column keep its unit.
9. The unit is gone at run time. A `Column[num[m]]` is the same packed
   doubles as a `Column[num]`.

`dur` stays a type of its own. `d / 1s` gives it as a plain number.

## The `lit` bound

`fn at[F: lit](frame: F)` gives `F` the string that was written in the call,
where a plain parameter would widen it to `str`. That is how a frame's name
gets into a type. A string worked out at run time is refused.

## Frames

A `Rotation[A, B]` takes a direction measured in `B` and gives it measured in
`A`. Both names are fields, so they also survive in data and `as` checks them.
A quaternion's parts are fields named `qw` to `qz`, so its storage order is
stated once, in the name of the function that reads it.

`to_axis_angle` takes the shorter way round. `long: true` keeps an angle past
pi, for a policy trained on code that skipped that step.

## Policies

`merge` lays a new chunk over what is left of the old one and drops the steps
that passed while the policy was thinking. `rehearse` runs that loop against a
pretend clock, with a deadline after which a call is given up on. Nothing in
it knows about a network or a motor.

`openpi` and `ask` talk to an openpi policy server.

1. A late answer is `missing` and not an error. monty cannot catch an error,
   and a robot has to carry on.
2. After a late answer the connection is dropped. The old reply would
   otherwise be read as the answer to the next observation.
3. The server does not name its actions, so the caller does. A count that
   differs is refused, and so is a number that is not finite.
4. Images go channels first by default. openpi's ALOHA policy takes no other
   order, and its DROID and LIBERO policies take either.
5. The bytes are packed in `crates/monty-std/src/robot/openpi.rs`. Two camera
   images are 300,000 bytes, too many to mask one at a time in monty.
6. A provider is not gone around. Under a provided `Net`, `Fs`, `Proc` or
   `Clock`, a call that needs the real one stops with a message.
7. A server that is thinking may leave a new connection waiting. Time that runs
   out while reconnecting makes the answer late, like any other.

`drive` runs the plan of a `rehearse` on the real clock.

1. The whole question runs on a thread, with any reconnection. The loop never
   waits for the network.
2. A tick that passed while `observe` or `act` was busy is skipped, along with
   its step. Replaying it would leave the robot behind the clock for good.
3. If the policy fails, `act` gets `missing` before the program stops. An
   error in `observe` or `act` stops it at once, so the robot's own
   controller still needs a timeout.
4. A question still open when `drive` ends is hung up on. The next `ask`
   reconnects.

## Camera frames

`frames` cuts an episode's images out of its video with ffmpeg, and stops with
a message where that is not installed. Image `i` goes with row `i` of the
episode. A video with too few frames is refused, because the images would no
longer line up with the rows.

The images wait in a temporary folder as PNG files, and each is decoded when a
program looks at it. The folder goes with the last image. A process that is
killed leaves it behind.

## Not built

- A client for LeRobot's policy server, which speaks gRPC.
- Hard timing. `drive` sleeps between ticks in an ordinary process, so the
  system can wake it late.
- A bound on name lookup. A deadline covers connecting and everything after
  it, and the system decides how long finding the address may take. `drive`
  keeps ticking through that and `ask` does not.
- Datasets that keep camera images in Parquet and not in video.
- LeRobot datasets older than v3, which are refused by name.
- A mark on a function that moves hardware.

`crates/monty-std/src/robot/tests.mt` states the behaviour in monty, and
`tests.rs` beside it checks the bytes and the timing against a server on the
loopback. `demos/robots` has programs to run.
