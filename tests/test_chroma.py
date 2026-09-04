"""The chroma package, written in monty, against a Python reference.

The reference here is the published arithmetic: the sRGB transfer function,
the D65 XYZ matrix and Ottosson's OKLab matrices. monty's answers are
checked against it, so the package is tested by an implementation it does
not share a line with.
"""

import math
import struct
import zlib
from pathlib import Path

import pytest

from monty.display import render
from monty.errors import MontyError
from monty.interp import Interpreter
from monty.media import Colour, write_png

# ---- the reference --------------------------------------------------------


def decode(v):
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4


def encode(v):
    return 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055


def linear(hexcode):
    r, g, b = (int(hexcode[i : i + 2], 16) / 255 for i in (1, 3, 5))
    return decode(r), decode(g), decode(b)


def xyz(hexcode):
    r, g, b = linear(hexcode)
    return (
        0.4124564 * r + 0.3575761 * g + 0.1804375 * b,
        0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        0.0193339 * r + 0.1191920 * g + 0.9503041 * b,
    )


def cbrt(v):
    return math.copysign(abs(v) ** (1 / 3), v)


def oklab(hexcode):
    r, g, b = linear(hexcode)
    lm = cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m = cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s = cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    return (
        0.2104542553 * lm + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * lm - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * lm + 0.7827717662 * m - 0.8086757660 * s,
    )


# ---- running monty ----------------------------------------------------------


def monty(expression: str):
    return Interpreter().run(f'use "chroma"\n{expression}')


def close(found, want, within=1e-6):
    assert abs(found - want) <= within, (found, want)


SWATCHES = ["#9b51e0", "#ff0000", "#00ff00", "#0000ff", "#ffffff", "#000000", "#1e1e2e", "#7f7f7f"]


@pytest.mark.parametrize("hexcode", SWATCHES)
def test_linear_and_xyz_match_the_reference(hexcode):
    found = monty(f'chroma.linear(colour("{hexcode}"))')
    for key, want in zip("rgb", linear(hexcode)):
        close(found[key], want)
    found = monty(f'chroma.xyz(colour("{hexcode}"))')
    for key, want in zip("xyz", xyz(hexcode)):
        close(found[key], want)


@pytest.mark.parametrize("hexcode", SWATCHES)
def test_oklab_matches_the_reference(hexcode):
    found = monty(f'chroma.oklab(colour("{hexcode}"))')
    for key, want in zip("lab", oklab(hexcode)):
        close(found[key], want)


@pytest.mark.parametrize(
    "xyz_point,lab",
    [
        ((0.950, 1.000, 1.089), (1.000, 0.000, 0.000)),
        ((1.000, 0.000, 0.000), (0.450, 1.236, -0.019)),
        ((0.000, 1.000, 0.000), (0.922, -0.671, 0.263)),
        ((0.000, 0.000, 1.000), (0.153, -1.415, -0.449)),
    ],
)
def test_oklab_matches_ottossons_published_points(xyz_point, lab):
    # Only the XYZ to linear step is the package's; the rest is the paper's
    # table, read here through a colour that need not be in the gamut.
    x, y, z = xyz_point
    found = Interpreter().run(
        'use "chroma"\nuse "math"\n'
        f"let l = chroma.linear_of_xyz({{x: {x}, y: {y}, z: {z}}})\n"
        "let lm = math.cbrt(0.4122214708 * l.r + 0.5363325363 * l.g + 0.0514459929 * l.b)\n"
        "let m = math.cbrt(0.2119034982 * l.r + 0.6806995451 * l.g + 0.1073969566 * l.b)\n"
        "let s = math.cbrt(0.0883024619 * l.r + 0.2817188376 * l.g + 0.6299787005 * l.b)\n"
        "{l: 0.2104542553 * lm + 0.7936177850 * m - 0.0040720468 * s,"
        " a: 1.9779984951 * lm - 2.4285922050 * m + 0.4505937099 * s,"
        " b: 0.0259040371 * lm + 0.7827717662 * m - 0.8086757660 * s}"
    )
    for key, want in zip("lab", lab):
        close(found[key], want, 0.006)


def test_the_transfer_function_round_trips():
    close(monty("chroma.encode(chroma.decode(0.5))"), 0.5, 1e-9)
    close(monty("chroma.decode(0.04045)"), decode(0.04045))


def test_every_space_round_trips():
    purple = Colour(0x9B, 0x51, 0xE0)
    for space in ("linear", "xyz", "oklab", "oklch", "lab", "hsl"):
        assert monty(f'chroma.from_{space}(chroma.{space}(colour("#9b51e0")))') == purple


def test_white_sits_at_d65():
    point = monty('chroma.xy(colour("#fff"))')
    close(point["x"], 0.3127, 0.002)
    close(point["y"], 0.3290, 0.002)
    close(monty('chroma.luminance(colour("#fff"))'), 1.0, 0.002)
    close(monty('chroma.lightness(colour("#fff"))'), 1.0, 0.002)


def test_out_of_gamut_is_refused_and_fit_keeps_the_hue():
    with pytest.raises(MontyError, match="outside the sRGB gamut.*chroma.fit"):
        monty("chroma.from_oklch({l: 0.5, c: 0.4, h: 30})")
    fitted = monty("chroma.oklch(chroma.fit({l: 0.5, c: 0.4, h: 30}))")
    close(fitted["h"], 30, 1.0)
    assert fitted["c"] < 0.4


def test_the_locus_holds_white_and_leaves_out_imaginary_colours():
    assert monty("chroma.visible({x: 0.3127, y: 0.3290})")
    assert monty("chroma.visible({x: 0.64, y: 0.33})")
    assert not monty("chroma.visible({x: 0.8, y: 0.8})")
    assert not monty("chroma.visible({x: 0.05, y: 0.9})")


def test_a_row_of_the_diagram_is_one_stretch():
    span = monty("chroma.visible_span(0.3)")
    assert 0 < span["low"] < 0.3127 < span["high"] < 0.75
    assert monty("chroma.visible_span(0.95) == missing")
    shown = monty("chroma.gamut_span(0.33, 0.2)")
    assert span["low"] < shown["low"] < 0.3127 < shown["high"] < span["high"]
    # The stretch the display can show agrees with asking each point.
    for x in (shown["low"] + 0.01, shown["high"] - 0.01):
        assert monty(f"chroma.in_gamut(chroma.linear_of_xyz(chroma.xyz_of_xy({{x: {x}, y: 0.33}}, 0.2)))")
    for x in (shown["low"] - 0.01, shown["high"] + 0.01):
        assert not monty(f"chroma.in_gamut(chroma.linear_of_xyz(chroma.xyz_of_xy({{x: {x}, y: 0.33}}, 0.2)))")


def test_wavelengths_sweep_from_violet_to_red():
    hues = monty("[450, 500, 550, 600, 650].map(fn(nm: num) => chroma.oklch(chroma.wavelength(nm)).h)")
    assert hues[0] > 250
    assert hues[-1] < 40
    assert monty("chroma.wavelength(550)") == Colour(0, 255, 0)


def test_mixing_in_light_is_brighter_than_mixing_bytes():
    bytes_mid = monty('chroma.luminance(chroma.mix(colour("#f00"), colour("#0f0"), 0.5, "srgb"))')
    light_mid = monty('chroma.luminance(chroma.mix(colour("#f00"), colour("#0f0"), 0.5, "linear"))')
    assert light_mid > bytes_mid
    assert monty('chroma.mix(colour("#f00"), colour("#0f0"), 0, "oklab")') == Colour(255, 0, 0)
    assert monty('chroma.mix(colour("#f00"), colour("#0f0"), 1, "oklab")') == Colour(0, 255, 0)


def test_a_hue_blend_takes_the_shorter_way_round():
    # 350 degrees to 10 degrees passes through 0, not through 180.
    mid = monty('chroma.hsl(chroma.mix(chroma.from_hsl({h: 350, s: 1, l: 0.5}), chroma.from_hsl({h: 10, s: 1, l: 0.5}), 0.5, "hsl"))')
    close(mid["h"], 0, 1.0)


def test_grey_keeps_the_lightness():
    grey = monty('chroma.grey(colour("#9b51e0"))')
    assert grey.r == grey.g == grey.b
    close(monty('chroma.lightness(chroma.grey(colour("#9b51e0")))'), oklab("#9b51e0")[0], 0.01)


def test_contrast_of_black_on_white_is_twenty_one():
    close(monty('chroma.contrast(colour("#000"), colour("#fff"))'), 21.0, 0.01)
    close(monty('chroma.contrast(colour("#fff"), colour("#fff"))'), 1.0, 0.001)


def test_the_package_has_no_python_half():
    assert not (Path(__file__).resolve().parent.parent / "chroma" / "native.py").exists()


# ---- paint and the swatch strip ---------------------------------------------


def test_write_png_is_a_valid_png_named_by_its_pixels():
    path = write_png(2, 1, bytes((255, 0, 0, 255, 0, 0, 255, 255)))
    again = write_png(2, 1, bytes((255, 0, 0, 255, 0, 0, 255, 255)))
    assert path == again
    data = Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    width, height = struct.unpack(">II", data[16:24])
    assert (width, height) == (2, 1)
    idat = data[data.index(b"IDAT") + 4 :]
    raw = zlib.decompress(idat[: len(idat) - 12 - 4])
    assert raw == bytes((0, 255, 0, 0, 255, 0, 0, 255, 255))


def test_paint_makes_an_image_the_pixel_layer_can_read():
    interpreter = Interpreter()
    image = interpreter.run("paint(3, 2, fn(x: num, y: num) => rgb(x * 100, y * 200, 7))")
    assert image.monty_repr().startswith("<image paint-")
    assert interpreter.run("let img = paint(3, 2, fn(x: num, y: num) => rgb(x * 100, y * 200, 7))\nimg[2, 1]") == Colour(200, 200, 7)


def test_paint_refuses_a_function_that_returns_something_else():
    with pytest.raises(MontyError, match=r"wants fn\(num, num\) -> Colour"):
        Interpreter().run("paint(1, 1, fn(x: num, y: num) => 3)")


def test_a_list_of_colours_renders_as_a_strip():
    bundle = render([Colour(255, 0, 0), Colour(0, 0, 255)])
    view = bundle.data["application/vnd.monty.colours+json"]
    assert view == {"kind": "colours", "colours": ["#ff0000", "#0000ff"]}
