import pytest

from monty import dist as D
from monty.errors import MontyError
from monty.media import Region
from monty.values import Duration


@pytest.fixture
def desk(tmp_path):
    p = tmp_path / "desk.jpg"
    p.write_bytes(b"not really a jpeg, the fake provider never opens it")
    return str(p)


@pytest.fixture
def call(tmp_path):
    p = tmp_path / "call.m4a"
    p.write_bytes(b"not really audio")
    return str(p)


def test_image_ocr(run, desk):
    assert run(f'image("{desk}").text()') == "text of desk"


def test_missing_file(run):
    with pytest.raises(MontyError, match="no such image"):
        run('image("nope.jpg")')


def test_find_returns_regions(run, desk):
    hits = run(f'image("{desk}").find("car")')
    assert len(hits) == 2
    assert isinstance(hits[0], Region)
    assert hits[0].conf == 0.9
    assert "via fake" in hits[0].monty_repr()


def test_at_filters_regions(run, desk):
    assert len(run(f'image("{desk}").find("car") @ 0.8')) == 1
    assert run(f'let h = image("{desk}").find("car")\nh[0] @ 0.8') is True


def test_branching_on_region_is_an_error(run, desk):
    with pytest.raises(MontyError, match="confidence level"):
        run(f'let h = image("{desk}").find("car")\nif h[0] {{ }}')


def test_count_is_a_dist(run, desk):
    d = run(f'image("{desk}").count("car")')
    assert isinstance(d, D.Dist)
    assert abs(D.mean(d) - 1.5) < 0.15


def test_contains_image(run, desk):
    d = run(f'"car" in image("{desk}")')
    assert isinstance(d, D.Dist)
    assert D.prob(d) > 0.9
    assert D.prob(run(f'"nothing" in image("{desk}")')) == 0.0


def test_similarity(run, desk):
    v = run(f'image("{desk}") ~ "a tidy desk"')
    assert isinstance(v, float)
    assert run(f'image("{desk}") ~ "a tidy desk"') == v
    assert run('"same text" ~ "same text"') == pytest.approx(1.0)


def test_ask_structured(run, desk):
    out = run(f'image("{desk}").ask({{total: "num", vendor: "str"}})')
    assert out["total"] == 42.0
    assert out["vendor"] == "fake vendor"


def test_ask_bad_schema(run, desk):
    with pytest.raises(MontyError, match="must be"):
        run(f'image("{desk}").ask({{total: 3}})')


def test_audio_transcript_and_find(run, call):
    t = run(f'audio("{call}").text()')
    assert t.text == "hello world the budget is fine"
    hits = run(f'audio("{call}").find("budget")')
    assert hits == [Duration(3.0)]
    assert run(f'"budget" in audio("{call}")') is True
    assert run(f'"payroll" in audio("{call}")') is False


def test_audio_phrase_find(run, call):
    assert run(f'audio("{call}").find("hello world")') == [Duration(0.0)]


def test_caching_hits_once(run, desk):
    from monty.runtime import runtime

    calls = {"n": 0}
    provider = runtime().provider("detect")
    original = provider.detect

    def counting(path, query):
        calls["n"] += 1
        return original(path, query)

    provider.detect = counting
    run(f'image("{desk}").find("car")\nimage("{desk}").find("car")')
    assert calls["n"] == 1
