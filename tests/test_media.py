import pytest

from monty import dist as D
from monty.errors import MontyError
from monty.media import MAudio, MImage, MVideo, Region, _coerce_record, _cosine
from monty.values import MISSING, Duration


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


def test_an_uncalibrated_detection_is_labelled_as_a_score(desk):
    region = Region(
        MImage(desk), (10, 20, 110, 220), 0.9, "car", "detector", calibrated=False
    )
    assert "score(0.90) via detector" in region.monty_repr()
    assert "bernoulli" not in region.monty_repr()


def test_probability_operations_reject_uncalibrated_detector_scores(run, desk):
    from monty.cache import Cache
    from monty.providers.fake import FakeProvider
    from monty.runtime import Runtime, set_runtime

    class UncalibratedDetector(FakeProvider):
        calibrated_confidence = False

    runtime = Runtime(Cache(":memory:"))
    runtime.set_provider("detect", UncalibratedDetector())
    set_runtime(runtime)
    try:
        with pytest.raises(MontyError, match="calibrated detector"):
            run(f'image("{desk}").count("car")')
        with pytest.raises(MontyError, match="calibrated detector"):
            run(f'"car" in image("{desk}")')
    finally:
        runtime.cache.close()


def test_a_region_keeps_root_coordinates_inside_a_crop(desk):
    crop = MImage(desk, (100, 200, 500, 600))
    region = Region(crop, (10, 20, 110, 220), 0.9, "car", "fake")
    assert region.box == (110, 220, 210, 420)


def test_an_image_rejects_a_region_from_another_source(tmp_path, desk):
    other = tmp_path / "other.jpg"
    other.write_bytes(b"other")
    region = Region(MImage(str(other)), (1, 2, 3, 4), 0.9, "car", "fake")
    with pytest.raises(MontyError, match="same source image"):
        MImage(desk).index(region)


def test_cosine_rejects_vectors_with_different_dimensions():
    with pytest.raises(MontyError, match="same dimension"):
        _cosine([1.0, 2.0], [1.0])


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


def test_legacy_ask_schema_does_not_coerce_wrong_primitive_types():
    result = _coerce_record(
        {"total": "42", "paid": "false", "vendor": 123},
        {"total": "num", "paid": "bool", "vendor": "str"},
    )
    assert result == {"total": MISSING, "paid": MISSING, "vendor": MISSING}


def test_audio_transcript_and_find(run, call):
    t = run(f'audio("{call}").text()')
    assert t.text == "hello world the budget is fine"
    hits = run(f'audio("{call}").find("budget")')
    assert hits == [Duration(3.0)]
    assert run(f'"budget" in audio("{call}")') is True
    assert run(f'"payroll" in audio("{call}")') is False


def test_audio_phrase_find(run, call):
    assert run(f'audio("{call}").find("hello world")') == [Duration(0.0)]


@pytest.mark.parametrize(
    "make",
    [
        lambda path: MAudio(path, -1),
        lambda path: MAudio(path, 5, 4),
        lambda path: MVideo(path, -1),
        lambda path: MVideo(path, 5, 4),
    ],
)
def test_media_ranges_must_move_forward(call, make):
    with pytest.raises(MontyError, match="valid time range"):
        make(call)


def test_a_nested_media_slice_stays_inside_its_parent(call):
    with pytest.raises(MontyError, match="inside its parent"):
        MAudio(call, 10, 20).slice(Duration(5), Duration(15))
    with pytest.raises(MontyError, match="inside its parent"):
        MVideo(call, 10, 20).slice(Duration(5), Duration(15))


def test_audio_cut_uses_a_duration_after_its_start(call, tmp_path, monkeypatch):
    from monty import media

    commands = []
    monkeypatch.setattr(media, "scratch", lambda: tmp_path)
    monkeypatch.setattr(media, "_run_ffmpeg", commands.append)
    MAudio(call, 10, 15).file()
    assert "-t" in commands[0]
    assert commands[0][commands[0].index("-t") + 1] == "5"
    assert "-to" not in commands[0]


def test_frame_interval_must_be_positive(call):
    with pytest.raises(MontyError, match="positive frame interval"):
        MVideo(call).m_frames(Duration(0))


def test_media_scratch_names_are_stable_between_processes():
    import subprocess
    import sys

    script = 'from monty.media import _scratch_name; print(_scratch_name("cut", "a", 1, 2))'
    names = []
    for seed in ("1", "2"):
        result = subprocess.run(
            [sys.executable, "-c", script],
            capture_output=True,
            text=True,
            env={"PYTHONHASHSEED": seed},
            check=True,
        )
        names.append(result.stdout.strip())
    assert names[0] == names[1]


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
