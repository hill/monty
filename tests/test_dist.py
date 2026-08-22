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
