//! Times the basic costs of a program. Run it in release.

use monty_vm::Program;
use std::time::Instant;

const PROGRAMS: &[(&str, &str)] = &[
    (
        "1M small calls",
        "fn add(a: num, b: num) -> num => a + b
let n = 0
for i in range(1000000) { n = add(n, i) }
n",
    ),
    (
        "fib(30), 1.3M calls",
        "fn fib(n: num) -> num => if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
fib(30)",
    ),
    (
        "1M loop turns",
        "let n = 0
for i in range(1000000) { n = n + i % 7 }
n",
    ),
    (
        "1M loop turns in a function",
        "fn go() -> num {
  let n = 0
  for i in range(1000000) { n = n + i % 7 }
  return n
}
go()",
    ),
    (
        "1M indexed list writes",
        "fn go() -> num {
  let xs = range(1000)
  for i in range(1000000) { xs[i % 1000] = xs[i % 1000] + 1 }
  return xs.sum()
}
go()",
    ),
    (
        "1M record field reads",
        "fn go() -> num {
  let p = {x: 1, y: 2}
  let n = 0
  for i in range(1000000) { n = n + p.x * p.y }
  return n
}
go()",
    ),
    (
        "1M closure calls through map",
        "let k = 3
range(1000000).map(fn(x: num) => x * k).sum()",
    ),
    (
        "1M column sums, ten passes",
        "let c = Column(range(1000000))
let t = 0
for i in range(10) { t = t + (c * 2 + 1).sum() }
t",
    ),
    (
        "200k map updates",
        "let m: Map[num, num] = Map()
for i in range(200000) { m[i % 5000] = (m.get(i % 5000) else 0) + 1 }
len(m)",
    ),
    (
        "100k strings joined",
        "range(100000).map(fn(i: num) => \"n${i}\").join(\",\") |> len",
    ),
];

fn main() {
    for (name, source) in PROGRAMS {
        let best = (0..5)
            .map(|_| {
                let mut program = Program::new(None, &[]);
                let start = Instant::now();
                if let Err(stop) = program.run(source) {
                    println!("{name}: {stop}");
                }
                start.elapsed().as_secs_f64()
            })
            .fold(f64::INFINITY, f64::min);
        println!("{name:<32} {:>8.1} ms", best * 1e3);
    }
}
