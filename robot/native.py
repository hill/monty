"""Reading robot datasets from disk. Nothing here knows about robots
beyond the file layout, and every row leaves as data the caller types."""

import json
from pathlib import Path

from monty.errors import MontyError
from monty.values import JsonValue


def _file(path) -> Path:
    found = Path(str(path)).expanduser()
    if not found.is_file():
        raise MontyError(f"no file at {found}")
    return found


def _read(path, names=None, keep=None) -> dict:
    """A Parquet file as a dict of columns, only the rows `keep` accepts."""
    try:
        from pyarrow import parquet  # optional, and only a dataset needs it
    except ImportError:
        raise MontyError(
            "reading Parquet needs pyarrow", hint="uv pip install pyarrow"
        ) from None
    try:
        return parquet.read_table(_file(path), columns=names, filters=keep).to_pydict()
    except (OSError, ValueError, KeyError) as error:
        raise MontyError(f"cannot read {path}: {error}") from None


def parquet(path):
    return JsonValue(_read(path))


def _read_json(path):
    try:
        return JsonValue(json.loads(_file(path).read_text()))
    except ValueError as error:
        raise MontyError(f"{path} is not JSON: {error}") from None


def _info(root: Path) -> dict:
    info = _read_json(root / "meta" / "info.json").data
    version = info.get("codebase_version")
    if not str(version).startswith("v3"):
        raise MontyError(f"{root} is a LeRobot {version} dataset, and this reads v3")
    return info


def _field(name: str) -> str:
    """A dataset's name for something as a name monty can write."""
    return "".join(c if c.isalnum() else "_" for c in name)


def _parts(feature: dict, width: int) -> list:
    """What each position of a vector is called, or its number when the
    dataset does not say."""
    names = feature.get("names")
    if isinstance(names, dict) and len(names) == 1:
        names = next(iter(names.values()))
    if isinstance(names, list) and len(names) == width:
        return [_field(str(n)) for n in names]
    return [str(i) for i in range(width)]


def _width(feature: dict) -> int:
    """How many numbers a stored vector holds, 0 for anything else."""
    shape = feature.get("shape") or []
    if feature.get("dtype") in ("video", "image", "string") or len(shape) != 1:
        return 0
    return shape[0] if shape[0] > 1 else 0


def _dataset_columns(root):
    out = []
    for name, feature in _info(Path(str(root)).expanduser())["features"].items():
        if feature.get("dtype") in ("video", "image"):
            continue
        out.append(_field(name))
        out.extend(f"{_field(name)}_{part}" for part in _parts(feature, _width(feature)))
    return out


def _stats_data(root):
    root = Path(str(root)).expanduser()
    held = _read_json(root / "meta" / "stats.json").data
    out = {}
    for name, feature in _info(root)["features"].items():
        # A true or false column has statistics too, with true as its largest.
        if feature.get("dtype") in ("video", "image", "bool") or name not in held:
            continue
        width = _width(feature)
        parts = [f"{_field(name)}_{part}" for part in _parts(feature, width)] or [_field(name)]
        found = held[name]
        if len(found["mean"]) != len(parts):
            raise MontyError(
                f"{name} has {len(parts)} numbers and statistics for {len(found['mean'])}"
            )
        for i, part in enumerate(parts):
            out[part] = {
                "mean": found["mean"][i], "std": found["std"][i],
                "low": found["min"][i], "high": found["max"][i],
            }
    return JsonValue(out)


def _where(root: Path, index: int) -> dict:
    """The row of episode metadata that says where one episode is stored."""
    wanted = ["data/chunk_index", "data/file_index", "length"]
    for path in sorted((root / "meta" / "episodes").rglob("*.parquet")):
        row = _read(path, wanted, [("episode_index", "==", index)])
        if row["length"]:
            return {name: values[0] for name, values in row.items()}
    raise MontyError(f"{root} has no episode {index}")


def _episode_data(root, index):
    root, index = Path(str(root)).expanduser(), int(index)
    info, at = _info(root), _where(root, index)
    path = root / info["data_path"].format(
        chunk_index=at["data/chunk_index"], file_index=at["data/file_index"]
    )
    raw = _read(path, keep=[("episode_index", "==", index)])
    if len(raw["frame_index"]) != at["length"]:
        raise MontyError(
            f"episode {index} should have {at['length']} frames and {path} "
            f"holds {len(raw['frame_index'])}"
        )
    if raw["frame_index"] != sorted(raw["frame_index"]):
        raise MontyError(f"episode {index}'s frames are out of order in {path}")
    out = {}
    for name, values in raw.items():
        out[_field(name)] = values
        feature = info["features"].get(name, {})
        for i, part in enumerate(_parts(feature, _width(feature))):
            out[f"{_field(name)}_{part}"] = [row[i] for row in values]
    return JsonValue(out)
