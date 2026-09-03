import os
from concurrent.futures import ThreadPoolExecutor

from monty.cache import Cache, content_hash


def test_content_hash_changes_after_an_equal_size_rewrite(tmp_path):
    path = tmp_path / "value.bin"
    path.write_bytes(b"first")
    original_time = path.stat().st_mtime_ns
    first = content_hash(str(path))

    path.write_bytes(b"other")
    os.utime(path, ns=(original_time, original_time))

    assert content_hash(str(path)) != first


def test_a_cache_may_be_shared_by_notebook_threads():
    cache = Cache(":memory:")

    def round_trip(value):
        cache.put("model", "op", "content", {"value": value}, value)
        return cache.get("model", "op", "content", {"value": value})

    with ThreadPoolExecutor(max_workers=4) as pool:
        assert list(pool.map(round_trip, range(20))) == list(range(20))
