# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Runs `om-mypy` on modules with every version of Odoo.

`OM_MYPY_ODOO_SOURCES` names a directory with the sources of Odoo in `17.0` … `20.0`.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

import pytest

VARIABLE = "OM_MYPY_ODOO_SOURCES"
VERSIONS = ("17.0", "18.0", "19.0", "20.0")
MODULES = Path(__file__).parent / "modules"
STRICT = Path(__file__).parent / "strict"


@dataclass(frozen=True)
class Project:
    """A directory with modules and the settings of the plugin."""

    root: Path
    odoo: Path

    def start(self, *arguments: str) -> subprocess.Popen[str]:
        """Starts the command in the directory."""
        command = [str(Path(sys.executable).with_name("om-mypy")), *arguments]
        pipe = subprocess.PIPE
        return subprocess.Popen(command, cwd=self.root, stdout=pipe, stderr=pipe, text=True)

    def check(self, *arguments: str) -> str:
        """What the command prints; it must not fail."""
        output, errors = self.start(*arguments).communicate()
        assert errors == "", errors
        return output

    def edit(self, file: str, old: str, new: str) -> None:
        """Replaces the only place with a text."""
        path = self.root / file
        text = path.read_text(encoding="utf-8")
        assert text.count(old) == 1, (file, old)
        path.write_text(text.replace(old, new), encoding="utf-8")


def newer(version: str) -> tuple[str, ...]:
    """Odoo 20 does not run on older versions of Python, but mypy can check for a newer one."""
    is_old = version == "20.0" and sys.version_info < (3, 12)
    return ("--", "--python-version", "3.12") if is_old else ()


def make_project(root: Path, version: str, modules: Path = MODULES) -> Project:
    """Copies the modules of the tests into a new directory."""
    sources = os.environ.get(VARIABLE)
    if not sources:
        pytest.skip(f"needs {VARIABLE}")
    odoo = Path(sources) / version
    assert (odoo / "odoo" / "release.py").is_file(), f"{odoo} has no Odoo"
    shutil.copytree(modules, root, dirs_exist_ok=True)
    (root / "pyproject.toml").write_text(f'[tool.om_mypy]\nodoo = "{odoo}"\n', encoding="utf-8")
    return Project(root, odoo)


@pytest.fixture(scope="session")
def projects(tmp_path_factory: pytest.TempPathFactory) -> dict[str, tuple[Project, str]]:
    """The projects of all versions with the output of a first run."""
    made = {
        version: make_project(tmp_path_factory.mktemp(f"odoo-{version}"), version)
        for version in VERSIONS
    }
    started = {version: project.start(*newer(version)) for version, project in made.items()}
    found = {}
    for version, process in started.items():
        output, errors = process.communicate()
        assert errors == "", errors
        found[version] = (made[version], output)
    return found


@pytest.fixture
def project(tmp_path: Path) -> Project:
    """A project of its own for a test that edits it."""
    return make_project(tmp_path, "19.0")
