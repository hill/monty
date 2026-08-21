import math
import random

from .errors import MontyError

N_SAMPLES = 2000
_rng = random.Random(1)


def set_seed(seed: int):
    global _rng
    _rng = random.Random(seed)


class Dist:
    """A random variable, represented by a memoised vector of samples.

    Sharing the sample vector is what keeps reuse of one variable
    correlated, so d - d is exactly 0 and d + d is 2 * d.
    """

    def __init__(self, sampler=None, samples=None, label=None, via=None):
        self._sampler = sampler
        self._samples = samples
        self.label = label
        self.via = via

    @classmethod
    def from_samples(cls, samples, label=None, via=None):
        return cls(samples=list(samples), label=label, via=via)

    def samples(self) -> list:
        if self._samples is None:
            self._samples = [self._sampler(_rng) for _ in range(N_SAMPLES)]
        return self._samples

    def is_boolean(self) -> bool:
        return all(isinstance(s, bool) for s in self.samples()[:20])

    def monty_repr(self) -> str:
        core = self.label or self._describe()
        return f"{core} via {self.via}" if self.via else core

    def _describe(self) -> str:
        s = self.samples()
        if self.is_boolean():
            return f"bernoulli({prob(self):.2f})"
        if all(isinstance(x, (int, float)) for x in s[:20]):
            return f"dist(mean {mean(self):.3g}, sd {sd(self):.3g})"
        vals = sorted({repr(x) for x in s})
        return f"dist over {{{', '.join(vals[:4])}{', ...' if len(vals) > 4 else ''}}}"


def gauss(mu: float, sigma: float) -> Dist:
    return Dist(lambda r: r.gauss(mu, sigma), label=f"gauss({mu:g}, {sigma:g})")


def uniform(a: float, b: float) -> Dist:
    return Dist(lambda r: r.uniform(a, b), label=f"uniform({a:g}, {b:g})")


def bernoulli(p: float, via=None) -> Dist:
    p = max(0.0, min(1.0, p))
    return Dist(lambda r: r.random() < p, label=f"bernoulli({p:.2f})", via=via)


def choice(options: list) -> Dist:
    if not options:
        raise MontyError("choice needs a non-empty list")
    return Dist(lambda r: r.choice(options))


def _broadcast(v):
    return v.samples() if isinstance(v, Dist) else [v] * N_SAMPLES


def lift2(op, a, b) -> Dist:
    return Dist.from_samples([op(x, y) for x, y in zip(_broadcast(a), _broadcast(b))])


def lift1(op, a: Dist) -> Dist:
    return Dist.from_samples([op(x) for x in a.samples()])


def prob(d) -> float:
    if isinstance(d, bool):
        return 1.0 if d else 0.0
    if not isinstance(d, Dist) or not d.is_boolean():
        raise MontyError("prob wants a boolean-valued distribution, like prob(d > 3)")
    s = d.samples()
    return sum(s) / len(s)


def _numeric(d: Dist, who: str) -> list:
    s = d.samples()
    if not all(isinstance(x, (int, float)) and not isinstance(x, bool) for x in s[:20]):
        raise MontyError(f"{who} wants a numeric distribution")
    return s


def mean(d: Dist) -> float:
    s = _numeric(d, "mean")
    return sum(s) / len(s)


def sd(d: Dist) -> float:
    s = _numeric(d, "sd")
    m = sum(s) / len(s)
    return math.sqrt(sum((x - m) ** 2 for x in s) / len(s))


def sample(d: Dist):
    return _rng.choice(d.samples())


def given(d: Dist, cond: Dist) -> Dist:
    """Crude rejection conditioning. Keeps d's samples where cond sampled true."""
    if not isinstance(cond, Dist) or not cond.is_boolean():
        raise MontyError("given wants a boolean-valued distribution as its condition")
    kept = [x for x, ok in zip(d.samples(), cond.samples()) if ok]
    if not kept:
        raise MontyError("given: the condition was never true in the sample set")
    return Dist(lambda r, kept=kept: r.choice(kept))


def at_confidence(d, threshold: float) -> bool:
    """The @ operator. Evidence at a confidence level collapses to a bool."""
    return prob(d) >= threshold


def hist(d: Dist, width: int = 40) -> str:
    s = d.samples()
    if d.is_boolean():
        pairs = [(False, s.count(False)), (True, s.count(True))]
        labels = ["false", "true"]
    elif all(isinstance(x, (int, float)) for x in s[:20]):
        if all(float(x).is_integer() for x in s) and len({int(x) for x in s}) <= 15:
            keys = sorted({int(x) for x in s})
            pairs = [(k, sum(1 for x in s if int(x) == k)) for k in keys]
            labels = [str(k) for k in keys]
        else:
            lo, hi = min(s), max(s)
            span = (hi - lo) or 1.0
            bins = [0] * 10
            for x in s:
                bins[min(9, int((x - lo) / span * 10))] += 1
            pairs = list(enumerate(bins))
            labels = [f"{lo + span * i / 10:.3g}" for i in range(10)]
    else:
        keys = sorted({repr(x) for x in s})[:15]
        pairs = [(k, sum(1 for x in s if repr(x) == k)) for k in keys]
        labels = [str(k) for k in keys]
    top = max(c for _, c in pairs) or 1
    lw = max(len(x) for x in labels)
    lines = [
        f"{lab.rjust(lw)} | {'█' * max(1 if c else 0, round(c / top * width))} {c / len(s):.2f}"
        for lab, (_, c) in zip(labels, pairs)
    ]
    return "\n".join(lines)
