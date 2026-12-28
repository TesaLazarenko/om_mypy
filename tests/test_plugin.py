# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""mypy loads the plugin and works as without it."""

from pathlib import Path

from mypy import api

import om_mypy


def test_mypy_loads_the_plugin(tmp_path: Path) -> None:
    config = tmp_path / "mypy.ini"
    config.write_text("[mypy]\nplugins = om_mypy.plugin\n")
    source = tmp_path / "example.py"
    source.write_text('number: int = "text"\n')
    cache = tmp_path / "cache"
    output, errors, code = api.run(
        ["--config-file", str(config), "--cache-dir", str(cache), str(source)]
    )
    assert errors == ""
    assert "[assignment]" in output
    assert code == 1


def test_the_core_is_compiled() -> None:
    assert om_mypy.__version__
