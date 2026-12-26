"""Compare two Monty release binaries on identical seeded programs."""

import os
import statistics
import subprocess
import sys
import time


def scan(n, last):
    return f'''let s = "x".repeat({n}) + "{last}"
let count = 0
for i in range(len(s)) {{ if s[i] == "x" {{ count = count + 1 }} }}
print(count)'''


def draws(expr, n):
    return f'''seed(42)
let x = gauss(0, 1)
let d = given(x, x > 0)
let total = 0
for i in range({n}) {{ total = total + {expr} }}
print(total)'''


def compare(before, after, runs=9):
    cases = [
        ("ASCII 40k", scan(40000, "x")),
        ("ASCII 1M", scan(1000000, "x")),
        ("Unicode 10k", scan(10000, "µ")),
        ("Unicode 20k", scan(20000, "µ")),
        ("Unicode 40k", scan(40000, "µ")),
        ("Unweighted 10k", draws("sample(x)", 10000)),
        ("Unweighted 500k", draws("sample(x)", 500000)),
        ("Weighted 10k", draws("sample(d)", 10000)),
        ("Quantiles 500", draws("d.quantile(i / 500)", 500)),
    ]
    env = dict(os.environ, MONTY_SAMPLES="20000")
    print("Case             Before ms   After ms   Speedup")
    for name, code in cases:
        times = [[], []]
        outputs = set()
        for r in range(runs + 1):
            for i in (r % 2, 1 - r % 2):
                start = time.perf_counter()
                outputs.add(subprocess.check_output([(before, after)[i], "-e", code], env=env))
                if r:
                    times[i].append((time.perf_counter() - start) * 1000)
        if len(outputs) != 1:
            raise ValueError(f"{name} gave different results {outputs}")
        a, b = map(statistics.median, times)
        print(f"{name:16} {a:9.2f} {b:10.2f} {a/b:8.2f}x", flush=True)


if __name__ == "__main__":
    compare(*sys.argv[1:])
