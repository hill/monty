import pytest

from monty import dist as D
from monty.errors import MontyError


def test_gauss_moments(run):
    d = run("gauss(10, 2)")
    assert abs(D.mean(d) - 10) < 0.3
    assert abs(D.sd(d) - 2) < 0.3


def test_lifted_arithmetic(run):
    d = run("gauss(5, 1) + 3")
    assert abs(D.mean(d) - 8) < 0.3
    d = run("gauss(4, 1) * gauss(2, 0.1)")
    assert abs(D.mean(d) - 8) < 0.6


def test_reuse_is_correlated(run):
    assert D.sd(run("let d = gauss(5, 1)\nd - d")) == 0.0
    d2 = run("let d = gauss(5, 1)\nd + d")
    assert abs(D.sd(d2) - 2.0) < 0.3


def test_comparison_gives_evidence(run):
    d = run("gauss(0, 1) > 0")
    assert isinstance(d, D.Dist)
    assert abs(D.prob(d) - 0.5) < 0.05


def test_prob_and_at(run):
    assert run("p(bernoulli(0.8))") == pytest.approx(0.8, abs=0.05)
    assert run("(gauss(10, 1) > 5) @ 0.9") is True
    assert run("(gauss(10, 1) > 50) @ 0.9") is False


def test_branching_on_dist_is_an_error(run):
    with pytest.raises(MontyError, match="confidence level"):
        run("if gauss(0, 1) > 0 { }")


def test_blessed_conditional_forms(run):
    assert run('let d = gauss(10, 1)\nif p(d > 5) > 0.9 { "yes" } else { "no" }') is None
    assert run('fn f(d: Dist[num]) { if (d > 5) @ 0.9 { return "yes" } return "no" }\nf(gauss(10, 1))') == "yes"


def test_uniform_choice_sample(run):
    d = run("uniform(0, 1)")
    assert 0 <= D.sample(d) <= 1
    d = run('choice(["a", "b"])')
    assert D.sample(d) in ("a", "b")


def test_conditioning_pipe(run):
    d = run("let d = gauss(0, 1)\nd | d > 0")
    assert D.mean(d) > 0.5


def test_conditional_probability(run):
    probability = run("let d = uniform(0, 1)\np(d > 0.75 | d > 0.5)")
    assert probability == pytest.approx(0.5, abs=0.05)


def test_conditioning_pipe_requires_distribution_and_evidence(run):
    with pytest.raises(MontyError, match=r"left side of \| must be a distribution"):
        run("p(true | bernoulli(0.5))")
    with pytest.raises(MontyError, match=r"right side of \| must be evidence"):
        run("gauss(0, 1) | gauss(0, 1)")


def test_hist_renders(run):
    out = D.hist(run("bernoulli(0.5)"))
    assert "true" in out and "false" in out
    out = D.hist(run("gauss(0, 1)"))
    assert "█" in out


def test_negation_lifts(run):
    d = run("-gauss(5, 1)")
    assert abs(D.mean(d) + 5) < 0.3


def test_mean_rejects_bools(run):
    with pytest.raises(MontyError, match="numeric"):
        run("mean(bernoulli(0.5))")


def test_conditioning_keeps_samples_aligned_so_evidence_accumulates(run):
    src = """let bias = uniform(0, 1)
let flip1 = uniform(0, 1) < bias
let flip2 = uniform(0, 1) < bias
"""
    out = run(
        src
        + "let one = mean(bias | flip1)\n"
        + "let twice = mean(bias | flip1 | flip1)\n"
        + "let two = mean(bias | flip1 | flip2)\n"
        + "{one: one, twice: twice, two: two}"
    )
    assert abs(out["one"] - 2 / 3) < 0.04
    assert out["twice"] == out["one"]
    assert abs(out["two"] - 3 / 4) < 0.04


def test_conditioning_does_not_count_inherited_weights_twice():
    prior = D.Dist.from_samples([0.0, 1.0], weights=[1.0, 2.0])
    condition = D.lift1(lambda sample: sample > 0, prior)
    posterior = D.given(prior, condition)
    assert posterior.weights() == [0.0, 2.0]


def test_combining_the_same_weighted_value_does_not_square_its_weights():
    value = D.Dist.from_samples([1.0, 2.0], weights=[1.0, 2.0])
    combined = D.lift2(lambda left, right: left + right, value, value)
    assert combined.weights() == [1.0, 2.0]


def test_lifted_values_keep_provider_provenance():
    source = D.bernoulli(0.5, via="detector-v1")
    assert D.lift1(lambda value: not value, source).via == "detector-v1"
    assert D.lift2(lambda left, right: left and right, source, source).via == "detector-v1"


def test_and_or_lift_over_boolean_distributions(run):
    src = """let bias = uniform(0, 1)
let flip1 = uniform(0, 1) < bias
let flip2 = uniform(0, 1) < bias
"""
    assert abs(run(src + "mean(bias | (flip1 and flip2))") - 3 / 4) < 0.04
    assert abs(run(src + "p(flip1 or not flip1)") - 1.0) < 1e-9
    assert run(src + "true and flip1").is_boolean()


def test_observe_weights_by_likelihood(run):
    src = "let x = gauss(0, 1)\n"
    posterior = run(src + "mean(x | observe(x, 0.3, sd: 0.1))")
    assert abs(posterior - 0.3 / 1.01) < 0.05
    default_noise = run(src + "observe(x, 0.3)")
    assert default_noise.monty_repr().startswith("observe(0.3, sd: 0.")
    assert run(src + "ess(x | observe(x, 0.3, sd: 0.1))") < run(src + "ess(x)")


def test_zero_weight_evidence_is_an_error(run):
    with pytest.raises(MontyError, match="zero weight"):
        run("let x = gauss(0, 1)\nmean(x | x > 100)")


def test_sample_count_comes_from_the_environment(monkeypatch):
    monkeypatch.setenv("MONTY_SAMPLES", "50")
    assert D._sample_count() == 50
    monkeypatch.setenv("MONTY_SAMPLES", "1")
    with pytest.raises(MontyError, match="at least 2"):
        D._sample_count()
    monkeypatch.setattr(D, "N_SAMPLES", 50)
    assert len(D.gauss(0, 1).samples()) == 50


def test_estimate_spans_its_ninety_percent_interval(run):
    d = run("10 to 100")
    ordered = sorted(d.samples())
    low, high = ordered[len(ordered) // 20], ordered[-len(ordered) // 20]
    assert low == pytest.approx(10, rel=0.2)
    assert high == pytest.approx(100, rel=0.2)
    assert min(ordered) > 0
    assert d.monty_repr() == "10 to 100"


def test_estimate_falls_back_to_normal_when_not_positive(run):
    d = run("-5 to 5")
    assert D.mean(d) == pytest.approx(0, abs=0.3)
    assert min(d.samples()) < -3


def test_estimate_composes_with_the_distribution_tools(run):
    assert 0 < run("p((20 to 40) > 35)") < 0.5
    assert run("mean((20 to 40) + (5 to 10))") == pytest.approx(36.5, abs=3)
    assert run("let c = 20 to 40\nsd(c - c)") == 0


def test_estimate_rejects_reversed_or_equal_bounds(run):
    with pytest.raises(MontyError, match="smaller number first"):
        run("5 to 1")
    with pytest.raises(MontyError, match="smaller number first"):
        run("5 to 5")


@pytest.mark.parametrize("source", ["bernoulli(-0.1)", "bernoulli(1.1)"])
def test_bernoulli_rejects_an_invalid_probability(run, source):
    with pytest.raises(MontyError, match="between 0 and 1"):
        run(source)


def test_gauss_rejects_a_negative_spread(run):
    with pytest.raises(MontyError, match="positive spread"):
        run("gauss(0, -1)")


def test_uniform_rejects_reversed_bounds(run):
    with pytest.raises(MontyError, match="smaller number first"):
        run("uniform(2, 1)")


def test_distribution_kind_checks_every_sample():
    mixed = D.Dist.from_samples([True] * 20 + [1.0])
    assert mixed.is_boolean() is False
    with pytest.raises(MontyError, match="numeric"):
        D.mean(D.Dist.from_samples([1.0] * 20 + [True]))


def test_invalid_sample_count_is_one_line(run):
    import subprocess
    import sys as system

    process = subprocess.run(
        [system.executable, "-c", "import monty.dist"],
        env={"PATH": "/usr/bin:/bin", "MONTY_SAMPLES": "1"},
        capture_output=True, text=True, cwd=".", check=False,
    )
    assert process.returncode == 1
    assert "MONTY_SAMPLES must be at least 2" in process.stderr
    assert "Traceback" not in process.stderr
