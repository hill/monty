import tomllib
from pathlib import Path

ROOT = Path(__file__).parent.parent


def test_the_wheel_includes_monty_packages():
    config = tomllib.loads((ROOT / "pyproject.toml").read_text())
    wheel = config["tool"]["hatch"]["build"]["targets"]["wheel"]
    assert wheel["force-include"] == {"sys": "sys", "web": "web", "math": "math", "chroma": "chroma", "robot": "robot"}


def test_the_binary_includes_monty_packages():
    spec = (ROOT / "packaging" / "monty.spec").read_text()
    assert '("../sys", "sys")' in spec
    assert '("../sys", "sys")' in spec
    assert '("../web", "web")' in spec


def test_the_worker_venv_installs_the_media_extra():
    # A frozen binary ships without pyproject.toml, so `monty setup` carries
    # its own copy of the list. This is what keeps the copy honest.
    from monty.setup import RUNTIME_PYPROJECT

    config = tomllib.loads((ROOT / "pyproject.toml").read_text())
    runtime = tomllib.loads(RUNTIME_PYPROJECT)
    assert runtime["project"]["dependencies"] == (
        config["project"]["optional-dependencies"]["media"]
    )


def test_each_pytest_test_has_a_one_minute_limit():
    config = tomllib.loads((ROOT / "pyproject.toml").read_text())
    assert "pytest-timeout>=2.4" in config["dependency-groups"]["dev"]
    assert config["tool"]["pytest"]["ini_options"]["timeout"] == 60
