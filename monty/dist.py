import math
import os
import random

from .errors import MontyError
from .values import is_number


def _sample_count() -> int:
    raw = os.environ.get("MONTY_SAMPLES", "2000")
    try:
        count = int(raw)
    except ValueError:
        raise MontyError(f"MONTY_SAMPLES must be a whole number, got {raw!r}") from None
    if count < 2:
        raise MontyError("MONTY_SAMPLES must be at least 2")
    return count


# Every distribution in a process shares one sample count, because lifted
# operations and conditioning pair samples by index.
try:
    N_SAMPLES = _sample_count()
except MontyError as _error:
    raise SystemExit(_error.render()) from None
_rng = random.Random(1)


def set_seed(seed: int):
    global _rng
    _rng = random.Random(seed)


class Dist:
    """A random variable, represented by a memoised vector of weighted samples.

    Sharing the sample vector is what keeps reuse of one variable
    correlated, so d - d is exactly 0 and d + d is 2 * d. Conditioning
    keeps the vector and changes the weights, so evidence accumulates
    across `d | a | b` and the posterior stays correlated with the prior.
    """

    def __init__(
        self, sampler=None, samples=None, weights=None, label=None, via=None, *, factors=None
    ):
        self._sampler = sampler
        self._samples = samples
        self._factors = dict(factors or {})
        if weights is not None:
            self._factors[object()] = list(weights)
        self._identity = object()
        self.label = label
        self.via = via

    @classmethod
    def from_samples(cls, samples, weights=None, label=None, via=None):
        return cls(samples=list(samples), weights=weights, label=label, via=via)

    def samples(self) -> list:
        if self._samples is None:
            self._samples = [self._sampler(_rng) for _ in range(N_SAMPLES)]
        return self._samples

    def weights(self) -> list:
        if not self._factors:
            return [1.0] * len(self.samples())
        weights = [1.0] * len(self.samples())
        for factor in self._factors.values():
            weights = [left * right for left, right in zip(weights, factor)]
        return weights

    def weighted(self) -> bool:
        return bool(self._factors)

    def is_boolean(self) -> bool:
        return all(isinstance(s, bool) for s in self.samples())

    def is_numeric(self) -> bool:
        return all(is_number(s) for s in self.samples())

    def monty_repr(self) -> str:
        core = self.label or self._describe()
        return f"{core} via {self.via}" if self.via else core

    def _describe(self) -> str:
        s = self.samples()
        if self.is_boolean():
            return f"bernoulli({prob(self):.2f})"
        if self.is_numeric():
            return f"dist(mean {mean(self):.3g}, sd {sd(self):.3g})"
        vals = sorted({repr(x) for x in s})
        return f"dist over {{{', '.join(vals[:4])}{', ...' if len(vals) > 4 else ''}}}"


def gauss(mu: float, sigma: float) -> Dist:
    if not sigma > 0:
        raise MontyError("gauss wants a positive spread")
    return Dist(lambda r: r.gauss(mu, sigma), label=f"gauss({mu:g}, {sigma:g})")


def uniform(a: float, b: float) -> Dist:
    if not a < b:
        raise MontyError("uniform wants the smaller number first")
    return Dist(lambda r: r.uniform(a, b), label=f"uniform({a:g}, {b:g})")


def bernoulli(p: float, via=None) -> Dist:
    if not 0.0 <= p <= 1.0:
        raise MontyError("bernoulli wants a probability between 0 and 1")
    return Dist(lambda r: r.random() < p, label=f"bernoulli({p:.2f})", via=via)


Z90 = 1.6448536269514722  # the 95th percentile of the standard normal


def estimate(low, high, line: int | None = None) -> Dist:
    """The `to` operator. A stated 90% interval, so the 5th percentile is
    low and the 95th is high. Lognormal when both ends are positive,
    because estimated quantities spread out on the high side and never go
    negative; normal otherwise."""
    for side in (low, high):
        if not is_number(side):
            raise MontyError("'to' wants two numbers", line, hint="10 to 100")
    if not low < high:
        raise MontyError("'to' wants the smaller number first", line, hint="10 to 100")
    label = f"{low:g} to {high:g}"
    if low > 0:
        mu = (math.log(low) + math.log(high)) / 2
        sigma = (math.log(high) - math.log(low)) / (2 * Z90)
        return Dist(lambda r: r.lognormvariate(mu, sigma), label=label)
    mu = (low + high) / 2
    sigma = (high - low) / (2 * Z90)
    return Dist(lambda r: r.gauss(mu, sigma), label=label)


def choice(options: list) -> Dist:
    if not options:
        raise MontyError("choice needs a non-empty list")
    return Dist(lambda r: r.choice(options))


def _broadcast(v):
    return v.samples() if isinstance(v, Dist) else [v] * N_SAMPLES


def _joint_factors(*parts) -> dict:
    """Evidence factors of related values, with each observation kept once."""
    factors = {}
    for part in parts:
        if isinstance(part, Dist):
            factors.update(part._factors)
    return factors


def _joint_via(*parts) -> str | None:
    vias = []
    for part in parts:
        if isinstance(part, Dist) and part.via and part.via not in vias:
            vias.append(part.via)
    return ", ".join(vias) or None


def lift2(op, a, b) -> Dist:
    return Dist(
        samples=[op(x, y) for x, y in zip(_broadcast(a), _broadcast(b))],
        factors=_joint_factors(a, b),
        via=_joint_via(a, b),
    )


def lift1(op, a: Dist) -> Dist:
    return Dist(
        samples=[op(x) for x in a.samples()],
        factors=_joint_factors(a),
        via=a.via,
    )


def _total(weights: list) -> float:
    total = sum(weights)
    if total <= 0:
        raise MontyError("the evidence has zero weight in the sample set")
    return total


def prob(d) -> float:
    if isinstance(d, bool):
        return 1.0 if d else 0.0
    if not isinstance(d, Dist) or not d.is_boolean():
        raise MontyError("prob wants a boolean-valued distribution, like prob(d > 3)")
    w = d.weights()
    return sum(x for x, s in zip(w, d.samples()) if s) / _total(w)


def _numeric(d: Dist, who: str) -> list:
    if not d.is_numeric():
        raise MontyError(f"{who} wants a numeric distribution")
    return d.samples()


def mean(d: Dist) -> float:
    s = _numeric(d, "mean")
    w = d.weights()
    return sum(x * y for x, y in zip(s, w)) / _total(w)


def sd(d: Dist) -> float:
    s = _numeric(d, "sd")
    w = d.weights()
    total = _total(w)
    m = sum(x * y for x, y in zip(s, w)) / total
    return math.sqrt(sum(y * (x - m) ** 2 for x, y in zip(s, w)) / total)


def sample(d: Dist):
    if not d.weighted():
        return _rng.choice(d.samples())
    return _rng.choices(d.samples(), weights=d.weights())[0]


def ess(d: Dist) -> float:
    """Effective sample size. Falls as conditioning concentrates the weight."""
    w = d.weights()
    total = _total(w)
    return total * total / sum(x * x for x in w)


def given(d: Dist, cond: Dist) -> Dist:
    """Conditioning by weighting. Samples stay aligned with the prior's."""
    if not isinstance(cond, Dist) or not cond.is_boolean():
        raise MontyError("given wants a boolean-valued distribution as its condition")
    factors = _joint_factors(d, cond)
    factors[("condition", cond._identity)] = [1.0 if ok else 0.0 for ok in cond.samples()]
    posterior = Dist(samples=d.samples(), factors=factors, via=d.via)
    _total(posterior.weights())
    return posterior


def _default_noise(d: Dist) -> float:
    """A tenth of the prior's spread, for a caller who states no measurement
    error. It lives out here because observe's `sd:` argument, whose name
    monty programs write, shadows sd() inside the body."""
    return sd(d) / 10


def observe(d: Dist, value: float, sd: float | None = None) -> Dist:
    """Soft evidence that d was measured as value with Gaussian noise.

    Returns boolean evidence whose weights are the likelihoods, so
    `d | observe(d, 0.3)` is importance weighting rather than rejection.
    """
    s = _numeric(d, "observe")
    noise = _default_noise(d) if sd is None else sd
    if not noise > 0:
        raise MontyError("observe needs a positive sd", hint="observe(d, 0.3, sd: 0.1)")
    weights = [math.exp(-0.5 * ((x - value) / noise) ** 2) for x in s]
    return Dist.from_samples(
        [True] * len(s), weights=weights, label=f"observe({value:g}, sd: {noise:.3g})"
    )


def at_confidence(d, threshold: float) -> bool:
    """The @ operator. Evidence at a confidence level collapses to a bool."""
    return prob(d) >= threshold


def support(d: Dist) -> tuple[float, float]:
    """The numeric range that carries the weight, so a posterior's histogram
    is not spread over the prior's range with every bin but one empty."""
    s = d.samples()
    w = d.weights()
    cutoff = max(w) * 1e-3
    kept = [x for x, y in zip(s, w) if y > cutoff]
    return min(kept), max(kept)


def hist(d: Dist, width: int = 40) -> str:
    s = d.samples()
    w = d.weights()
    total = _total(w)

    def mass(test):
        return sum(y for x, y in zip(s, w) if test(x))

    if d.is_boolean():
        pairs = [(False, mass(lambda x: not x)), (True, mass(bool))]
        labels = ["false", "true"]
    elif d.is_numeric():
        if all(float(x).is_integer() for x in s) and len({int(x) for x in s}) <= 15:
            keys = sorted({int(x) for x in s})
            pairs = [(k, mass(lambda x, k=k: int(x) == k)) for k in keys]
            labels = [str(k) for k in keys]
        else:
            lo, hi = support(d)
            span = (hi - lo) or 1.0
            bins = [0.0] * 10
            for x, y in zip(s, w):
                bins[min(9, max(0, int((x - lo) / span * 10)))] += y
            pairs = list(enumerate(bins))
            labels = [f"{lo + span * i / 10:.3g}" for i in range(10)]
    else:
        keys = sorted({repr(x) for x in s})[:15]
        pairs = [(k, mass(lambda x, k=k: repr(x) == k)) for k in keys]
        labels = [str(k) for k in keys]
    top = max(c for _, c in pairs) or 1
    lw = max(len(x) for x in labels)
    lines = [
        f"{lab.rjust(lw)} | {'█' * max(1 if c else 0, round(c / top * width))} {c / total:.2f}"
        for lab, (_, c) in zip(labels, pairs)
    ]
    return "\n".join(lines)
