import hashlib
import json
import os
import sqlite3
import threading
from pathlib import Path

_hash_memo: dict[tuple, str] = {}


def content_hash(path: str) -> str:
    st = os.stat(path)
    key = (path, st.st_dev, st.st_ino, st.st_ctime_ns, st.st_mtime_ns, st.st_size)
    if key not in _hash_memo:
        h = hashlib.sha256()
        with open(path, "rb") as f:
            for chunk in iter(lambda: f.read(1 << 20), b""):
                h.update(chunk)
        _hash_memo[key] = h.hexdigest()
    return _hash_memo[key]


class Cache:
    """Model results keyed on (model, op, input content, request)."""

    def __init__(self, db_path: str | None = None):
        if db_path is None:
            root = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "monty"
            root.mkdir(parents=True, exist_ok=True)
            db_path = str(root / "cache.db")
        self._lock = threading.RLock()
        self.conn = sqlite3.connect(db_path, check_same_thread=False)
        with self._lock:
            self.conn.execute("create table if not exists results (key text primary key, value text)")

    def _key(self, model: str, op: str, chash: str, request) -> str:
        blob = json.dumps([model, op, chash, request], sort_keys=True)
        return hashlib.sha256(blob.encode()).hexdigest()

    def get(self, model: str, op: str, chash: str, request):
        with self._lock:
            row = self.conn.execute(
                "select value from results where key = ?", (self._key(model, op, chash, request),)
            ).fetchone()
        return json.loads(row[0]) if row else None

    def put(self, model: str, op: str, chash: str, request, value):
        with self._lock:
            self.conn.execute(
                "insert or replace into results values (?, ?)",
                (self._key(model, op, chash, request), json.dumps(value)),
            )
            self.conn.commit()

    def close(self):
        with self._lock:
            self.conn.close()
