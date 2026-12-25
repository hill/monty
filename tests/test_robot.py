"""LeRobot episodes read from disk, in the layout LeRobot v3 writes."""

import json

import pyarrow as pa
import pyarrow.parquet as pq
import pytest
from conftest import errors

from monty.errors import MontyError
from monty.interp import Interpreter

JOINTS = ["elbow.pos", "gripper.pos"]
VECTOR = {"dtype": "float32", "shape": [2]}
SCALAR = {"shape": [1], "names": None}


def write(path, **columns):
    path.parent.mkdir(parents=True, exist_ok=True)
    pq.write_table(pa.table({name.replace("__", "/"): c for name, c in columns.items()}), path)


@pytest.fixture
def root(tmp_path):
    """Two episodes of 3 and 2 frames that share one data file."""
    (tmp_path / "meta").mkdir()
    (tmp_path / "meta/info.json").write_text(json.dumps({
        "codebase_version": "v3.0", "robot_type": "so100", "fps": 10,
        "total_episodes": 2, "total_frames": 5,
        "data_path": "data/chunk-{chunk_index:03d}/file-{file_index:03d}.parquet",
        "features": {
            "action": {**VECTOR, "names": JOINTS},
            "observation.state": {**VECTOR, "names": {"motors": JOINTS}},
            "extra": {**VECTOR, "names": None},
            "timestamp": {"dtype": "float32", **SCALAR},
            "next.done": {"dtype": "bool", **SCALAR},
            "observation.images.up": {"dtype": "video", "shape": [4, 4, 3], "names": None},
        },
    }))
    (tmp_path / "meta/stats.json").write_text(json.dumps({
        "action": {"mean": [1, 2], "std": [3, 4], "min": [0, 0], "max": [9, 8], "count": [5]},
        "timestamp": {"mean": [0.1], "std": [0.2], "min": [0], "max": [0.3], "count": [5]},
        "next.done": {"mean": [0.4], "std": [0.5], "min": [False], "max": [True]},
        "observation.images.up": {"mean": [[[0.5]]], "std": [[[0.1]]], "min": [], "max": []},
    }))
    write(
        tmp_path / "meta/episodes/chunk-000/file-000.parquet",
        episode_index=[0, 1], data__chunk_index=[0, 0], data__file_index=[0, 0], length=[3, 2],
    )
    pairs = [[float(i), float(i) * 10] for i in range(5)]
    write(
        tmp_path / "data/chunk-000/file-000.parquet",
        **{"observation.state": pairs}, action=pairs, extra=pairs,
        timestamp=pa.array([0, 0.1, 0.2, 0, 0.1], pa.float32()),
        frame_index=[0, 1, 2, 0, 1], episode_index=[0, 0, 0, 1, 1],
    )
    return tmp_path


def run(root, source):
    return Interpreter().run(f'use "robot"\nlet root = "{root}"\n{source}')


STEP = "Table[{timestamp: num[s], action_elbow_pos: num[deg], observation_state: num[]}]"


def test_an_episode_is_a_table(root):
    got = run(root, f"let t = robot.episode(root, 1) as {STEP}\nt.rows()")
    assert [row["action_elbow_pos"] for row in got] == [3, 4]
    assert [row["observation_state"] for row in got] == [[3, 30], [4, 40]]
    assert [row["timestamp"] for row in got] == [0, pytest.approx(0.1)]


def test_the_columns_can_be_listed_before_typing_them(root):
    assert run(root, "robot.columns(root)") == [
        "action", "action_elbow_pos", "action_gripper_pos",
        "observation_state", "observation_state_elbow_pos", "observation_state_gripper_pos",
        "extra", "extra_0", "extra_1", "timestamp", "next_done",
    ]


def test_the_dataset_describes_itself(root):
    assert run(root, "robot.info(root).fps") == 10


def test_the_training_statistics_go_by_column_name(root):
    got = run(root, "robot.dataset_stats(root)").items
    assert list(got) == ["action_elbow_pos", "action_gripper_pos", "timestamp"]
    assert got["action_gripper_pos"] == {"mean": 2, "std": 4, "low": 0, "high": 8}


def test_statistics_of_the_wrong_width_are_refused(root):
    path = root / "meta/stats.json"
    held = json.loads(path.read_text())
    held["action"]["mean"] = [1]
    path.write_text(json.dumps(held))
    with pytest.raises(MontyError, match="action has 2 numbers and statistics for 1"):
        run(root, "robot.dataset_stats(root)")


def test_a_missing_episode_is_named(root):
    with pytest.raises(MontyError, match="has no episode 7"):
        run(root, "robot.episode(root, 7)")


def test_a_short_data_file_is_not_passed_off_as_an_episode(root):
    write(root / "data/chunk-000/file-000.parquet", frame_index=[0], episode_index=[0])
    with pytest.raises(MontyError, match="should have 3 frames"):
        run(root, "robot.episode(root, 0)")


def test_an_older_dataset_is_refused(root):
    info = json.loads((root / "meta/info.json").read_text())
    (root / "meta/info.json").write_text(json.dumps({**info, "codebase_version": "v2.1"}))
    with pytest.raises(MontyError, match="v2.1"):
        run(root, "robot.episode(root, 0)")


@pytest.mark.parametrize("line, message", [
    # The middle frames differ, so the second pose is not in the first's.
    ("robot.then(a, a)", 'got {from: "tool"'),
    ("robot.turn(a, {frame: \"base\", x: x, y: x, z: x})", "argument wants"),
    ("robot.from_axis_angle(\"a\", \"b\", {x: d, y: d, z: d})", "num[deg]"),
    ("let v: Column[num[deg]] = robot.standardise(Column([d]), robot.stats(Column([d])))",
     "got Column[num]"),
])
def test_a_mix_up_is_caught_before_the_run(line, message):
    setup = (
        'use "robot"\nlet a = robot.from_wxyz("base", "tool", 1, 0, 0, 0)\n'
        "let x: num[m] = 1\nlet d: num[deg] = 90\n"
    )
    assert any(message in e for e in errors(setup + line)), errors(setup + line)
