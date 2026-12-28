# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Where Odoo and the modules are: `[tool.om_mypy]` of `pyproject.toml`."""

from __future__ import annotations

import json
import os
import sys
from dataclasses import dataclass
from pathlib import Path

if sys.version_info >= (3, 11):
    import tomllib
else:
    import tomli as tomllib

VARIABLE = "OM_MYPY"


class ConfigError(Exception):
    """The settings are missing or wrong."""


@dataclass(frozen=True)
class Config:
    """Absolute paths of Odoo, of the directories with modules and of that with the settings."""

    odoo: str
    addons: tuple[str, ...]
    directory: str
    asked: tuple[str, ...] = ()

    def dump(self, asked: list[str]) -> str:
        """The settings and the modules to check, for the plugin."""
        return json.dumps([self.odoo, self.addons, self.directory, asked])


def find() -> Config:
    """The settings that the command passes on, or those of the nearest `pyproject.toml`."""
    if passed := os.environ.get(VARIABLE):
        odoo, addons, directory, asked = json.loads(passed)
        return Config(odoo, tuple(addons), directory, tuple(asked))
    here = Path.cwd()
    for directory in (here, *here.parents):
        file = directory / "pyproject.toml"
        if file.is_file():
            section = _section(file)
            if section is not None:
                return _read(section, file)
    raise ConfigError("no pyproject.toml has the section [tool.om_mypy]")


def _section(file: Path) -> object:
    try:
        content = tomllib.loads(file.read_text(encoding="utf-8"))
    except tomllib.TOMLDecodeError as error:
        raise ConfigError(f"{file}: {error}") from error
    return content.get("tool", {}).get("om_mypy")


def _read(section: object, file: Path) -> Config:
    if not isinstance(section, dict):
        raise ConfigError(f"{file}: tool.om_mypy is not a table")
    if unknown := section.keys() - {"odoo", "addons"}:
        raise ConfigError(f"{file}: unknown key {min(unknown)!r} in [tool.om_mypy]")
    odoo = section.get("odoo")
    addons = section.get("addons", ["."])
    if not isinstance(odoo, str):
        raise ConfigError(f'{file}: [tool.om_mypy] needs odoo = "path to Odoo"')
    if not isinstance(addons, list) or not all(isinstance(path, str) for path in addons):
        raise ConfigError(f"{file}: addons in [tool.om_mypy] is not a list of paths")
    return Config(
        _absolute(file.parent, odoo),
        tuple(_absolute(file.parent, path) for path in addons),
        str(file.parent),
    )


def _absolute(base: Path, path: str) -> str:
    return str((base / Path(path).expanduser()).resolve())
