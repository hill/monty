import json
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import pytest

from monty.errors import MontyError
from monty.providers.remote import WorkerClient


class FakeProcess:
    def __init__(self):
        self.local = threading.local()
        self.state_lock = threading.Lock()
        self.active = 0
        self.overlapped = False
        self.stdin = self.Input(self)
        self.stdout = self.Output(self)

    class Input:
        def __init__(self, process):
            self.process = process

        def write(self, line):
            with self.process.state_lock:
                self.process.active += 1
                self.process.overlapped |= self.process.active > 1
            time.sleep(0.002)
            self.process.local.payload = json.loads(line)
            with self.process.state_lock:
                self.process.active -= 1

        def flush(self):
            pass

    class Output:
        def __init__(self, process):
            self.process = process

        def readline(self):
            payload = self.process.local.payload
            return json.dumps({"id": payload["id"], "result": payload["id"]}) + "\n"


def client_with(process):
    client = object.__new__(WorkerClient)
    client.proc = process
    client._next_id = 0
    client._lock = threading.Lock()
    return client


def test_worker_requests_are_serialised():
    process = FakeProcess()
    client = client_with(process)
    with ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(lambda _: client.request("work"), range(20)))
    assert sorted(results) == list(range(1, 21))
    assert process.overlapped is False


def test_worker_replies_must_match_the_request():
    process = FakeProcess()
    process.stdout.readline = lambda: '{"id": 999, "result": null}\n'
    with pytest.raises(MontyError, match="wrong request"):
        client_with(process).request("work")
