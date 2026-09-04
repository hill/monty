"""The chroma package against the numbers in the papers it implements."""

import struct
import zlib
from pathlib import Path

import pytest

from monty.display import render
from monty.interp import Interpreter
from monty.media import Colour, write_png

CHROMA = Path(__file__).resolve().parent.parent / "chroma"


@pytest.fixture
def chroma():
    import importlib.util

    spec = importlib.util.spec_from_file_location("chroma_native", CHROMA / "native.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def close(found, want, within=0.002):
    assert abs(found - want) <= within, (found, want)


# ---- Ottosson's published test points, XYZ to OKLab -----------------------


@pytest.mark.parametrize(
    "xyz,lab",
    [
        ((0.950, 1.000, 1.089), (1.000, 0.000, 0.000)),
        ((1.000, 0.000, 0.000), (0.450, 1.236, -0.019)),
        ((0.000, 1.000, 0.000), (0.922, -0.671, 0.263)),
        ((0.000, 0.000, 1.000), (0.153, -1.415, -0.449)),
    ],
)
def test_oklab_matches_the_paper(chroma, xyz, lab):
    x, y, z = xyz
    linear = chroma.linear_of_xyz({"x": x, "y": y, "z": z})
    found = chroma._oklab_of_linear(linear)
    for key, want in zip("lab", lab):
        close(found[key], want, 0.006)


def test_the_srgb_transfer_function_is_continuous_at_the_join(chroma):
    close(chroma.decode(0.04045), chroma.decode(0.040451), 1e-5)
    close(chroma.encode(chroma.decode(0.5)), 0.5, 1e-9)


def test_every_space_round_trips(chroma):
    purple = Colour(0x9B, 0x51, 0xE0)
    assert chroma.from_linear(chroma.linear(purple)) == purple
    assert chroma.from_xyz(chroma.xyz(purple)) == purple
    assert chroma.from_oklab(chroma.oklab(purple)) == purple
    assert chroma.from_oklch(chroma.oklch(purple)) == purple
    assert chroma.from_lab(chroma.lab(purple)) == purple
    assert chroma.from_hsl(chroma.hsl(purple)) == purple


def test_white_sits_at_d65(chroma):
    white = Colour(255, 255, 255)
    point = chroma.xy(white)
    close(point["x"], 0.3127)
    close(point["y"], 0.3290)
    close(chroma.luminance(white), 1.0)
    close(chroma.lightness(white), 1.0)


def test_out_of_gamut_is_refused_and_fit_keeps_the_hue(chroma):
    from monty.errors import MontyError

    with pytest.raises(MontyError, match="outside the sRGB gamut"):
        chroma.from_oklch({"l": 0.5, "c": 0.4, "h": 30})
    fitted = chroma.oklch(chroma.fit({"l": 0.5, "c": 0.4, "h": 30}))
    close(fitted["h"], 30, 1.0)
    assert fitted["c"] < 0.4


def test_the_locus_holds_white_and_leaves_out_imaginary_colours(chroma):
    assert chroma.visible({"x": 0.3127, "y": 0.3290})
    assert chroma.visible({"x": 0.64, "y": 0.33})
    assert not chroma.visible({"x": 0.8, "y": 0.8})
    assert not chroma.visible({"x": 0.05, "y": 0.9})


def test_wavelengths_sweep_from_violet_to_red(chroma):
    hues = [chroma.oklch(chroma.wavelength(nm))["h"] for nm in (450, 500, 550, 600, 650)]
    assert hues[0] > 250
    assert hues[-1] < 40
    assert chroma.wavelength(550) == Colour(0, 255, 0)


def test_mixing_in_light_is_brighter_than_mixing_bytes(chroma):
    red, green = Colour(255, 0, 0), Colour(0, 255, 0)
    bytes_mid = chroma.mix(red, green, 0.5, "srgb")
    light_mid = chroma.mix(red, green, 0.5, "linear")
    assert chroma.luminance(light_mid) > chroma.luminance(bytes_mid)
    assert chroma.mix(red, green, 0, "oklab") == red
    assert chroma.mix(red, green, 1, "oklab") == green


def test_a_hue_blend_takes_the_shorter_way_round(chroma):
    # 350 degrees to 10 degrees passes through 0, not through 180.
    mid = chroma.mix(chroma.from_hsl({"h": 350, "s": 1, "l": 0.5}), chroma.from_hsl({"h": 10, "s": 1, "l": 0.5}), 0.5, "hsl")
    close(chroma.hsl(mid)["h"], 0, 1.0)


def test_grey_keeps_the_lightness(chroma):
    purple = Colour(0x9B, 0x51, 0xE0)
    grey = chroma.grey(purple)
    assert grey.r == grey.g == grey.b
    close(chroma.lightness(grey), chroma.lightness(purple), 0.01)


def test_contrast_of_black_on_white_is_twenty_one(chroma):
    close(chroma.contrast(Colour(0, 0, 0), Colour(255, 255, 255)), 21.0, 0.01)
    close(chroma.contrast(Colour(255, 255, 255), Colour(255, 255, 255)), 1.0, 0.001)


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
    from monty.errors import MontyError

    with pytest.raises(MontyError, match=r"wants fn\(num, num\) -> Colour"):
        Interpreter().run("paint(1, 1, fn(x: num, y: num) => 3)")


def test_a_list_of_colours_renders_as_a_strip():
    bundle = render([Colour(255, 0, 0), Colour(0, 0, 255)])
    view = bundle.data["application/vnd.monty.colours+json"]
    assert view == {"kind": "colours", "colours": ["#ff0000", "#0000ff"]}
