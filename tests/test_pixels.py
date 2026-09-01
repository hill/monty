"""The exact layer: extent, pixels, colours and tolerances.

Nothing here calls a model. That is the point of the layer: a pixel is a
fact, an extent is a fact, and neither arrives as evidence.
"""

import pytest

from monty.check import Checker
from monty.errors import MontyError
from monty.media import Colour
from monty.parser import parse

CHART = "examples/chart.ppm"
LIGHT, BLEND, DARK = "#e9e6f3", "#8a8895", "#1e1e2e"


def errors(src: str) -> list[str]:
    return [d.message for d in Checker().check_program(parse(src)).diags]


def hints(src: str) -> list[str]:
    return [d.hint for d in Checker().check_program(parse(src)).diags]


@pytest.fixture
def swatch(tmp_path):
    """A readable P3 fixture. Rows of characters become rows of pixels, so
    the picture a test asserts on is visible in the test."""

    def build(rows, name="swatch.ppm"):
        palette = {"#": (30, 30, 46), ".": (233, 230, 243), "x": (255, 0, 0)}
        width, height = len(rows[0]), len(rows)
        body = "\n".join(
            " ".join("{} {} {}".format(*palette[c]) for c in row) for row in rows
        )
        path = tmp_path / name
        path.write_text(f"P3\n{width} {height}\n255\n{body}\n")
        return str(path)

    return build


# the shape rule


def test_two_indexes_give_a_colour(run):
    assert run(f'image("{CHART}")[0, 0]') == Colour(233, 230, 243)


def test_one_slice_gives_a_row(run):
    row = run(f'image("{CHART}")[0:3, 0]')
    assert [c.monty_repr() for c in row] == [LIGHT, BLEND, DARK]


def test_the_other_slice_gives_a_column(run):
    column = run(f'image("{CHART}")[1, 0:3]')
    assert [c.monty_repr() for c in column] == [BLEND, LIGHT, LIGHT]


def test_two_slices_give_a_view(run):
    view = run(f'image("{CHART}")[2:5, 1:4]')
    assert view.extent() == (3, 3)


def test_an_omitted_bound_is_the_edge(run):
    assert len(run(f'image("{CHART}")[:, 0]')) == 8
    assert len(run(f'image("{CHART}")[0, :]')) == 6


def test_the_shape_rule_is_static():
    src = (
        f'let img = image("{CHART}")\n'
        "let pixel = img[0, 0]\n"
        "let row = img[0:2, 0]\n"
        "let view = img[0:2, 0:2]\n"
    )
    checker = Checker()
    result = checker.check_program(parse(src))
    assert result.diags == []
    from monty.types import pretty_type

    assert pretty_type(checker.module["pixel"].type) == "Colour"
    assert pretty_type(checker.module["row"].type) == "Colour[]"
    assert pretty_type(checker.module["view"].type) == "Image"


def test_x_comes_before_y(run, swatch):
    path = swatch(["#x", "##"])
    assert run(f'image("{path}")[1, 0]') == Colour(255, 0, 0)
    assert run(f'image("{path}")[0, 1]') == Colour(30, 30, 46)


def test_pixels_out_of_something_that_is_not_an_image():
    assert "cannot read pixels out of num" in errors("let n = 1\nprint(n[0, 0])")


# extent and views


def test_extent_and_offset(run):
    assert run(f'image("{CHART}").width') == 8.0
    assert run(f'image("{CHART}").height') == 6.0
    assert run(f'image("{CHART}").x') == 0.0
    assert run(f'image("{CHART}").y') == 0.0


def test_a_view_keeps_its_source_coordinates(run):
    view = f'image("{CHART}")[2:5, 1:4]'
    assert run(f"{view}.x") == 2.0
    assert run(f"{view}.y") == 1.0
    assert run(f"{view}.width") == 3.0


def test_slicing_a_view_is_relative_to_the_view(run):
    assert run(f'image("{CHART}")[2:8, 0:6][0, 0]') == run(f'image("{CHART}")[2, 0]')
    assert run(f'image("{CHART}")[2:8, 0:6][1, 1]') == run(f'image("{CHART}")[3, 1]')


def test_a_slice_of_a_view_keeps_composing(run):
    inner = f'image("{CHART}")[2:8, 1:6][1:3, 1:3]'
    assert run(f"{inner}.x") == 3.0
    assert run(f"{inner}.y") == 2.0
    assert run(f"{inner}.width") == 2.0


def test_a_view_does_not_decode(run):
    """Building a view, and asking its extent, reads the header. Nothing
    decodes until an operation wants pixels."""
    from monty.runtime import runtime

    assert run(f'image("{CHART}")[0:2, 0:2].width') == 2.0
    assert runtime()._pixels == {}
    run(f'image("{CHART}")[0, 0]')
    assert runtime()._pixels != {}


def test_bounds_clamp_like_a_list_slice(run):
    assert run(f'image("{CHART}")[0:99, 0:99].width') == 8.0
    assert len(run(f'image("{CHART}")[6:2, 0]')) == 0


def test_a_negative_index_counts_from_the_far_edge(run):
    assert run(f'image("{CHART}")[-1, -1]') == run(f'image("{CHART}")[7, 5]')


# failures


def test_a_fractional_coordinate_fails(run):
    with pytest.raises(MontyError, match="x must be a whole number"):
        run(f'image("{CHART}")[1.5, 0]')


def test_an_out_of_range_coordinate_names_the_extent(run):
    with pytest.raises(MontyError, match="x 99 out of range for extent 8"):
        run(f'image("{CHART}")[99, 0]')


def test_a_coordinate_must_be_a_number():
    assert "a pixel coordinate wants num, got str" in errors(
        f'print(image("{CHART}")["x", 0])'
    )


# colour


def test_rgb_and_hex_agree(run):
    assert run("rgb(30, 30, 46)") == run('colour("#1e1e2e")')


def test_hex_takes_the_css_forms(run):
    assert run('colour("#abc")') == run('colour("#aabbcc")')
    assert run('colour("#1e1e2e80")').a == 128


def test_a_colour_prints_as_hex(run):
    assert run("rgb(30, 30, 46)").monty_repr() == "#1e1e2e"
    assert run("rgb(30, 30, 46, 128)").monty_repr() == "#1e1e2e80"


def test_channels_and_luma(run):
    assert run(f'image("{CHART}")[0, 0].r') == 233.0
    assert run(f'image("{CHART}")[0, 0].hex') == LIGHT
    assert round(run('colour("#ffffff").luma')) == 255
    assert run('colour("#000000").luma') == 0


def test_a_channel_out_of_range_fails_rather_than_clamping(run):
    with pytest.raises(MontyError, match="outside 0 to 255"):
        run("rgb(300, 0, 0)")


def test_bad_hex_says_what_it_wanted(run):
    with pytest.raises(MontyError, match="colour wants hex"):
        run('colour("#zz")')


def test_colours_compare_exactly(run):
    assert run('colour("#1e1e2e") == colour("#1e1e2e")') is True
    assert run('colour("#1e1e2e") == colour("#1e1e2f")') is False


def test_a_colour_has_no_other_fields():
    assert "Colour has no field 'lum'" in errors(f'print(image("{CHART}")[0, 0].lum)')


# near


def test_near_needs_a_tolerance():
    src = 'print(colour("#1e1e2e") near colour("#1e1e30"))'
    assert "two colours have no default tolerance, state one" in errors(src)
    assert 'near colour("#1e1e2e") within 3' in hints(src)


def test_near_compares_the_widest_channel(run):
    assert run('colour("#1e1e2e") near colour("#1e1e30") within 2') is True
    assert run('colour("#1e1e2e") near colour("#1e1e30") within 1') is False


def test_two_images_are_near_when_every_pixel_is(run, swatch):
    same = swatch(["#.", ".#"], "a.ppm")
    other = swatch(["#.", ".x"], "b.ppm")
    assert run(f'image("{same}") near image("{same}") within 0') is True
    assert run(f'image("{same}") near image("{other}") within 0') is False


def test_images_of_different_sizes_are_a_failure_not_a_verdict(run, swatch):
    small = swatch(["#"], "small.ppm")
    with pytest.raises(MontyError, match="near wants images of one size"):
        run(f'image("{small}") near image("{CHART}") within 0')


def test_images_need_a_tolerance_too():
    assert "two images have no default tolerance, state one" in errors(
        f'print(image("{CHART}") near image("{CHART}"))'
    )


def test_a_failed_image_assertion_says_where(swatch, capsys):
    from monty.interp import Interpreter

    left = swatch(["##", "##"], "left.ppm")
    right = swatch(["##", "#x"], "right.ppm")
    src = f'assert image("{left}") near image("{right}") within 2'
    with pytest.raises(MontyError) as caught:
        Interpreter().run(src)
    assert "1 of 4 pixels differ by more than 2" in caught.value.message
    assert "worst at 1,1: #1e1e2e against #ff0000" in caught.value.message


def test_images_do_not_compare_with_equals():
    src = f'let a = image("{CHART}")\nprint(a == a)'
    assert "two images do not compare with ==" in errors(src)
    assert "a near b within 0" in hints(src)


# pixels and tally


def test_pixels_are_row_major(run):
    first = run(f'image("{CHART}")[0:3, 0:2].pixels()')
    assert [c.monty_repr() for c in first] == [LIGHT, BLEND, DARK, LIGHT, LIGHT, BLEND]


def test_pixels_of_a_whole_image(run):
    assert len(run(f'image("{CHART}").pixels()')) == 48


def test_tally_counts_commonest_first(run):
    counts = run(f'image("{CHART}").pixels().tally()')
    # Light and dark tie at 21, and light was seen first.
    assert [(c["value"].monty_repr(), c["count"]) for c in counts] == [
        (LIGHT, 21.0),
        (DARK, 21.0),
        (BLEND, 6.0),
    ]


def test_tally_ties_keep_the_order_they_were_seen(run):
    assert [c["value"] for c in run('["b", "a", "b", "a"].tally()')] == ["b", "a"]


def test_tally_of_nothing_is_nothing(run):
    assert run('[].tally()') == []


def test_tally_wants_values_with_equality():
    messages = errors("print([{a: 1}].tally())")
    assert "tally wants values that compare by value, got {a: num}" in messages
    assert "num, str, bool, dur and Colour do" in hints("print([{a: 1}].tally())")


def test_tally_types_its_result():
    from monty.types import pretty_type

    checker = Checker()
    checker.check_program(parse('let counts = ["a"].tally()'))
    # A record type is canonical, so its fields print sorted. The value a
    # tally builds keeps the order a reader writes them in.
    assert pretty_type(checker.module["counts"].type) == "{count: num, value: str}[]"


# where the two layers meet


def test_a_detection_measures_in_pixels(run):
    """A model is uncertain about what it found. Where it found it is not
    uncertain, and the pixels inside it are facts."""
    found = 'image("examples/note.png").find("bar")[0]'
    assert run(f"{found}.x") == 10.0
    assert run(f"{found}.y") == 20.0
    assert run(f"{found}.width") == 100.0
    assert run(f"{found}.height") == 200.0


def test_a_box_that_hangs_off_the_edge_is_clamped(run):
    """The fake detector's box is bigger than this chart. A view cannot
    extend past its source, so width is what pixels() will actually give."""
    found = f'image("{CHART}").find("bar")[0]'
    assert run(f"{found}.width") == 0.0
    assert run(f"{found}.x") == 8.0


def test_a_detection_keeps_its_evidence_closed():
    src = f'print(image("{CHART}").find("bar")[0].label)'
    assert "a detection's label is not open yet" in errors(src)[0]


def test_pixels_inside_a_found_region(run):
    inside = run('image("examples/note.png").find("bar")[0][0, 0]')
    outside = run('image("examples/note.png")[10, 20]')
    assert inside == outside
