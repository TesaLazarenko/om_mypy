# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Answers of the core as types of mypy."""

from __future__ import annotations

from collections.abc import Callable, Iterable

from mypy.nodes import MDEF, MypyFile, SymbolTable, SymbolTableNode, TypeInfo, Var
from mypy.options import Options
from mypy.subtypes import is_subtype
from mypy.types import (
    AnyType,
    ExtraAttrs,
    Instance,
    LiteralType,
    NoneType,
    ProperType,
    TupleType,
    Type,
    TypeAliasType,
    TypeOfAny,
    TypeType,
    UnionType,
    get_proper_type,
)

from om_mypy._native import Core, FieldType, Records
from om_mypy.nodes import Tree

BASES = frozenset(Core.names("base"))

_CLASSES = {
    "str": ("builtins.str",),
    "int": ("builtins.int",),
    "float": ("builtins.float",),
    "bool": ("builtins.bool",),
    "bytes": ("builtins.bytes",),
    "date": ("datetime.date",),
    "datetime": ("datetime.datetime",),
    "dict": ("builtins.dict",),
    "list": ("builtins.list",),
    "tuple": ("builtins.tuple",),
    "Environment": tuple(Core.names("environment")),
    "Registry": ("odoo.modules.registry.Registry", "odoo.orm.registry.Registry"),
    "Cursor": ("odoo.sql_db.Cursor",),
    "UUID": ("uuid.UUID",),
    "LazyGettext": ("odoo.tools.translate.LazyGettext", "odoo.tools.translate._lt"),
    "Session": ("odoo.http.Session", "odoo.http.session.Session"),
    "BinaryValue": ("odoo.tools.binary.BinaryValue",),
    "model": tuple(Core.names("base")),
}

_NAMES = {
    name: short
    for short in ("str", "int", "float", "bool", "bytes", "date", "datetime", "dict", "list")
    for name in _CLASSES[short]
} | {
    "builtins.set": "set",
    "builtins.frozenset": "frozenset",
    "_collections_abc.dict_keys": "dict_keys",
}


def any_type() -> AnyType:
    """What nobody but running code knows."""
    return AnyType(TypeOfAny.special_form)


class Types:
    """Builds types of records and of field values, as one module sees them."""

    def __init__(
        self,
        core: Core,
        lookup: Callable[[str], SymbolTableNode | None],
        options: Options,
    ) -> None:
        self.core = core
        self.is_daemon = options.fine_grained_incremental
        demands = ("disallow_untyped_calls", "disallow_untyped_decorators")
        sections = options.per_module_options.values()
        self.is_strict = any(
            getattr(options, name) or any(section.get(name) for section in sections)
            for name in demands
        )
        self.is_analyzing = False
        self.used: dict[str, set[str]] = {}
        self._tree: Tree | None = None
        self._lookup = lookup
        self._models: dict[str, str | None] = {}
        self._records: dict[tuple[str, str], TypeInfo] = {}
        self._fields: dict[tuple[str, str, str], FieldType | None] = {}
        self._errors: dict[tuple[str, str, str], tuple[str, str] | None] = {}

    def forget(self) -> None:
        """Drops what older sources told."""
        self._tree = None
        self._models.clear()
        self._records.clear()
        self._fields.clear()
        self._errors.clear()

    def model_of(self, name: str) -> str | None:
        """The model that a class builds."""
        if name not in self._models:
            self._models[name] = self.core.model_of(name)
        return self._models[name]

    def field(self, module: str, model: str, name: str) -> FieldType | None:
        """The field of a model as a module sees it."""
        key = (module, model, name)
        if key not in self._fields:
            self._fields[key] = self.core.field(module, model, name)
        return self._fields[key]

    def model_error(self, module: str, model: str, path: str) -> tuple[str, str] | None:
        """Why a file cannot use a model."""
        key = (module, model, path)
        if key not in self._errors:
            self._errors[key] = self.core.model_error(module, model, path)
        return self._errors[key]

    def tree(self, file: MypyFile) -> Tree:
        """The places of expressions in a file; mypy checks one file at a time."""
        if self._tree is None or self._tree.file is not file:
            self._tree = Tree(file, self.core.spots(file.path))
        return self._tree

    def viewer(self, file: str) -> str:
        """The module of Odoo whose view a file has; empty for a file outside of modules."""
        return self.core.module_of(file) or ""

    def info(self, name: str) -> TypeInfo | None:
        """The class with this full name when mypy knows it."""
        found = self._lookup(name)
        node = found.node if found else None
        return node if isinstance(node, TypeInfo) and node.mro else None

    def named(self, name: str) -> ProperType:
        """The type behind a name that the core uses."""
        if name == "ids":
            return self.generic("builtins.list", self.named("int"))
        if name == "values":
            return self.generic("typing.Mapping", self.named("str"), any_type())
        if name == "rows":
            return self.generic("typing.Iterable", self.named("values"))
        if name == "pair":  # A many2one as `read` gives it.
            fallback = self.generic("builtins.tuple", any_type())
            items: list[Type] = [self.named("int"), self.named("str")]
            return TupleType(items, fallback) if isinstance(fallback, Instance) else any_type()
        if name == "false":  # The empty value of Odoo.
            flag = self.named("bool")
            return LiteralType(False, flag) if isinstance(flag, Instance) else any_type()
        if name == "true":  # Suits both `bool` and `Literal[True]`; a variable with it is a `bool`.
            flag = self.named("bool")
            if isinstance(flag, Instance):
                flag = flag.copy_modified(last_known_value=LiteralType(True, flag))
            return flag
        for full_name in _CLASSES.get(name, ()):
            if info := self.info(full_name):
                return Instance(info, [any_type() for _ in info.type_vars])
        return NoneType() if name == "none" else any_type()

    def generic(self, name: str, *arguments: Type) -> ProperType:
        """A class of `builtins` or `typing` with arguments."""
        info = self.info(name)
        return Instance(info, list(arguments)) if info else any_type()

    def model_of_type(self, kind: Type) -> str | None:
        """The model of records."""
        proper = get_proper_type(kind)
        if isinstance(proper, Instance):
            return self.model_of(proper.type.fullname)
        return None

    def names(self, kind: Type) -> list[tuple[str, list[str]]]:
        """The names by which the core knows the parts of a type, each with those of its items."""
        found = []
        for part in flatten(kind):
            items: list[Type] = []
            if isinstance(part, TupleType):
                items = part.items
            elif isinstance(part, Instance):
                items = list(part.args[:1])
            parts = [one for item in items for one in flatten(item)]
            found.append((self._name(part), [self._name(one) for one in parts]))
        return found

    def _name(self, kind: ProperType) -> str:
        if isinstance(kind, NoneType):
            return "none"
        if isinstance(kind, LiteralType):
            kind = kind.fallback
        if isinstance(kind, TupleType):
            return "tuple"
        if not isinstance(kind, Instance):
            return "any"
        name = kind.type.fullname
        if name in BASES or self.model_of(name) is not None:
            return "model"
        return _NAMES.get(name, "any")

    def records(self, file: str, model: str) -> Instance | None:
        """Records of a model as the file sees them; none when mypy lacks some of its classes."""
        viewer = self.viewer(file)
        key = (viewer, model)
        cached = self._records.get(key)
        if cached is None or (self.is_daemon and not self._is_fresh(cached)):
            answer = self.core.records(viewer, model)
            cached = self._assemble(model, answer) if answer else None
            if cached is None:
                return None
            self._records[key] = cached
        self.use(file, cached.mro)
        return Instance(cached, [])

    def use(self, file: str, classes: Iterable[TypeInfo]) -> None:
        """Remembers that the types of the file depend on these classes."""
        modules = {one.module_name for one in classes if one.module_name.startswith("odoo.")}
        self.used.setdefault(file, set()).update(modules)

    def _is_fresh(self, info: TypeInfo) -> bool:
        return all(self.info(one.fullname) is one for one in info.mro[1:])

    def _assemble(self, model: str, answer: Records) -> TypeInfo | None:
        """The class of the records. It bears the name of the class that creates the model: every
        class of the model has that one among its bases, so records of all of them suit it."""
        found = [self.info(name) for name in answer.classes]
        infos = [info for info in found if info]
        if not infos or len(infos) != len(found):
            return None
        first = infos[0]
        root = next((one for one in infos[::-1] if self.model_of(one.fullname) == model), first)
        if answer.is_whole and root is first:
            return first
        whole = TypeInfo(SymbolTable(), root.defn, root.module_name)
        whole.bases = [Instance(first, [])]
        whole.mro = merge(whole, infos, first.mro[1:])
        whole.metaclass_type = first.metaclass_type
        whole.declared_metaclass = first.declared_metaclass
        whole.fallback_to_any = any(info.fallback_to_any for info in infos)
        add_fields(whole, answer.extra)
        return whole

    def lift(self, file: str, kind: Type, own: dict[TypeInfo, Type] | None = None) -> Type:
        """Replaces classes of models by the records that the file sees; `own` tells what some
        classes stand for."""
        if isinstance(kind, TypeAliasType) and kind.is_recursive:
            return kind
        proper = get_proper_type(kind)
        if isinstance(proper, Instance):
            if own and proper.type in own:
                return own[proper.type]
            model = self.model_of(proper.type.fullname)
            if model is not None:
                return self.records(file, model) or proper
            if proper.args:
                return proper.copy_modified(args=[self.lift(file, one, own) for one in proper.args])
        elif isinstance(proper, UnionType):
            return UnionType.make_union([self.lift(file, one, own) for one in proper.items])
        elif isinstance(proper, TupleType):
            return proper.copy_modified(items=[self.lift(file, one, own) for one in proper.items])
        elif isinstance(proper, TypeType):
            return TypeType.make_normalized(self.lift(file, proper.item, own))
        return kind

    def value(self, file: str, field: FieldType) -> Type:
        """What a field reads as."""
        if field.value == "records":
            records = self.records(file, field.comodel) if field.comodel else None
            return records or self.named("model")
        if field.value == "reference":
            return self.optional([self.named("model")])
        value = self.named(field.value)
        return self.optional([value]) if field.is_optional else value

    def row(self, keys: list[tuple[str, list[str]]]) -> ProperType:
        """A dict with known keys; it stays an ordinary `dict[str, Any]`, which code may change.
        No attribute has such a name as `[key]`."""
        kind = self.generic("builtins.dict", self.named("str"), any_type())
        if isinstance(kind, Instance) and keys:
            kinds: dict[str, Type] = {
                f"[{key}]": UnionType.make_union([self.named(name) for name in names])
                for key, names in keys
            }
            kind.extra_attrs = ExtraAttrs(kinds)
        return kind

    def optional(self, items: list[Type]) -> Type:
        """The types with `False`, the empty value of Odoo."""
        flag = self.named("bool")
        if not isinstance(flag, Instance):
            return any_type()
        return UnionType.make_union([*items, LiteralType(False, flag)])

    def accepted(self, file: str, field: FieldType) -> Type:
        """What a field can be set to."""
        items: list[Type] = []
        for name in field.accepts:
            if name == "any":
                return any_type()
            if name == "records":
                items.append(self.value(file, field))
            elif name == "empty":
                text = self.named("str")
                if isinstance(text, Instance):
                    items.append(LiteralType("", text))
            elif not isinstance(kind := self.named(name), AnyType):
                items.append(kind)
        return UnionType.make_union(items)

    def may_take(self, file: str, field: FieldType, kind: Type) -> bool:
        """Whether a value can suit the field. mypy gives values of a dict a common type such as
        `object`, which tells nothing about each of them."""
        accepted = self.accepted(file, field)
        if is_subtype(kind, accepted):
            return True
        known = [one for one in flatten(accepted) if _is_telling(one)]
        return any(
            is_subtype(one, part)
            for part in flatten(kind)
            if not is_subtype(part, accepted)
            for one in known
        )


def flatten(kind: Type) -> list[ProperType]:
    """The parts of a union, or the type itself."""
    proper = get_proper_type(kind)
    items = proper.items if isinstance(proper, UnionType) else [proper]
    return [get_proper_type(item) for item in items]


def _is_telling(kind: ProperType) -> bool:
    return isinstance(kind, Instance) and kind.type.fullname != "builtins.bool"


def merge(info: TypeInfo, model: list[TypeInfo], own: list[TypeInfo]) -> list[TypeInfo]:
    """The classes in the order of Odoo; those that only Python knows stay before the first class
    of the ORM."""
    known = {one.fullname for one in model}
    rest = [one for one in own if one.fullname not in known]
    at = next((index for index, one in enumerate(model) if one.fullname in BASES), len(model))
    return [info, *model[:at], *rest[:-1], *model[at:], *rest[-1:]]


def add_fields(info: TypeInfo, names: Iterable[str]) -> None:
    """Gives the class fields that no class writes."""
    for name in names:
        if name not in info.names:
            add_variable(info, name, any_type())


def add_variable(info: TypeInfo, name: str, kind: Type | None) -> Var:
    """Declares an attribute."""
    variable = Var(name, kind)
    variable.info = info
    variable._fullname = f"{info.fullname}.{name}"
    variable.is_ready = True
    variable.is_initialized_in_class = True
    info.names[name] = SymbolTableNode(MDEF, variable, plugin_generated=True)
    return variable
