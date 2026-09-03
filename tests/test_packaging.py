import tomllib
from pathlib import Path

ROOT = Path(__file__).parent.parent


def test_the_wheel_includes_monty_packages():
    config = tomllib.loads((ROOT / "pyproject.toml").read_text())
    wheel = config["tool"]["hatch"]["build"]["targets"]["wheel"]
    assert wheel["force-include"] == {"std": "std", "sys": "sys", "web": "web"}


def test_the_binary_includes_monty_packages():
    spec = (ROOT / "packaging" / "monty.spec").read_text()
    assert '("../std", "std")' in spec
    assert '("../sys", "sys")' in spec
    assert '("../web", "web")' in spec


def test_each_pytest_test_has_a_one_minute_limit():
    config = tomllib.loads((ROOT / "pyproject.toml").read_text())
    assert "pytest-timeout>=2.4" in config["dependency-groups"]["dev"]
    assert config["tool"]["pytest"]["ini_options"]["timeout"] == 60
