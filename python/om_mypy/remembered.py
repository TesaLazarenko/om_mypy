# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""What the last run knew. While no source changes, a run needs nothing else, so the structure is
read only when mypy asks about more than that."""

from __future__ import annotations

import json
import os
from collections.abc import Callable
from concurrent.futures import Future
from dataclasses import asdict, dataclass
from functools import cached_property
from pathlib import Path
from typing import cast

from om_mypy import _native
from om_mypy._native import Core, stamp
from om_mypy.config import Config

NAME = "remembered.json"
DATA = ("xml", "csv", "sql")


@dataclass(frozen=True)
class Known:
    """The answers to what every run asks."""

    key: list[object]
    laid: list[object]
    version: str
    python: list[int]
    own: list[str]
    broken: list[str]
    unavailable: dict[str, str]
    names: list[str]
    # The fingerprints of the modules that a run has met, and whether they are checked.
    modules: dict[str, tuple[str, bool]]
    # The mistakes in the data files of the modules that are checked.
    mistakes: list[tuple[str, str, int, str, str]]

    def save(self, root: Path) -> None:
        """Leaves the answers for the next run."""
        new = root / f".new-{os.getpid()}.json"
        new.write_text(json.dumps(asdict(self)), encoding="utf-8")
        new.replace(root / NAME)


def key_of(config: Config) -> list[object]:
    """Differs when a source, a setting or the plugin changes."""
    library = Path(_native.__file__).stat()
    now = stamp(config.odoo, list(config.addons), ["py", *DATA])
    return [config.dump(), str(now), library.st_mtime_ns, library.st_size]


def recall(root: Path, key: list[object]) -> Known | None:
    """What the last run left, if it is still so."""
    try:
        known = Known(**json.loads((root / NAME).read_text(encoding="utf-8")))
    except (OSError, ValueError, TypeError):
        return None
    return known if known.key == key and known.laid == _laid(root) else None


def remember(
    root: Path,
    key: list[object],
    core: Core,
    laid: tuple[list[str], list[str], dict[str, str]],
    asked: list[str],
) -> Known:
    """Asks the core for the answers and leaves them for the next run."""
    links, python = _laid(root), list(core.python)
    names, modules = core.module_names(), core.fingerprints()
    mistakes = [
        (module, one.file, one.line, one.code, one.message)
        for module in asked or laid[0]
        for one in core.check_data(module)
    ]
    known = Known(key, links, core.version, python, *laid, names, modules, mistakes)
    known.save(root)
    return known


def _laid(root: Path) -> list[object]:
    """Differs when another command changes the links."""
    return [(root / part).stat().st_mtime_ns for part in ("odoo", "odoo/addons")]


class Remembered:
    """Answers like the core and reads the structure only when it does not know the answer."""

    def __init__(
        self, root: Path, known: Future[Known], open_core: Callable[[], Core], core: Core | None
    ) -> None:
        self._root = root
        self._known = known
        self._open = open_core
        self._core = core

    def __getattr__(self, name: str) -> object:
        found: object = getattr(self._real(), name)
        setattr(self, name, found)  # The next time nobody asks here.
        return found

    @property
    def version(self) -> str:
        """The series of Odoo."""
        return self._core.version if self._core else self._known.result().version

    @property
    def python(self) -> tuple[int, ...]:
        """The oldest Python that runs this Odoo."""
        return self._core.python if self._core else tuple(self._known.result().python)

    def module_of(self, name: str) -> str | None:
        """The module of Odoo that a module of Python belongs to."""
        module = name.removeprefix("odoo.addons.").partition(".")[0]
        is_module = name.startswith("odoo.addons.") and module in self._names
        return module if is_module else None

    @cached_property
    def _names(self) -> set[str]:
        return set(self._core.module_names() if self._core else self._known.result().names)

    def is_checked(self, module: str) -> bool:
        """Whether messages about the module are for the user."""
        return self._answer(module)[1]

    def fingerprint(self, module: str) -> str:
        """Differs when the module looks different to mypy."""
        return self._answer(module)[0]

    def _answer(self, module: str) -> tuple[str, bool]:
        """A run meets a module outside of the dependencies when a file imports it."""
        modules = self._known.result().modules
        if module not in modules:
            core = self._real()
            modules[module] = core.fingerprint(module), core.is_checked(module)
            self._known.result().save(self._root)
        return modules[module]

    def _real(self) -> Core:
        if self._core is None:
            self._core = self._open()
        return self._core

    def as_core(self) -> Core:
        """For the plugin the two are the same."""
        return cast(Core, self)
