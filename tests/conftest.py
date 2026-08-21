import pytest

from monty import dist as D
from monty.cache import Cache
from monty.interp import Interpreter
from monty.runtime import Runtime, set_runtime


@pytest.fixture(autouse=True)
def fresh_runtime(monkeypatch):
    monkeypatch.setenv("MONTY_FAKE", "1")
    set_runtime(Runtime(cache=Cache(":memory:")))
    D.set_seed(7)
    yield
    set_runtime(None)


@pytest.fixture
def run():
    interp = Interpreter()
    return interp.run
