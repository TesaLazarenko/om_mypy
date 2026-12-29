# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The entry point of mypy: `plugins = ["om_mypy.plugin"]`."""

from __future__ import annotations

import sys
from collections.abc import Callable
from functools import cache, cached_property, partial
from hashlib import blake2b
from pathlib import Path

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
from om_mypy.types import BASES, ENVIRONMENTS, Types

PRI_LOW = 20
CONVERSIONS = ("from_string", "to_date", "to_datetime", "to_string")
COMMANDS = ("odoo.fields.Command", "odoo.orm.commands.Command")
ROUTES = ("odoo.http.route", "odoo.http.routing_map.route")
# Classes that give attributes by names that only running code knows.
OPEN = (
    "odoo.http.HTTPRequest",
    "odoo.http._facade.HTTPRequest",
    "odoo.orm.query.TableSQL",
    "odoo.tools.safe_eval.wrap_module",
)
FIELDS = ("odoo.fields", "odoo.orm.fields")
SELF = ("typing.Self", "typing_extensions.Self")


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
        report(options)

    def get_additional_deps(self, file: MypyFile) -> list[tuple[int, str, int]]:
        if self.types.is_daemon and self.core.refresh(file.path):
            self.types.forget()
        module = self.core.module_of(file.fullname)
        if self.types.is_strict and self._is_foreign(file.fullname):
            classes.annotate(self.types, file)
        if self._has_moved_cache(file.fullname):
            return classes.import_moved_cache(file)
        if module is None or not _uses_odoo(file):
            return []
        packages = [f"odoo.addons.{module}", *self.core.packages(module)]
        return [(PRI_LOW, name, -1) for name in packages if name != file.fullname]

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
        module = fullname.rpartition(".")[0]
        if fullname in SELF and not self.types.is_analyzing:
            return partial(classes.self_annotation, self.types)
        if module.startswith(FIELDS) and not self.types.is_analyzing:
            return partial(classes.annotation, self.types)
        return None

    def get_customize_class_mro_hook(
        self, fullname: str
    ) -> Callable[[ClassDefContext], None] | None:
        if fullname in OPEN:
            return classes.open_class
        if fullname == "odoo.tools.misc.frozendict":
            return classes.base_frozendict
        if self.core.attributes(fullname):
            return partial(classes.add_attributes, self.types)
        if fullname.startswith("odoo.addons."):
            if self.types.model_of(fullname) is None:
                return partial(classes.prepare, self.types)
            return partial(classes.set_bases, self.types)
        return None

    def get_metaclass_hook(self, fullname: str) -> Callable[[ClassDefContext], None] | None:
        if fullname in ("odoo.models.MetaModel", "odoo.orm.models.MetaModel"):
            return classes.open_base_model
        return None

    def get_base_class_hook(self, fullname: str) -> Callable[[ClassDefContext], None] | None:
        if fullname.startswith("odoo."):
            return partial(classes.set_members, self.types)
        return None

    def get_attribute_hook(self, fullname: str) -> Callable[[AttributeContext], Type] | None:
        if not fullname.startswith("odoo."):
            return None
        owner, _, name = fullname.rpartition(".")
        if kind := self.core.reading(owner, name):
            return partial(methods.declared, self.types, kind)
        if owner in ENVIRONMENTS and (model := self.core.environment_model(name)):
            return partial(methods.environment_records, self.types, model)
        if owner in BASES and name == "__setattr__":
            return partial(methods.assigned, self.types)
        if owner in BASES or self.types.model_of(owner) is not None:
            return partial(methods.attribute, self.types, owner, name)
        return partial(methods.other_attribute, self.types)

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
        owner, _, name = fullname.rpartition(".")
        if name in ("__getitem__", "__contains__", "get") and _is_environment(owner):
            return partial(methods.environment_signature, self.types)
        if (name == "ref" and owner in ENVIRONMENTS) or name == "browse_ref":
            return partial(methods.checked_reference, self.types)
        if name in methods.SIGNATURES and self._is_model(owner):
            return partial(methods.signature, self.types, name)
        return None

    def get_function_hook(self, fullname: str) -> Callable[[FunctionContext], Type] | None:
        if fullname == "odoo.tools.sql.SQL":
            return partial(methods.sql, self.types)
        if fullname == "builtins.type":
            return methods.class_of
        if fullname == methods.DEFAULT_DICT or fullname.startswith("odoo.tools."):
            return None if self.types.is_strict else methods.container
        if "." not in fullname:  # `create of Item`, `"create" of "Item"`: a call of `super()`.
            return partial(methods.super_result, self.types, fullname.replace('"', "").split()[0])
        return None

    def get_function_signature_hook(
        self, fullname: str
    ) -> Callable[[FunctionSigContext], FunctionLike] | None:
        if fullname.startswith(FIELDS):
            return partial(methods.field_call, self.types)
        return methods.route if fullname in ROUTES else None

    def get_method_hook(self, fullname: str) -> Callable[[MethodContext], Type] | None:
        if fullname in COLLECTIONS:
            return partial(methods.mixed, self.types)
        if not fullname.startswith("odoo."):
            return None
        owner, _, name = fullname.rpartition(".")
        if name in ("__getitem__", "get") and owner in ENVIRONMENTS:
            return partial(methods.environment_item, self.types)
        if (name == "ref" and owner in ENVIRONMENTS) or name == "browse_ref":
            return partial(methods.reference, self.types)
        if name == "ref" and owner.startswith("odoo.tests."):
            return partial(methods.reference_id, self.types)
        if name == "__getitem__" and _is_environment(owner):
            return partial(methods.registry_item, self.types)
        if name in CONVERSIONS and owner.startswith(FIELDS):
            return methods.converted
        if owner in COMMANDS:
            return methods.command
        if self._is_model(owner):
            return partial(methods.result, self.types, name)
        return partial(methods.other_result, self.types)

    def _is_model(self, owner: str) -> bool:
        return owner in BASES or (
            owner.startswith("odoo.addons.") and self.types.model_of(owner) is not None
        )


# Methods that give what a collection holds.
COLLECTIONS = {
    *(f"builtins.list.{name}" for name in ("__getitem__", "__iter__", "pop")),
    *(
        f"builtins.dict.{name}"
        for name in ("__getitem__", "get", "items", "pop", "setdefault", "values")
    ),
}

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


def _is_environment(owner: str) -> bool:
    return owner in ENVIRONMENTS or owner.endswith("registry.Registry")


def plugin(version: str) -> type[Plugin]:
    """Called by mypy with its own version."""
    return OdooPlugin
