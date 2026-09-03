import pytest

from monty import media as M
from monty.display import Artifact, Slider, render
from monty.errors import MontyError
from monty.interp import Interpreter


def test_distribution_has_text_and_semantic_representations():
    value = Interpreter().run("gauss(10, 2)")

    bundle = render(value)
    semantic = bundle.data["application/vnd.monty.distribution+json"]

    assert bundle.text == "gauss(10, 2)"
    assert semantic["domain"] == "continuous"
    assert semantic["sample_count"] == 2000
    assert semantic["summary"]["quantiles"]["0.5"] > 9


def test_hist_is_a_pure_view_value(capsys):
    value = Interpreter().run("hist(bernoulli(0.75))")

    assert capsys.readouterr().out == ""
    assert "true" in render(value).text
    assert (
        render(value).data["application/vnd.monty.distribution+json"]["preferred"]
        == "histogram"
    )


def test_distribution_views_select_a_presentation_without_printing(capsys):
    boxplot = Interpreter().run("boxplot(gauss(0, 1))")
    density = Interpreter().run("density(gauss(0, 1))")

    assert capsys.readouterr().out == ""
    boxplot_data = render(boxplot).data["application/vnd.monty.distribution+json"]
    density_data = render(density).data["application/vnd.monty.distribution+json"]
    assert boxplot_data["preferred"] == "boxplot"
    assert density_data["preferred"] == "density"


def test_slider_behaves_as_a_number_and_renders_as_an_input():
    value = Interpreter().run('slider(0, 1, value: 0.8, step: 0.1, label: "Confidence") + 0.1')
    slider = Slider(0, 1, value=0.8, label="Confidence")
    slider.binding = "cutoff"

    assert value == 0.9
    semantic = render(slider).data["application/vnd.monty.input+json"]
    assert semantic["binding"] == "cutoff"
    assert semantic["value"] == 0.8


@pytest.mark.parametrize(
    "source",
    [
        "slider(1, 0)",
        "slider(0, 1, value: 2)",
        "slider(0, 1, step: 0)",
    ],
)
def test_slider_rejects_invalid_ranges(source):
    with pytest.raises(MontyError, match="slider"):
        Interpreter().run(source)


def test_artifacts_are_resolved_only_when_serialized():
    bundle = render(Interpreter().run('image("examples/note.png")'))

    payload = bundle.serializable(lambda artifact: f"/media/{Artifact(artifact.path).mime}")

    image = payload["data"]["application/vnd.monty.image+json"]
    assert image["artifact"]["url"] == "/media/image/png"


def test_transcript_keeps_its_source_for_synchronized_playback(tmp_path):
    path = tmp_path / "call.m4a"
    path.write_bytes(b"audio")
    transcript = M.Transcript(
        "hello",
        [{"word": "hello", "start": 1.0, "end": 1.5}],
        via="whisper",
        source=str(path),
        start=1.0,
        end=4.0,
    )

    data = render(transcript).data["application/vnd.monty.transcript+json"]

    assert data["artifact"].path == str(path)
    assert data["words"][0]["start"] == 1.0
    assert data["via"] == "whisper"


def test_short_records_stay_inline():
    from monty.values import pretty_block

    assert pretty_block({"a": 1.0, "b": 2.0}) == "{a: 1, b: 2}"
    assert pretty_block([1.0, 2.0, 3.0]) == "[1, 2, 3]"


def test_long_records_wrap():
    from monty.values import pretty_block

    value = [{"customer": "Nadia", "id": "A-1041", "items": [{"qty": 2.0, "sku": "MT-100"}], "total": 129.5}]
    assert pretty_block(value) == (
        "[\n"
        "  {\n"
        '    customer: "Nadia",\n'
        '    id: "A-1041",\n'
        '    items: [{qty: 2, sku: "MT-100"}],\n'
        "    total: 129.5,\n"
        "  },\n"
        "]"
    )


def test_long_maps_and_sets_wrap():
    from monty.values import MontyMap, MontySet, pretty_block

    names = ["Nadia", "Tomasz", "Priya", "Bartholomew", "Constantine"]
    assert pretty_block(MontyMap({n: float(i) for i, n in enumerate(names)})) == (
        "Map{\n"
        '  "Nadia": 0,\n'
        '  "Tomasz": 1,\n'
        '  "Priya": 2,\n'
        '  "Bartholomew": 3,\n'
        '  "Constantine": 4,\n'
        "}"
    )
    assert pretty_block(MontySet(names)) == (
        "Set{\n"
        '  "Nadia",\n'
        '  "Tomasz",\n'
        '  "Priya",\n'
        '  "Bartholomew",\n'
        '  "Constantine",\n'
        "}"
    )


def test_short_maps_and_sets_stay_inline():
    from monty.values import MontyMap, MontySet, pretty_block

    assert pretty_block(MontyMap({"a": 1.0})) == 'Map{"a": 1}'
    assert pretty_block(MontySet([1.0, 2.0])) == "Set{1, 2}"
    assert pretty_block(MontyMap()) == "Map{}"


def test_json_displays_its_data():
    from monty.display import render
    from monty.values import JsonValue

    text = render(JsonValue({"n": [1, 2]})).text
    assert '"n": [' in text
