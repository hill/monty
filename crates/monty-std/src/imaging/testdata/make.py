"""Writes scipy.json, the answers of other libraries that the tests in
imaging/tests.rs compare with, and the image files they read.

    python make.py
"""

import json
import struct
from pathlib import Path

import cv2
import numpy as np
import scipy
from PIL import Image
from scipy import ndimage as ndi
from scipy import signal, stats

HERE = Path(__file__).parent


def scene(width, height, most):
    y, x = np.mgrid[:height, :width]
    return ((x * 7919 + y * 104729 + x * y * 31 + (x * x * y) % 97) % most).astype(float)


def disc(r):
    n = int(r)
    y, x = np.mgrid[-n : n + 1, -n : n + 1]
    return x * x + y * y <= r * r


def smooth(img):
    return np.round(ndi.gaussian_filter(img, 1.5) * 10)


g = scene(13, 11, 1021)
wide = smooth(scene(40, 30, 4093))
mask = wide > np.median(wide)
eight = np.ones((3, 3))
labels, count = ndi.label(mask, eight)
labels4, count4 = ndi.label(mask)
ids = np.arange(1, count + 1)
wave = np.array([np.sin(i / 5) * 10 + (i * 7919 % 13) for i in range(120)])
found, props = signal.find_peaks(wave, prominence=3, distance=4, width=0)
flat, flat_props = signal.find_peaks([0, 1, 1, 1, 0, 2, 2, 1, 5, 0], prominence=0)
other = np.round(wide * 0.5 + smooth(scene(40, 30, 509)))
a8 = np.clip(wide / wide.max() * 255, 0, 255).astype(np.uint8)


def li_criterion(img, t):
    """Li and Lee's cross entropy, less the part that no threshold changes."""
    low = img.min()
    fore, back = img[img > t] - low, img[img <= t] - low
    return -fore.sum() * np.log(fore.mean()) - back.sum() * np.log(back.mean())


levels = np.unique(wide)[1:-1]
li_best = levels[np.argmin([li_criterion(wide, t) for t in levels])]

line_from, line_to = (2.5, 3.0), (30.25, 20.5)
n = round(float(np.hypot(line_to[0] - line_from[0], line_to[1] - line_from[1]))) + 1
xs, ys = np.linspace(line_from[0], line_to[0], n), np.linspace(line_from[1], line_to[1], n)

out = {
    "versions": {"scipy": scipy.__version__, "numpy": np.__version__, "opencv": cv2.__version__},
    "small": g.ravel().tolist(),
    "gaussian": ndi.gaussian_filter(g, 1.3).ravel().tolist(),
    "gaussian_wide": ndi.gaussian_filter(g, 6.0).ravel().tolist(),
    "laplacian": ndi.gaussian_laplace(g, 1.1).ravel().tolist(),
    "gradient_sigma": ndi.gaussian_gradient_magnitude(g, 0.9).ravel().tolist(),
    "sobel": (np.hypot(ndi.sobel(g, 0), ndi.sobel(g, 1)) / 8).ravel().tolist(),
    "mean": ndi.uniform_filter(g, 5).ravel().tolist(),
    "median": ndi.median_filter(g, 5).ravel().tolist(),
    "median_wide": ndi.median_filter(g, 9).ravel().tolist(),
    "disc_opening": ndi.grey_opening(g, footprint=disc(2.5)).ravel().tolist(),
    "wide": wide.ravel().tolist(),
    "otsu8": cv2.threshold(a8, 0, 255, cv2.THRESH_OTSU)[0],
    "eight": a8.ravel().tolist(),
    "li": li_best,
    "distance": ndi.distance_transform_edt(mask).ravel().tolist(),
    "median_value": float(np.median(wide)),
    "erode_disc": ndi.binary_erosion(mask, disc(2.5), border_value=1).ravel().astype(int).tolist(),
    "dilate_square": ndi.binary_dilation(mask, np.ones((5, 5))).ravel().astype(int).tolist(),
    "erode_diamond": ndi.binary_erosion(
        mask, ndi.generate_binary_structure(2, 1), iterations=2, border_value=1
    ).ravel().astype(int).tolist(),
    "dilate_element": ndi.binary_dilation(mask, [[1, 1, 0], [0, 1, 0], [0, 0, 0]]).ravel().astype(int).tolist(),
    "erode_element": ndi.binary_erosion(mask, [[1, 1, 0], [0, 1, 0], [0, 0, 0]], border_value=1)
    .ravel()
    .astype(int)
    .tolist(),
    "fill_holes": ndi.binary_fill_holes(mask).ravel().astype(int).tolist(),
    "labels": labels.ravel().tolist(),
    "count4": count4,
    "areas": ndi.sum_labels(mask, labels, ids).tolist(),
    "totals": ndi.sum_labels(wide, labels, ids).tolist(),
    "maxima": ndi.maximum(wide, labels, ids).tolist(),
    "centres": [[c[1], c[0]] for c in ndi.center_of_mass(mask, labels, ids)],
    "sweep": [int(ndi.label(wide > t, eight)[1]) for t in np.percentile(wide, [30, 50, 70, 90, 99])],
    "sweep_at": np.percentile(wide, [30, 50, 70, 90, 99]).tolist(),
    "profile": ndi.map_coordinates(wide, [ys, xs], order=1).tolist(),
    "wave": wave.tolist(),
    "peaks": found.tolist(),
    "prominences": props["prominences"].tolist(),
    "peak_left": props["left_ips"].tolist(),
    "peak_right": props["right_ips"].tolist(),
    "flat_peaks": flat.tolist(),
    "flat_prominences": flat_props["prominences"].tolist(),
    "other": other.ravel().tolist(),
    "pearson": float(stats.pearsonr(wide.ravel(), other.ravel())[0]),
    "pearson_masked": float(stats.pearsonr(wide[mask], other[mask])[0]),
}
(HERE / "scipy.json").write_text(json.dumps(out) + "\n")

y, x = np.mgrid[:5, :7]
ramp = (x * 9000 + y * 100).astype(np.uint16)
Image.fromarray(ramp).save(HERE / "ramp16.png")
Image.fromarray((ramp >> 8).astype(np.uint8)).save(HERE / "ramp8.png")
pages = [Image.fromarray((ramp // (i + 1)).astype(np.uint16)) for i in range(3)]
pages[0].save(HERE / "stack16.tif", save_all=True, append_images=pages[1:], compression="tiff_lzw")
Image.fromarray(ramp.astype(np.float32) / 7).save(HERE / "float32.tif", compression="tiff_adobe_deflate")
Image.fromarray(np.dstack([ramp >> 8, ramp >> 9, ramp >> 10]).astype(np.uint8)).save(
    HERE / "colour.tif", resolution=25400.0, resolution_unit="inch"
)


def bare_tiff(photometric, data, bits, samples=1, planar=1):
    """A big endian TIFF of one strip for each plane, written by hand so that
    its less common tags are not left to a library."""
    h, w = data.shape[-2:]
    body = data.astype(f">u{bits // 8}").tobytes()
    planes = samples if planar == 2 else 1
    size = len(body) // planes
    entries = [(256, 4, w), (257, 4, h), (259, 3, 1), (262, 3, photometric), (277, 3, samples), (278, 4, h), (284, 3, planar)]
    first, after = 8, 8 + len(body)
    extra = b""

    def many(tag, kind, values):
        nonlocal extra
        if len(values) == 1:
            entries.append((tag, kind, values[0]))
            return
        entries.append((tag, kind, (len(values), after + len(extra))))
        extra += b"".join(struct.pack(">H" if kind == 3 else ">I", v) for v in values)
        extra += b"\0" * (-len(extra) % 4)

    many(273, 4, [first + i * size for i in range(planes)])
    many(279, 4, [size] * planes)
    if samples == 2:
        entries.append((258, 3, (2, struct.unpack(">I", struct.pack(">HH", bits, bits))[0])))
        entries.append((338, 3, 0))
    else:
        many(258, 3, [bits] * samples)
    entries.sort()
    out = b"MM\0*" + struct.pack(">I", after + len(extra)) + body + extra + struct.pack(">H", len(entries))
    for tag, kind, value in entries:
        n, value = value if isinstance(value, tuple) else (1, value)
        packed = struct.pack(">HH", value, 0) if kind == 3 and n == 1 else struct.pack(">I", value)
        out += struct.pack(">HHI", tag, kind, n) + packed
    return out + struct.pack(">I", 0)


(HERE / "white_is_zero.tif").write_bytes(bare_tiff(0, ramp, 16))
(HERE / "planar.tif").write_bytes(bare_tiff(1, np.stack([ramp, ramp // 2]), 16, samples=2, planar=2))
