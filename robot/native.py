"""Robot datasets on disk, and the bytes an openpi policy server speaks.
Nothing here knows about robots beyond those two formats, and everything
leaves as data the caller types."""

import base64
import hashlib
import itertools
import json
import math
import os
import ssl
import struct
import sys
import threading
import time
from array import array
from pathlib import Path
from socket import SHUT_RDWR
from urllib.parse import urlsplit

from monty.errors import MontyError
from monty.interp import _connect
from monty.media import MImage, _run_ffmpeg, _scratch_name, content_hash, scratch
from monty.table import Column
from monty.values import MISSING, JsonValue, MontyMap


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


def _where(root: Path, index: int, wanted: list) -> dict:
    """The row of episode metadata that says where one episode is stored."""
    wanted = [*wanted, "length"]
    for path in sorted((root / "meta" / "episodes").rglob("*.parquet")):
        row = _read(path, wanted, [("episode_index", "==", index)])
        if row["length"]:
            return {name: values[0] for name, values in row.items()}
    raise MontyError(f"{root} has no episode {index}")


def _episode_data(root, index):
    root, index = Path(str(root)).expanduser(), int(index)
    info = _info(root)
    at = _where(root, index, ["data/chunk_index", "data/file_index"])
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


def _cameras(root):
    features = _info(Path(str(root)).expanduser())["features"]
    return [name for name, feature in features.items() if feature.get("dtype") == "video"]


def _frames(root, index, camera, every):
    root, index, every = Path(str(root)).expanduser(), int(index), int(every)
    known = _cameras(root)
    if camera not in known:
        raise MontyError(
            f"{root} has no video from {camera}", hint=f"it has {', '.join(known) or 'none'}"
        )
    info, name = _info(root), f"videos/{camera}"
    at = _where(
        root, index, [f"{name}/chunk_index", f"{name}/file_index", f"{name}/from_timestamp"]
    )
    path = _file(root / info["video_path"].format(
        video_key=camera,
        chunk_index=at[f"{name}/chunk_index"], file_index=at[f"{name}/file_index"],
    ))
    want = -(-at["length"] // every)
    # Several episodes share a video. Half a frame early, so that rounding in
    # the stored time cannot lose the first frame or let in the one before it.
    start = max(0.0, at[f"{name}/from_timestamp"] - 0.5 / info["fps"])
    out = scratch() / _scratch_name("episode", content_hash(str(path)), index, every)
    if not out.exists():
        out.mkdir()
        _run_ffmpeg([
            "ffmpeg", "-y", "-loglevel", "error", "-ss", f"{start:.6f}", "-i", str(path),
            "-vf", rf"select=not(mod(n\,{every}))", "-fps_mode", "passthrough",
            "-frames:v", str(want), "-compression_level", "1", str(out / "f%06d.png"),
        ])
    found = sorted(out.glob("f*.png"))
    if len(found) != want:
        raise MontyError(f"episode {index} needs {want} frames and {path} gave {len(found)}")
    return [MImage(str(p)) for p in found]


# openpi's wire format is msgpack, with a NumPy array written as a map of its
# bytes, dtype and shape. The websocket frames are made here and not in
# web.mt because two camera images are 300,000 bytes, and masking those one
# at a time in monty takes longer than the policy does.


def _msgpack():
    try:
        import msgpack  # optional, and only a policy server needs it
    except ImportError:
        raise MontyError(
            "talking to a policy server needs msgpack", hint="uv pip install msgpack"
        ) from None
    return msgpack


def _array(data: bytes, dtype: str, shape: list) -> dict:
    return {b"__ndarray__": True, b"data": data, b"dtype": dtype, b"shape": shape}


def _image(image: MImage, channels_first: bool) -> dict:
    width, height, rgba = image.buffer()
    planes = [rgba[c::4] for c in range(3)]
    if channels_first:
        return _array(b"".join(planes), "|u1", [3, height, width])
    out = bytearray(3 * width * height)
    for c, plane in enumerate(planes):
        out[c::3] = plane
    return _array(bytes(out), "|u1", [height, width, 3])


def _is_number(value) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _numbers(values: list, name: str) -> dict:
    """A list of numbers, or a list of equally long ones, as doubles."""
    shape = [len(values)]
    if values and isinstance(values[0], (list, Column)):
        shape.append(len(values[0]))
        if any(not isinstance(row, (list, Column)) or len(row) != shape[1] for row in values):
            raise MontyError(f"the rows of {name} are not all as long as each other")
        values = [v for row in values for v in row]
    if not all(map(_is_number, values)):
        raise MontyError(f"{name} holds something that is not a number")
    if not all(map(math.isfinite, values)):
        raise MontyError(f"{name} holds a number that is not finite")
    data = array("d", values)
    if sys.byteorder == "big":
        data.byteswap()
    return _array(data.tobytes(), "<f8", shape)


def _outgoing(value, name: str, channels_first: bool):
    if isinstance(value, JsonValue):
        value = value.data
    if isinstance(value, MontyMap):
        value = value.items
    if isinstance(value, dict):
        return {str(k): _outgoing(v, str(k), channels_first) for k, v in value.items()}
    if isinstance(value, MImage):
        return _image(value, channels_first)
    if isinstance(value, (list, Column)):
        return _numbers(list(value), name)
    if isinstance(value, (str, bool)):
        return value
    if _is_number(value):
        return _numbers([value], name) | {b"shape": []}
    if value is MISSING or value is None:
        raise MontyError(f"{name} is missing from the observation")
    raise MontyError(
        f"{name} cannot go in an observation",
        hint="images, numbers, lists of numbers and text can",
    )


def _incoming(found: dict):
    """What msgpack calls on every map, innermost first."""
    if b"__npgeneric__" in found:
        return found[b"data"]
    if b"__ndarray__" not in found:
        return found
    dtype, shape = found[b"dtype"], found[b"shape"]
    code = {"f2": "e", "f4": "f", "f8": "d", "u1": "B", "i1": "b", "b1": "?",
            "i4": "i", "i8": "q", "u4": "I", "u8": "Q"}.get(dtype[1:])
    if code is None:
        raise MontyError(f"the policy server sent an array of {dtype}, which has no reader here")
    order = ">" if dtype[0] == ">" else "<"
    size = struct.calcsize(order + code)
    flat = list(struct.unpack(f"{order}{len(found[b'data']) // size}{code}", found[b"data"]))
    if len(flat) != math.prod(shape):
        raise MontyError(f"the policy server sent {len(flat)} numbers for a shape of {shape}")
    if not shape:
        return flat[0]
    for width in reversed(shape[1:]):
        flat = [flat[i : i + width] for i in range(0, len(flat), width)] if width else []
    return flat


def _unpack(data: bytes, label: str):
    msgpack = _msgpack()
    try:
        found = msgpack.unpackb(data, object_hook=_incoming)
    except (ValueError, KeyError, TypeError, struct.error, msgpack.UnpackException) as error:
        raise MontyError(f"{label} sent a message that is not openpi's: {error}") from None
    if not isinstance(found, dict):
        raise MontyError(f"{label} sent a message that is not openpi's")
    return found


def _drop(socket, message: str):
    """Give up on this connection. A reply still on its way would otherwise
    be read as the answer to the next observation."""
    socket.m_close()
    raise MontyError(message)


def _send(socket, opcode: int, payload: bytes, until: float):
    size = len(payload)
    if size < 126:
        head = bytes([128 | opcode, 128 | size])
    elif size < 65536:
        head = bytes([128 | opcode, 254]) + struct.pack(">H", size)
    else:
        head = bytes([128 | opcode, 255]) + struct.pack(">Q", size)
    mask = os.urandom(4)
    key = int.from_bytes((mask * (size // 4 + 1))[:size], "big")
    body = (int.from_bytes(payload, "big") ^ key).to_bytes(size, "big")
    try:
        socket.raw.settimeout(max(0.001, until - time.monotonic()))
        socket.raw.sendall(head + mask + body)
    except TimeoutError:
        socket.m_close()
        raise
    except OSError as error:
        _drop(socket, f"send to {socket.label} failed: {error}")


def _take(socket, count: int, until: float) -> bytes:
    while len(socket._buffer) < count:
        left = until - time.monotonic()
        if left <= 0:
            raise TimeoutError
        socket.raw.settimeout(left)
        chunk = socket.raw.recv(65536)
        if not chunk:
            raise ConnectionError("it closed the connection")
        socket._buffer += chunk
    data, socket._buffer = socket._buffer[:count], socket._buffer[count:]
    return data


def _message(socket, until: float) -> tuple:
    """The next whole message as (opcode, bytes). Pings are answered on the
    way, and a close comes back as opcode 8."""
    kind, whole = None, b""
    while True:
        first, second = _take(socket, 2, until)
        size = second & 127
        if size > 125:
            width = 2 if size == 126 else 8
            size = int.from_bytes(_take(socket, width, until), "big")
        payload = _take(socket, size, until)
        opcode = first & 15
        if opcode == 9:
            _send(socket, 10, payload, until)
        elif opcode == 8:
            return 8, payload
        elif opcode != 10:
            kind = kind or opcode
            whole += payload
            if first & 128:
                return kind, whole


def _reply(socket, until: float) -> bytes:
    """The answer, or TimeoutError with the connection given up on."""
    try:
        kind, data = _message(socket, until)
    except TimeoutError:
        socket.m_close()
        raise
    except OSError as error:
        _drop(socket, f"lost {socket.label}: {error}")
    if kind == 8:
        _drop(socket, f"{socket.label} closed the connection: {data[2:].decode(errors='replace')}")
    if kind == 1:
        # The server sends a traceback as text, and then hangs up.
        lines = data.decode(errors="replace").strip().splitlines() or ["no reason given"]
        _drop(socket, f"the policy failed: {lines[-1]}")
    return data


def _open(url, key, seconds):
    _msgpack()
    try:
        return _dial(url, key, time.monotonic() + seconds)
    except TimeoutError:
        raise MontyError(
            f"{url} did not introduce itself", hint="is it an openpi policy server?"
        ) from None


def _dial(url, key, until):
    """A websocket to a policy server, and what the server says first. A
    server that is still thinking accepts the connection and says nothing, so
    running out of time is a TimeoutError here and not a failure."""
    at = urlsplit(str(url))
    if at.scheme not in ("ws", "wss") or not at.hostname:
        raise MontyError(f"{url} is not a ws:// or wss:// address")
    secure = at.scheme == "wss"
    socket = _connect(
        at.hostname, at.port or (443 if secure else 80), timeout=max(0.001, until - time.monotonic()), tls=secure
    )
    nonce = base64.b64encode(os.urandom(16)).decode()
    lines = [
        f"GET {at.path or '/'} HTTP/1.1", f"Host: {at.netloc}", "Upgrade: websocket",
        "Connection: Upgrade", f"Sec-WebSocket-Key: {nonce}", "Sec-WebSocket-Version: 13",
    ]
    if key:
        lines.append(f"Authorization: Api-Key {key}")
    accept = hashlib.sha1((nonce + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
    try:
        socket.raw.sendall(("\r\n".join(lines) + "\r\n\r\n").encode())
        head = b""
        while not head.endswith(b"\r\n\r\n"):
            head += _take(socket, 1, until)
            if len(head) > 65536:
                _drop(socket, f"{url} did not answer the websocket handshake")
        status, *fields = head.decode("latin-1").split("\r\n")
        given = {k.strip().lower(): v.strip() for k, _, v in (f.partition(":") for f in fields)}
        if status.split(" ")[1:2] != ["101"]:
            _drop(socket, f"{url} refused the websocket with {status}")
        if given.get("sec-websocket-accept") != base64.b64encode(accept).decode():
            _drop(socket, f"{url} answered the websocket handshake with the wrong key")
        about = _unpack(_reply(socket, until), socket.label)
    except TimeoutError:
        socket.m_close()
        raise
    except OSError as error:
        _drop(socket, f"lost {url}: {error}")
    return {"about": JsonValue(about), "socket": socket}


def _alive(socket) -> bool:
    """Whether the server is still there, after answering the pings that
    arrived since the last call. A server hangs up on a client that leaves
    them unanswered."""
    if socket.closed:
        return False
    try:
        socket.raw.settimeout(0)
        while True:
            chunk = socket.raw.recv(65536)
            if not chunk:
                socket.m_close()
                return False
            socket._buffer += chunk
    except (BlockingIOError, ssl.SSLWantReadError):
        pass
    except OSError:
        socket.m_close()
        return False
    until = time.monotonic() + 1
    try:
        while socket._buffer:
            first, second = socket._buffer[0], (socket._buffer + b"\0")[1]
            if first & 15 not in (9, 10):
                socket.m_close()
                return False
            size = second & 127
            _take(socket, 2, until)
            payload = _take(socket, size, until)
            if first & 15 == 9:
                _send(socket, 10, payload, until)
    except (OSError, MontyError):
        socket.m_close()
        return False
    return True


def _packed(policy, seen) -> bytes:
    if not isinstance(seen, (dict, MontyMap)):
        raise MontyError("an observation is a record", hint='{state: [0, 1], prompt: "lift"}')
    return _msgpack().packb(_outgoing(seen, "the observation", policy["channels_first"]))


def _exchange(policy, payload: bytes, seconds: float):
    """One question and its answer, or MISSING when time runs out."""
    start = time.monotonic()
    until = start + seconds
    try:
        if not _alive(policy["socket"]):
            policy["socket"] = _dial(policy["url"], policy["key"], until)["socket"]
        socket = policy["socket"]
        _send(socket, 2, payload, until)
        reply = _unpack(_reply(socket, until), socket.label)
    except TimeoutError:
        return MISSING
    took = time.monotonic() - start
    steps = _chunk(reply, policy["joints"])
    rest = {name: value for name, value in reply.items() if name != "actions"}
    return {"steps": JsonValue(steps), "rest": JsonValue(rest), "took": took}


def _infer(policy, seen, seconds):
    return _exchange(policy, _packed(policy, seen), seconds)


def _chunk(reply: dict, joints: list) -> dict:
    steps = reply.get("actions")
    if not isinstance(steps, list) or not all(isinstance(step, list) for step in steps):
        raise MontyError(
            "the policy gave no chunk of actions", hint=f"it gave {', '.join(map(str, reply))}"
        )
    for i, step in enumerate(steps):
        if len(step) != len(joints):
            raise MontyError(
                f"the policy gives {len(step)} actions a step, and joints names {len(joints)}"
            )
        for name, value in zip(joints, step, strict=True):
            if not math.isfinite(value):
                raise MontyError(f"the policy gave {value} for {name} at step {i}")
    return {name: [step[k] for step in steps] for k, name in enumerate(joints)}


class _Call:
    """An exchange on a thread of its own. The observation is packed before
    the thread starts, so the thread touches the socket and nothing else."""

    def __init__(self, policy, payload, seconds):
        self.policy = policy
        self.answer = None
        self.failed = ""
        self.thread = threading.Thread(
            target=self.work, args=(payload, seconds), daemon=True
        )
        self.thread.start()

    def work(self, payload, seconds):
        try:
            self.answer = _exchange(self.policy, payload, seconds)
        except Exception as error:  # noqa: BLE001 - the loop has to hold the robot first
            self.failed = getattr(error, "message", "") or str(error) or type(error).__name__


_calls: dict = {}
_numbering = itertools.count(1)


def _start(policy, seen, seconds):
    number = float(next(_numbering))
    _calls[number] = _Call(policy, _packed(policy, seen), seconds)
    return number


def _poll(number):
    call = _calls[number]
    if call.thread.is_alive():
        return MISSING
    del _calls[number]
    late = call.answer is MISSING
    answer = call.answer if isinstance(call.answer, dict) else {}
    return {
        "failed": call.failed, "late": late,
        "steps": answer.get("steps", JsonValue({})), "took": answer.get("took", 0.0),
    }


def _abandon(number):
    call = _calls.pop(number)
    held = call.policy["socket"]
    try:
        held.raw.shutdown(SHUT_RDWR)  # wakes a thread waiting to read
    except OSError:
        pass
    call.thread.join(2)
    call.policy["socket"].m_close()


def _now():
    return time.monotonic()


def _wait(until):
    left = until - time.monotonic()
    if left > 0:
        time.sleep(left)
