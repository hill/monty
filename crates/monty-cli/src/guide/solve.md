# Solving

`solve` does the numerical work a mechanism needs. A differential equation takes a function that gives the rate of each part of the state, by the same names.

```monty
use "solve"
use "math"

type Village = {
  well: num,
  ill: num,
}

fn change(t: num, v: Village) -> Village {
  let caught = 0.5 * v.well * v.ill / 1000
  return {well: -caught, ill: caught - 0.1 * v.ill}
}

test "an outbreak" {
  let run = solve.ode(change, {well: 999, ill: 1}, range(0, 101))
  assert len(run.states) == 101
  assert run.last.well < 20
  # Any moment in between can be asked for.
  assert solve.state_at(run, 20.5).ill > run.states[20].ill
}

test "stop at an event" {
  let fall = solve.ode(
    fn(t: num, s: {height: num, speed: num}) => {height: s.speed, speed: -9.81},
    {height: 20, speed: 0},
    [0, 10],
    until: fn(t, s) => s.height <= 0,
  )
  assert fall.stopped
  assert fall.end near math.sqrt(2 * 20 / 9.81) within 1e-6
}
```

The method turns to a stiff one by itself when the equations need it. `rtol` and `atol` set the accuracy.

Roots, least values and areas take an ordinary function.

```monty
test "roots, minima and areas" {
  assert solve.root(math.cos, 0, 3) near math.pi / 2
  assert solve.integral(fn(x: num) => math.exp(-x * x), -math.inf, math.inf) near math.sqrt(math.pi)
  let low = solve.minimise(fn(p: {x: num, y: num}) => (p.x - 1) ** 2 + (p.y + 2) ** 2, {x: 0, y: 0})
  assert low.converged
  assert low.at.y near -2 within 1e-5
}
```

`minimise` follows slopes that Monty works out from the function. A cost that is noisy wants `by: "simplex"`.

```monty
test "a curve through points, and a rhythm" {
  let line = solve.curve([0, 1, 2, 3], [0, 1, 4, 9])
  assert solve.at(line, 1.5) near 2.25 within 0.1
  let wave = range(256).map(fn(i) => math.sin(2 * math.pi * 5 * i / 256))
  let found = solve.strongest(solve.power(wave, 256))
  assert found near 5 within 1
}
```

`monty doc solve` lists the rest.
