# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The entry point of mypy: `plugins = ["om_mypy.plugin"]`."""

from __future__ import annotations

import sys
from collections.abc import Callable
from functools import cache, cached_property, partial
from hashlib import blake2b
from pathlib import Path
from typing import Any

from mypy.nodes import Import, ImportAll, ImportFrom, MypyFile
from mypy.options import Options
from mypy.plugin import (
    AnalyzeTypeContext,
    AttributeContext,
    ClassDefContext,
    FunctionContext,
    FunctionSigContext,
    MethodContext,
    MethodSigContext,
    Plugin,
    ReportConfigContext,
)
from mypy.types import FunctionLike, Type

import om_mypy
from om_mypy import _native, classes, methods
from om_mypy._native import Core, stamp
from om_mypy.config import ConfigError, find
from om_mypy.remembered import DATA
from om_mypy.types import Types

PRI_LOW = 20

# Kinds of questions to which only names of Odoo have answers.
QUESTIONS = frozenset(Core.names("questions"))

# The parts that answer questions of mypy, by the names that the core gives them.
PARTS: dict[str, Callable[..., Any]] = {
    part.__name__: part
    for part in (
        classes.add_attributes,
        classes.annotation,
        classes.prepare,
        classes.self_annotation,
        classes.set_bases,
        classes.set_members,
        methods.assigned,
        methods.attribute,
        methods.checked_reference,
        methods.container,
        methods.declared,
        methods.environment_item,
        methods.environment_records,
        methods.environment_signature,
        methods.field_call,
        methods.mixed,
        methods.other_attribute,
        methods.other_result,
        methods.reference,
        methods.reference_id,
        methods.registry_item,
        methods.result,
        methods.signature,
        methods.sql,
        methods.super_result,
    )
}
# Those that need no types of records.
PLAIN_PARTS: dict[str, Callable[..., Any]] = {
    part.__name__: part
    for part in (
        classes.base_frozendict,
        classes.open_base_model,
        classes.open_class,
        methods.class_of,
        methods.command,
        methods.converted,
        methods.route,
    )
}


class Hooks(dict[str, "Callable[..., Any] | None"]):
    """The parts that answer one kind of question. mypy asks about the same names over and over,
    so the core chooses once for each."""

    def __init__(self, types: Types, question: str) -> None:
        super().__init__()
        self._types = types
        self._question = question
        self._is_of_odoo = question in QUESTIONS

    def __missing__(self, name: str) -> Callable[..., Any] | None:
        is_strange = self._is_of_odoo and not name.startswith("odoo.")
        found = None if is_strange else self._types.core.hook(self._question, name)
        part: Callable[..., Any] | None = None
        if found:
            title, known = found
            part = PLAIN_PARTS.get(title) or partial(PARTS[title], self._types, *known)
        self[name] = part
        return part


class OdooPlugin(Plugin):
    """Passes the questions of mypy to the core."""

    def __init__(self, options: Options) -> None:
        super().__init__(options)
        # `odoo/fields.py` gives names from other files, which `--strict` forbids.
        options.per_module_options.setdefault("odoo.*", {}).setdefault("implicit_reexport", True)
        # mypy drops the bodies of functions in files that it only follows, and with them the
        # attributes that tests get from `cls.partner = …` of their base classes.
        options.per_module_options.setdefault("odoo.addons.*.tests.*", {})["preserve_asts"] = True
        options.build_per_module_cache()
        try:
            self.core = _core()
        except (ConfigError, ValueError) as error:
            raise SystemExit(f"om_mypy: {error}") from error
        if options.python_version < self.core.python:
            oldest = ".".join(map(str, self.core.python))
            needs = f"Odoo {self.core.version} needs Python {oldest}"
            raise SystemExit(f"om_mypy: {needs}: mypy takes --python-version {oldest}")
        # Nobody can annotate the functions of others, and `--strict` reports one's own functions
        # without annotations where they are.
        options.untyped_calls_exclude.append("odoo")
        self.types = Types(self.core, self.lookup_fully_qualified, options)
        self._annotation = Hooks(self.types, "annotation")
        self._attribute = Hooks(self.types, "attribute")
        self._base = Hooks(self.types, "base")
        self._function = Hooks(self.types, "function")
        self._function_signature = Hooks(self.types, "function_signature")
        self._metaclass = Hooks(self.types, "metaclass")
        self._method = Hooks(self.types, "method")
        self._method_signature = Hooks(self.types, "method_signature")
        self._mro = Hooks(self.types, "mro")
        report(options)

    def get_additional_deps(self, file: MypyFile) -> list[tuple[int, str, int]]:
        if self.types.is_daemon and self.core.refresh(file.path):
            self.types.forget()
            for known in (self._attribute, self._method, self._method_signature, self._mro):
                known.clear()  # Other classes may be of models now.
        module = self.core.module_of(file.fullname)
        if self.types.is_strict and self._is_foreign(file.fullname):
            classes.annotate(self.types, file)
        if self._has_moved_cache(file.fullname):
            return classes.import_moved_cache(file)
        package = f"odoo.addons.{module}"
        if module is None or not (file.fullname == package or _uses_odoo(file)):
            return []
        names = [package, *self.core.packages(module)]
        if file.fullname == package:
            # Whoever sees the module sees its models, also when no file imports them.
            names += sorted(self.core.model_files(module))
        return [(PRI_LOW, name, -1) for name in names if name != file.fullname]

    def get_additional_indirect_deps(self, file: MypyFile) -> set[str]:
        return self.types.used.get(file.fullname, set()) - {file.fullname}

    def report_config_data(self, ctx: ReportConfigContext) -> object:
        if ctx.id != "odoo" and not ctx.id.startswith("odoo."):
            return None
        module = self.core.module_of(ctx.id)
        # mypy reads a cached file again without a word to plugins when only a neighbour of it has
        # changed, and what `get_additional_deps` does to the file is lost.
        is_changed = self._has_moved_cache(ctx.id) or (
            self.types.is_strict and self._is_foreign(ctx.id)
        )
        return [
            om_mypy.__version__,
            self.core.version,
            module and self.core.fingerprint(module),
            self.types.is_strict,
            is_changed and self._sources,
        ]

    @cached_property
    def _sources(self) -> str:
        """Differs when a file of Odoo itself changes."""
        return str(stamp(find().odoo, [], ["py"]))

    def _is_foreign(self, name: str) -> bool:
        """Whether a module of Python is of Odoo and not of the modules that are checked."""
        module = self.core.module_of(name)
        is_odoo = name == "odoo" or name.startswith("odoo.")
        return is_odoo and not (module and self.core.is_checked(module))

    def _has_moved_cache(self, name: str) -> bool:
        return name == "odoo.tools" and self.core.version == "20.0"

    def get_type_analyze_hook(self, fullname: str) -> Callable[[AnalyzeTypeContext], Type] | None:
        return None if self.types.is_analyzing else self._annotation[fullname]

    def get_customize_class_mro_hook(
        self, fullname: str
    ) -> Callable[[ClassDefContext], None] | None:
        return self._mro[fullname]

    def get_metaclass_hook(self, fullname: str) -> Callable[[ClassDefContext], None] | None:
        return self._metaclass[fullname]

    def get_base_class_hook(self, fullname: str) -> Callable[[ClassDefContext], None] | None:
        return self._base[fullname]

    def get_attribute_hook(self, fullname: str) -> Callable[[AttributeContext], Type] | None:
        return self._attribute[fullname]

    def get_class_attribute_hook(self, fullname: str) -> Callable[[AttributeContext], Type] | None:
        """Lets classes use what `cls.partner = …` declares: to mypy it belongs to instances."""
        owner, _, name = fullname.rpartition(".")
        info = self.types.info(owner) if owner.startswith("odoo.") else None
        symbol = info.get(name) if info else None
        if symbol and symbol.implicit:
            symbol.implicit = False
        return None

    def get_method_signature_hook(
        self, fullname: str
    ) -> Callable[[MethodSigContext], FunctionLike] | None:
        return self._method_signature[fullname]

    def get_function_hook(self, fullname: str) -> Callable[[FunctionContext], Type] | None:
        return self._function[fullname]

    def get_function_signature_hook(
        self, fullname: str
    ) -> Callable[[FunctionSigContext], FunctionLike] | None:
        return self._function_signature[fullname]

    def get_method_hook(self, fullname: str) -> Callable[[MethodContext], Type] | None:
        return self._method[fullname]


# The core that the command has made for its own needs, for the first plugin.
ready: Core | None = None


def report(options: Options) -> None:
    """The command shows the mistakes in data files here: only a plugin sees all settings of mypy,
    and mypy itself tells about files of Python only."""


# The data files when a daemon began; without a daemon nobody asks.
_began: list[int] = []


def __getattr__(name: str) -> str:
    """mypy drops its cache when the version of a plugin changes, and the daemon starts anew; that
    is how it learns about XML files, which mypy does not watch."""
    if name != "__version__":
        raise AttributeError(name)
    if "mypy.dmypy_server" not in sys.modules:
        return _build()
    try:
        config = find()
    except ConfigError:
        return _build()
    now = stamp(config.odoo, list(config.addons), [*DATA])
    _began[:] = _began or [now]
    return _build() if _began == [now] else f"{_build()}-{now}"


@cache
def _build() -> str:
    """Differs when any file of the plugin does: mypy itself looks only at this one."""
    files = [*sorted(Path(__file__).parent.glob("*.py")), Path(_native.__file__)]
    return blake2b(b"".join(file.read_bytes() for file in files), digest_size=16).hexdigest()


def _core() -> Core:
    global ready
    core, ready = ready, None
    if core is None:
        config = find()
        core = Core(config.odoo, list(config.addons), list(config.asked))
    return core


def _uses_odoo(file: MypyFile) -> bool:
    """Whether the file can meet records; a library inside of a module cannot."""
    for one in file.imports:
        if isinstance(one, Import):
            names = [name for name, _ in one.ids]
        elif isinstance(one, (ImportFrom, ImportAll)) and not one.relative:
            names = [one.id]
        else:
            continue
        if any(name.partition(".")[0] == "odoo" for name in names):
            return True
    return False


def plugin(version: str) -> type[Plugin]:
    """Called by mypy with its own version."""
    return OdooPlugin
