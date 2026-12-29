# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Types and checks of expressions with records."""

from __future__ import annotations

import re
from collections.abc import Iterable, Iterator, Sequence

from mypy.checker import TypeChecker
from mypy.checkmember import analyze_member_access
from mypy.errorcodes import ATTR_DEFINED, ErrorCode
from mypy.messages import format_type
from mypy.nodes import (
    ARG_NAMED_OPT,
    ARG_POS,
    ARG_STAR2,
    CallExpr,
    ConditionalExpr,
    Context,
    DictExpr,
    Expression,
    IndexExpr,
    IntExpr,
    LambdaExpr,
    ListComprehension,
    ListExpr,
    MemberExpr,
    NameExpr,
    OpExpr,
    RefExpr,
    StarExpr,
    StrExpr,
    SuperExpr,
    TupleExpr,
    UnaryExpr,
    Var,
)
from mypy.plugin import (
    AttributeContext,
    CheckerPluginInterface,
    FunctionContext,
    FunctionSigContext,
    MethodContext,
    MethodSigContext,
)
from mypy.subtypes import is_same_type, is_subtype
from mypy.types import (
    AnyType,
    CallableType,
    FunctionLike,
    Instance,
    LiteralType,
    NoneType,
    Overloaded,
    ProperType,
    TupleType,
    Type,
    TypeAliasType,
    TypeType,
    UninhabitedType,
    UnionType,
    get_proper_type,
)
from mypy.typevars import fill_typevars

from om_mypy._native import FieldType
from om_mypy.classes import CODES, own_classes
from om_mypy.types import BASES, Types, any_type, flatten

DATE = "datetime.date"
DEFAULT_DICT = "collections.defaultdict"
STARTS = ("builtins.bool", "builtins.int")
LEARNED = ("builtins.list", "builtins.set")
VALUES = frozenset({"copy", "copy_data", "create", "new", "update", "write"})
DOMAINS = frozenset(
    {
        "_read_group",
        "_search",
        "filtered_domain",
        "read_group",
        "search",
        "search_count",
        "search_fetch",
        "search_read",
    }
)
# Methods that get an XML id, and how the name of the model of its record begins.
ID_METHODS = {
    "_for_xml_id": "ir.actions.",
    "has_group": "res.groups",
    "has_groups": "res.groups",
    "user_has_groups": "res.groups",
}
ID_OPERATORS = ("=", "!=", "in", "not in", "child_of", "parent_of")
LIST_OPERATORS = ("=", "!=", "in", "not in")
X2MANY = ("one2many", "many2many")
# Methods that group records, and their parameters with columns.
GROUPS = frozenset(
    {
        "_read_group",
        "_read_grouping_sets",
        "formatted_read_group",
        "formatted_read_grouping_sets",
        "read_group",
    }
)
COLUMNS = ("groupby", "grouping_sets", "aggregates", "fields")
# A column of the old `read_group`: `amount`, `amount:sum`, `total:sum(amount)`.
OLD_COLUMN = re.compile(r"(\w+)(?::\w+(?:\((\w+)\))?)?")
LAMBDAS = frozenset({"filtered", "grouped", "mapped", "sorted"})
SIGNATURES = LAMBDAS | DOMAINS | VALUES | {"browse", "read"}
# Where calls take a list of fields.
FIELD_LISTS = {"read": 0, "fetch": 0, "search_read": 1, "search_fetch": 1}


class Place:
    """A file that is being checked."""

    def __init__(self, types: Types, api: CheckerPluginInterface) -> None:
        assert isinstance(api, TypeChecker)
        self.types = types
        self.api = api
        self.file = api.tree.fullname
        self.module = types.viewer(self.file)
        self.written = types.written(api.tree)
        self.makes_new = False  # Whether the values are for `new`.

    def fail(self, code: str, message: str, place: Context) -> None:
        """Reports once: for `x in y` mypy reads `x` again with one more watcher of errors, and
        takes any message for a sign that `in` does not work, although it has shown it already.

        A message that mypy has dropped is not shown yet: it reads `return f(x)` twice, and keeps
        what it has found first only when the second time finds something too.
        """
        if not self._is_shown(CODES[code], message, place.line):
            self.api.fail(message, place, code=CODES[code])

    def _is_shown(self, code: ErrorCode, message: str, line: int) -> bool:
        """Whether the message is among the errors of the file or of a watcher, or is ignored."""
        errors = self.api.errors
        if code.code in errors.used_ignored_lines[errors.file][line]:
            return True
        shown = [*errors.error_info_map.get(errors.file, [])]
        for watcher in errors.get_watchers():
            if watcher._filtered is None and watcher._filter and watcher.has_new_errors():
                return True  # It keeps no messages, and one more tells it nothing.
            shown += watcher._filtered or []
        return any(one.line == line and one.message == message for one in shown)

    def kind(self, expression: Expression) -> ProperType | None:
        """The type that mypy has already found."""
        found = self.api.lookup_type_or_none(expression)
        return get_proper_type(found) if found else None

    def text(self, expression: Expression) -> str | None:
        """The text when it is written or is a constant."""
        if isinstance(expression, StrExpr):
            return expression.value
        kind = self.kind(expression)
        if isinstance(kind, Instance) and kind.last_known_value:
            kind = kind.last_known_value
        if isinstance(kind, LiteralType) and isinstance(kind.value, str):
            return kind.value
        return None

    def texts(self, expression: Expression) -> list[tuple[str, Expression]]:
        """The written texts of a list."""
        items = expression.items if isinstance(expression, (ListExpr, TupleExpr)) else [expression]
        return [(item.value, item) for item in items if isinstance(item, StrExpr)]

    def receiver(self, kind: Type) -> Type:
        return self.types.lift(self.file, kind)


def environment_records(types: Types, model: str, ctx: AttributeContext) -> Type:
    """`env.user`, `env.company`."""
    place = Place(types, ctx.api)
    return types.records(place.file, model) or ctx.default_attr_type


def declared(types: Types, kind: str, ctx: AttributeContext) -> Type:
    """An attribute of Odoo's own class that holds something else than it is annotated with."""
    return ctx.default_attr_type if ctx.is_lvalue else types.named(kind)


def sql(types: Types, ctx: FunctionContext) -> Type:
    """`SQL(", ")`: mypy takes the first overload of Odoo 20, which has fewer methods."""
    made = types.info("odoo.tools.sql.LiteralSQL")
    return Instance(made, []) if made else ctx.default_return_type


def route(ctx: FunctionSigContext) -> FunctionLike:
    """`route("/shop", website=True)`: modules read arguments of their own."""
    default = ctx.default_signature
    if not default.unpack_kwargs:
        return default
    kinds = [*default.arg_types[:-1], any_type()]
    return default.copy_modified(arg_types=kinds, unpack_kwargs=False)


def field_call(types: Types, ctx: FunctionSigContext) -> FunctionLike:
    """`fields.Char(default=lambda self: …)`: `self` is a record of the model that has the field."""
    default = ctx.default_signature
    place = Place(types, ctx.api)
    owner = place.api.scope.active_class()
    call = ctx.context
    if owner is None or types.model_of(owner.fullname) is None or not isinstance(call, CallExpr):
        return default
    names, kinds = list(default.arg_names), list(default.arg_types)
    signs = list(default.arg_kinds)
    for at, (value, name) in enumerate(zip(call.args, call.arg_names, strict=True)):
        if not isinstance(value, LambdaExpr) or value.arg_kinds != [ARG_POS]:
            continue
        taken = default.copy_modified(
            arg_types=[fill_typevars(owner)],
            arg_kinds=[ARG_POS],
            arg_names=[None],
            ret_type=any_type(),
            type_guard=None,
            type_is=None,
            is_ellipsis_args=False,
            implicit=False,
            variables=[],
            fallback=place.api.named_type("builtins.function"),
        )
        if name in names or (name is None and at < len(names)):
            kinds[names.index(name) if name else at] = taken
        elif name and signs and signs[-1] == ARG_STAR2:
            names.insert(-1, name)
            kinds.insert(-1, taken)
            signs.insert(-1, ARG_NAMED_OPT)
    return default.copy_modified(arg_names=names, arg_types=kinds, arg_kinds=signs)


def container(ctx: FunctionContext) -> Type:
    """An empty container of anything where mypy would ask for an annotation. What a `defaultdict`
    makes is known: `defaultdict(lambda: self.env["res.partner"])` holds partners."""
    made = get_proper_type(ctx.default_return_type)
    if not isinstance(made, Instance):
        return ctx.default_return_type
    opened = made.copy_modified(args=[_of_anything(one) for one in made.args])
    if opened == made:
        return ctx.default_return_type
    if made.type.fullname != DEFAULT_DICT:
        return opened
    factory = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    value = get_proper_type(made.args[1])
    # mypy itself learns the keys of `defaultdict(list)` from what the function does next.
    is_learned = isinstance(value, Instance) and value.type.fullname in LEARNED
    is_unknown = isinstance(value, Instance) and opened.args[1] != value
    if isinstance(factory, RefExpr) and is_learned and is_unknown:
        return made
    is_zero = isinstance(factory, RefExpr) and factory.fullname in STARTS
    return _with_open_start(opened) if isinstance(factory, LambdaExpr) or is_zero else opened


def _of_anything(kind: Type) -> Type:
    if isinstance(kind, TypeAliasType):
        return kind  # Its author wrote it; it may also have itself among its parts.
    if isinstance(kind, UninhabitedType):
        return any_type()
    if isinstance(kind, Instance):
        return kind.copy_modified(args=[_of_anything(one) for one in kind.args])
    return kind


def _with_open_start(kind: Type) -> Type:
    """The values that `lambda: 0`, `lambda: False` and `lambda: [None, None]` begin with tell
    nothing about the next ones: sums of any numbers, records."""
    if isinstance(kind, NoneType):
        return any_type()
    if not isinstance(kind, Instance):
        return kind
    if kind.type.fullname in STARTS:
        return any_type()
    return kind.copy_modified(args=[*kind.args[:-1], *map(_with_open_start, kind.args[-1:])])


def class_of(ctx: FunctionContext) -> Type:
    """`type(env[name])`: a name that code computes may stand for any model, so the class is as open
    as the records are."""
    arguments = [get_proper_type(kind) for formal in ctx.arg_types for kind in formal]
    match arguments:
        case [Instance() as records] if records.type.fullname in BASES:
            return any_type()
    return ctx.default_return_type


def environment_item(types: Types, ctx: MethodContext) -> Type:
    """`env["res.partner"]`."""
    return _item(types, ctx) or ctx.default_return_type


def reference(types: Types, ctx: MethodContext) -> Type:
    """`env.ref("base.main_partner")`."""
    place = Place(types, ctx.api)
    is_sure = _is_sure(ctx.args, ctx.callee_arg_names)
    first = _first(ctx.args)
    id = first.value if isinstance(first, StrExpr) else None
    model, is_there = (id and types.core.record_model(place.module or "", id)) or ("", False)
    records = types.records(place.file, model) if model else None
    if records is None:
        return any_type()
    return records if is_sure or is_there else UnionType.make_union([records, types.named("none")])


def checked_reference(types: Types, ctx: MethodSigContext) -> FunctionLike:
    """Checks the XML id before mypy tries the overloads: it takes a message of one of them for a
    sign that the overload does not fit."""
    _check_id(
        Place(types, ctx.api),
        _first(ctx.args),
        "",
        is_sure=_is_sure(ctx.args, ctx.default_signature.arg_names),
    )
    return ctx.default_signature


def _is_sure(args: list[list[Expression]], names: Sequence[str | None]) -> bool:
    """Whether a call of `ref` raises when there is no record."""
    flags = args[names.index("raise_if_not_found")] if "raise_if_not_found" in names else []
    return all(isinstance(one, NameExpr) and one.name == "True" for one in flags)


def _first(args: list[list[Expression]]) -> Expression | None:
    return args[0][0] if args and args[0] else None


def mixed(types: Types, ctx: MethodContext) -> Type:
    """What a collection of different things gives: for mypy it holds `object`, the only type that
    they share, and nothing could be done with it."""
    if known := _read_value(types, ctx):
        return known
    is_mixed = any(_is_object(one) for one in flatten(ctx.default_return_type))
    if is_mixed and (kind := _kept(types, ctx)):
        return kind
    return _without_object(ctx.default_return_type, 2)


def _read_value(types: Types, ctx: MethodContext) -> Type | None:
    """What `row["name"]` gives in a row of `read`."""
    row = get_proper_type(ctx.type)
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if not isinstance(row, Instance) or not row.extra_attrs or not isinstance(key, StrExpr):
        return None
    place = Place(types, ctx.api)
    if place.written.is_key_written(key.value):
        return None
    kinds = row.extra_attrs.attrs
    if found := kinds.get(f"[{key.value}]"):
        return found
    context = ctx.context
    if isinstance(context, IndexExpr) and not place.written.may_get_keys(context.base):
        names = ", ".join(name.strip("[]") for name in kinds)
        place.fail("odoo-field", f'"{key.value}" is not among the fields read: {names}', key)
    return None


def _kept(types: Types, ctx: MethodContext) -> Type | None:
    """The type of what `values["name"]` gives when the function itself has put it there."""
    context = ctx.context
    owner = context.base if isinstance(context, IndexExpr) else None
    if isinstance(context, CallExpr) and isinstance(context.callee, MemberExpr):
        owner = context.callee.expr
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if not isinstance(owner, NameExpr) or not isinstance(key, StrExpr):
        return None
    place = Place(types, ctx.api)
    kinds = [place.kind(value) for value in place.written.values(owner, key.value) or []]
    plain = [one for one in kinds if isinstance(one, Instance) and not one.args]
    if not plain or len(plain) != len(kinds) or len({one.type for one in plain}) != 1:
        return None
    return None if _is_object(plain[0]) else plain[0].copy_modified(last_known_value=None)


def _is_object(kind: ProperType) -> bool:
    return isinstance(kind, Instance) and kind.type.fullname == "builtins.object"


def _without_object(typ: Type, depth: int) -> Type:
    proper = get_proper_type(typ)
    if isinstance(proper, Instance):
        if _is_object(proper):
            return any_type()
        is_view = proper.type.fullname.startswith(("_collections_abc.", "typing."))
        if is_view and depth:
            args = [_without_object(one, depth - 1) for one in proper.args]
            return proper.copy_modified(args=args)
    if isinstance(proper, UnionType):
        return UnionType.make_union([_without_object(one, depth) for one in proper.items])
    if isinstance(proper, TupleType) and depth < 2:
        return proper.copy_modified(items=[_without_object(one, 0) for one in proper.items])
    return typ


def reference_id(types: Types, ctx: MethodContext) -> Type:
    """`self.ref("base.main_partner")` of tests gives the number of the record."""
    _check_id(Place(types, ctx.api), _first(ctx.args), "", is_sure=True)
    return ctx.default_return_type


def _check_id(place: Place, first: Expression | None, wanted: str, *, is_sure: bool) -> None:
    """Checks the XML id that a call gets first; `wanted` begins the name of its model. A call that
    is not sure of the record may name one of a module that is not among the dependencies."""
    if not isinstance(first, StrExpr) or not place.module:
        return
    text = first.value
    if not is_sure and not place.types.core.depends_on(place.module, text.partition(".")[0]):
        return
    for id in text.split(",") if wanted == "res.groups" else [text]:
        clean = id.strip().removeprefix("!")
        error = place.types.core.record_error(place.module, clean, wanted, place.api.path)
        if error:
            place.fail(error[0], error[1], first)


def converted(ctx: MethodContext) -> Type:
    """`fields.Date.to_date("2026-01-31")`: only an empty value converts to nothing. When the type
    does not tell whether the value is empty, neither does the result."""
    default = get_proper_type(ctx.default_return_type)
    if not isinstance(default, UnionType) or not ctx.args or not ctx.args[0]:
        return ctx.default_return_type
    value, kinds = ctx.args[0][0], flatten(ctx.arg_types[0][0])
    if any(_may_be_empty(kind) for kind in kinds) or (
        isinstance(value, StrExpr) and not value.value
    ):
        return ctx.default_return_type
    found: list[Type] = [one for one in flatten(default) if isinstance(one, Instance)]
    is_date = all(isinstance(one, Instance) and one.type.has_base(DATE) for one in kinds)
    if not is_date and not isinstance(value, StrExpr):
        found.append(any_type())
    return UnionType.make_union(found)


def _may_be_empty(kind: ProperType) -> bool:
    """Whether the type names an empty value: `None`, `False` or any `bool`."""
    if isinstance(kind, LiteralType):
        return not kind.value
    is_flag = isinstance(kind, Instance) and kind.type.fullname == "builtins.bool"
    return is_flag or isinstance(kind, NoneType)


def command(_: MethodContext) -> Type:
    """`Command.create({…})`. Lists of commands mix them with tuples: `(4, record.id)`."""
    return any_type()


def registry_item(types: Types, ctx: MethodContext) -> Type:
    """`env.registry["res.partner"]`. The class of a model whose name code computes is as open as
    its records."""
    records = _item(types, ctx)
    return any_type() if records is None else TypeType.make_normalized(records)


def _item(types: Types, ctx: MethodContext) -> Type | None:
    if not ctx.args or not ctx.args[0]:
        return None
    place = Place(types, ctx.api)
    key = ctx.args[0][0]
    if isinstance(key, MemberExpr) and key.name == "_name":
        owner = place.kind(key.expr)
        return place.receiver(owner) if owner and types.model_of_type(owner) else None
    names = _literals(place, key, ctx.arg_types[0][0])
    if not names:
        return None
    found: list[Type] = []
    for name in names:
        error = types.core.model_error(place.module, name, place.api.path) if place.module else None
        if error:
            place.fail(error[0], error[1], ctx.context)
        found.append(types.records(place.file, name) or any_type())
    return UnionType.make_union(found)


def _literals(place: Place, expression: Expression, kind: Type) -> list[str]:
    text = place.text(expression)
    if text is not None:
        return [text]
    proper = get_proper_type(kind)
    items = proper.items if isinstance(proper, UnionType) else [proper]
    values = [get_proper_type(item) for item in items]
    texts = [one.value for one in values if isinstance(one, LiteralType)]
    known = [text for text in texts if isinstance(text, str)]
    return known if len(known) == len(items) else []


def other_attribute(types: Types, ctx: AttributeContext) -> Type:
    """Records kept in an attribute of a class that is not a model."""
    if ctx.is_lvalue:
        return ctx.default_attr_type
    return types.lift(Place(types, ctx.api).file, ctx.default_attr_type)


def other_result(types: Types, ctx: MethodContext) -> Type:
    """Records that a method of a class that is not a model gives."""
    return types.lift(Place(types, ctx.api).file, ctx.default_return_type)


def attribute(types: Types, owner: str, name: str, ctx: AttributeContext) -> Type:
    """A field, or a name that the class of the records lacks."""
    place = Place(types, ctx.api)
    receiver = get_proper_type(ctx.type)
    default = ctx.default_attr_type
    if not isinstance(receiver, Instance):
        return default
    at = ctx.context
    if name == "id" and types.core.is_new_id(place.api.path, (at.line, at.column, name)):
        return any_type()  # Before a record is saved its id is a `NewId`.
    model = types.model_of(receiver.type.fullname)
    symbol = receiver.type.get(name)
    if name == "_name":
        return types.named("str")
    if model is None:
        return default
    if name == "display_name" and types.core.field(place.module, model, name) is None:
        return types.named("str")  # Odoo 17 and 18 add it to all models but abstract ones.
    if symbol is None:
        return _missing(place, model, name, ctx)
    own = own_classes(receiver.type, name, place.receiver(receiver))
    node = symbol.node
    is_open = isinstance(node, Var) and isinstance(get_proper_type(node.type), AnyType)
    module = place.module or types.viewer(receiver.type.module_name)
    field = types.core.field(module, model, name)
    if not is_open and owner not in BASES and not (field and ctx.is_lvalue):
        return types.lift(place.file, default, own)
    if field is None:
        return default if ctx.is_lvalue else place.receiver(default)
    if field.keys is not None and place.module and ctx.context.column >= 0:
        spot = (ctx.context.line, ctx.context.column, name)
        for error in types.core.key_errors(place.module, model, place.api.path, spot):
            place.fail("odoo-value", error, ctx.context)
    if not ctx.is_lvalue:
        return types.value(place.file, field)
    taken = _assignable(place, field, name, ctx.context)
    if is_open or not isinstance(get_proper_type(taken), AnyType):
        return taken
    return default  # Only the annotation tells what a field of any data holds.


def _assignable(place: Place, field: FieldType, name: str, at: Context) -> Type:
    """What an assignment to a field takes; Odoo converts texts such as `"5"` to numbers."""
    accepted = place.types.accepted(place.file, field)
    value = place.written.value(at) if isinstance(at, Expression) else None
    if value and field.comodel and place.module:
        with place.api.msg.filter_errors():
            place.api.expr_checker.accept(value)  # mypy reads the target before the value.
        if field.kind in X2MANY:
            _check_commands(place, field.comodel, value, value.line)
        else:
            _check_ids(place, field.comodel, value)
    is_number = field.value in ("int", "float") and at.column >= 0
    if is_number and place.types.core.is_set_to_number(place.api.path, (at.line, at.column, name)):
        return UnionType.make_union([accepted, place.types.named("str")])
    return accepted


def assigned(types: Types, ctx: AttributeContext) -> Type:
    """`record.name = value` when the class of the records lacks the name."""
    receiver, target = get_proper_type(ctx.type), ctx.context
    default = get_proper_type(ctx.default_attr_type)
    if not isinstance(receiver, Instance) or not isinstance(target, MemberExpr):
        return default
    model = types.model_of(receiver.type.fullname)
    if model is None or not isinstance(default, CallableType):
        return default
    place = Place(types, ctx.api)
    module = place.module or types.viewer(receiver.type.module_name)
    field = types.core.field(module, model, target.name)
    if field:
        kind = _assignable(place, field, target.name, target)
        return default.copy_modified(arg_types=[*default.arg_types[:-1], kind])
    error = types.core.attribute_error(place.module, model, target.name, place.api.path)
    if error and place.module:
        place.api.fail(error, target, code=ATTR_DEFINED)
    return default


def _missing(place: Place, model: str, name: str, ctx: AttributeContext) -> Type:
    types = place.types
    records = types.records(place.file, model)
    if records and records.type.get(name):
        return analyze_member_access(
            name,
            records,
            ctx.context,
            is_lvalue=False,
            is_super=False,
            is_operator=False,
            original_type=records,
            chk=place.api,
        )
    error = types.core.attribute_error(place.module, model, name, place.api.path)
    if error and place.module:
        place.api.fail(error, ctx.context, code=ATTR_DEFINED)
    return any_type()


def environment_signature(types: Types, ctx: MethodSigContext) -> FunctionLike:
    """`env[record.res_model]`: a field with the name of a model reads as `str` or `False`."""
    default = ctx.default_signature
    if not default.arg_types:
        return default
    text = types.optional([types.named("str")])
    wide = UnionType.make_union([default.arg_types[0], text])
    return default.copy_modified(arg_types=[wide, *default.arg_types[1:]])


def signature(types: Types, name: str, ctx: MethodSigContext) -> FunctionLike:
    """Types of parameters that Odoo leaves out."""
    default = ctx.default_signature
    if not default.arg_types or not ctx.args or not ctx.args[0]:
        return default
    first = get_proper_type(default.arg_types[0])
    place = Place(types, ctx.api)
    if name in VALUES and isinstance(first, AnyType):
        return _with_values(place, name, default)
    if name == "create":
        if default.arg_kinds[0] != ARG_POS:
            return default
        values = types.generic("builtins.dict", types.named("str"), any_type())
        wide = UnionType.make_union([first, values])
        return default.copy_modified(arg_types=[wide, *default.arg_types[1:]])
    if name == "read":
        # `load=False` or `load=None` gives ids alone, although Odoo 19 and 20 want a text.
        kinds = [
            any_type() if name == "load" else kind
            for name, kind in zip(default.arg_names, default.arg_types, strict=True)
        ]
        return default.copy_modified(arg_types=kinds)
    if name == "browse":
        # Nothing gives no records.
        ids = UnionType.make_union([types.optional([first]), types.named("none")])
        return default.copy_modified(arg_types=[ids, *default.arg_types[1:]])
    if name in DOMAINS:
        # A list of terms in a variable is a `list[tuple[…]]`, which a list of unions refuses.
        terms = types.generic("typing.Sequence", any_type())
        wide = UnionType.make_union([first, terms])
        return default.copy_modified(arg_types=[wide, *default.arg_types[1:]])
    written = ctx.args[0][0]
    if isinstance(written, LambdaExpr) and written.arg_kinds[:1] == [ARG_POS]:
        # Any truth value will do, and further parameters only keep values of the loop around.
        kinds = [place.receiver(ctx.type)]
        kinds += [any_type()] * (len(written.arg_kinds) - 1)
        function = CallableType(
            kinds,
            written.arg_kinds,
            written.arg_names,
            any_type(),
            place.api.named_type("builtins.function"),
        )
        return default.copy_modified(arg_types=[function, *default.arg_types[1:]])
    return default


def _with_values(place: Place, name: str, default: CallableType) -> CallableType:
    """`write(vals)`: modules leave the type of the values out."""
    if default.arg_names[0] not in ("vals", "values", "vals_list", "default"):
        return default
    types = place.types
    values = types.generic("typing.Mapping", types.named("str"), any_type())
    kinds: list[Type] = [values]
    if name == "create":
        kinds.append(types.generic("typing.Iterable", values))
    elif name not in ("write", "update"):
        kinds = [types.optional(kinds), types.named("none")]
    return default.copy_modified(arg_types=[UnionType.make_union(kinds), *default.arg_types[1:]])


def result(types: Types, name: str, ctx: MethodContext) -> Type:
    """What a method of records gives; checks the names that it gets."""
    place = Place(types, ctx.api)
    receiver = get_proper_type(place.receiver(ctx.type))
    model = types.model_of_type(receiver)
    default = ctx.default_return_type
    if model and place.module:
        _check_call(place, model, name, ctx)
    if name in ("mapped", "grouped") and model:
        return _mapped(place, model, name, receiver, ctx)
    if name == "_read_group" and model:
        return _groups(place, model, receiver, ctx)
    if name in ("read", "search_read") and model and _gives_rows(types, default):
        return types.generic("builtins.list", _row(place, model, ctx))
    known = types.core.result_of(name)
    is_flag = known == "true" and get_proper_type(default) == types.named("bool")
    if not known or not (is_flag or _is_loose(types, default)):
        own = own_classes(receiver.type, name, receiver) if isinstance(receiver, Instance) else {}
        return types.lift(place.file, default, own)
    if known == "records":
        return receiver
    if known == "item":
        return _indexed(place, model, receiver, ctx)
    if known == "true" and _must_stay_true(place):
        return LiteralType(True, place.api.named_type("builtins.bool"))
    return types.named(known)


def _must_stay_true(place: Place) -> bool:
    """Whether the function around may return `True` and no other `bool`: then what `write` gives
    stays `True` in a variable too."""
    function = place.api.scope.current_function()
    signature = function.type if function else None
    if not isinstance(signature, CallableType):
        return False
    bool_type = place.api.named_type("builtins.bool")
    wanted = signature.ret_type
    return is_subtype(LiteralType(True, bool_type), wanted) and not is_subtype(bool_type, wanted)


def super_result(types: Types, name: str, ctx: FunctionContext) -> Type:
    """What `super().create(values)` gives."""
    call = ctx.context
    callee = call.callee if isinstance(call, CallExpr) else None
    if not isinstance(callee, SuperExpr) or not callee.info:
        return ctx.default_return_type
    if types.model_of(callee.info.fullname) is None:
        return ctx.default_return_type
    records = Instance(callee.info, [])
    return result(types, name, MethodContext(records, *ctx))


def _is_loose(types: Types, kind: Type) -> bool:
    proper = get_proper_type(kind)
    if isinstance(proper, Instance):
        name = proper.type.fullname
        return name in BASES or types.model_of(name) is not None
    return isinstance(proper, AnyType)


def _indexed(place: Place, model: str | None, receiver: Type, ctx: MethodContext) -> Type:
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if isinstance(key, StrExpr):
        field = place.types.core.field(place.module, model, key.value) if model else None
        return place.types.value(place.file, field) if field else any_type()
    kind = get_proper_type(ctx.arg_types[0][0]) if key else None
    is_number = isinstance(kind, Instance) and kind.type.fullname in (
        "builtins.int",
        "builtins.slice",
    )
    return receiver if is_number else any_type()


def _mapped(place: Place, model: str, name: str, receiver: ProperType, ctx: MethodContext) -> Type:
    types = place.types
    if not ctx.args or not ctx.args[0]:
        return types.lift(place.file, ctx.default_return_type)
    argument = ctx.args[0][0]
    kind = get_proper_type(ctx.arg_types[0][0])
    value: Type = any_type()
    if isinstance(argument, StrExpr):
        if argument.value:
            field, _ = types.core.path(place.module, model, argument.value)
            value = types.value(place.file, field) if field else any_type()
        else:
            value = receiver
    elif isinstance(kind, FunctionLike) and isinstance(kind.items[0], CallableType):
        value = types.lift(place.file, kind.items[0].ret_type)
    proper = get_proper_type(value)
    if name == "grouped":
        return types.generic("builtins.dict", value, receiver)
    if isinstance(proper, AnyType) or types.model_of_type(proper):
        return value
    return types.generic("builtins.list", value)


def _groups(place: Place, model: str, receiver: ProperType, ctx: MethodContext) -> Type:
    types = place.types
    default = types.lift(place.file, ctx.default_return_type)
    columns: list[str] = []
    for name in ("groupby", "aggregates"):
        for expression in _passed(ctx, name):
            if not isinstance(expression, (ListExpr, TupleExpr)):
                return default
            texts = place.texts(expression)
            if len(texts) != len(expression.items):
                return default
            columns.extend(text for text, _ in texts)
    items: list[Type] = []
    answer = types.core.group(place.module, model, columns)
    for kind, field, _ in answer:
        if kind == "self":
            items.append(receiver)
        elif kind in ("value", "records"):
            items.append(types.value(place.file, field) if field else any_type())
        else:
            items.append(types.named(kind))
    fallback = types.generic("builtins.tuple", any_type())
    if not items or not isinstance(fallback, Instance):
        return default
    return types.generic("builtins.list", TupleType(items, fallback))


def _gives_rows(types: Types, kind: Type) -> bool:
    """Whether a method is declared to give a list of any dicts, or not declared."""
    proper = get_proper_type(kind)
    if isinstance(proper, AnyType):
        return True
    rows = types.generic("builtins.list", types.row([]))
    return is_same_type(proper, rows)


def _row(place: Place, model: str, ctx: MethodContext) -> Type:
    """A row with the fields that a call lists."""
    types = place.types
    given = _passed(ctx, "fields")
    names = [text for one in given for text, _ in place.texts(one)]
    is_whole = all(
        isinstance(one, (ListExpr, TupleExpr)) and len(place.texts(one)) == len(one.items)
        for one in given
    )
    if not names or not is_whole:
        return types.row([])
    calls = zip(ctx.callee_arg_names, ctx.arg_names, ctx.args, strict=True)
    loads = [
        value
        for formal, called, values in calls
        for name, value in zip(called, values, strict=True)
        if "load" in (formal, name)
    ]
    load = _plain(loads[0]) if loads else "_classic_read"
    return types.row(types.core.row(place.module, model, names, load=_load(load)))


def _load(load: object) -> str:
    if load is ...:
        return "unclear"
    return "names" if load == "_classic_read" else "ids"


def _passed(ctx: MethodContext, name: str) -> list[Expression]:
    """The expressions for a parameter."""
    if name in ctx.callee_arg_names:
        return ctx.args[ctx.callee_arg_names.index(name)]
    return []


def _check_call(place: Place, model: str, name: str, ctx: MethodContext) -> None:
    """Checks the names of fields that a call passes as texts."""
    first = ctx.args[0] if ctx.args else []
    place.makes_new = name == "new"
    for expression in first if name in VALUES else []:
        check_values(place, model, expression, expression.line)
        for key, value in place.written.given_items(expression, expression.line):
            if isinstance(key, StrExpr) and place.types.core.field(place.module, model, key.value):
                _check_value(place, model, key, value)
    if name in ID_METHODS:
        _check_id(place, _first(ctx.args), ID_METHODS[name], is_sure=True)
    if name in ("__getitem__", "__setitem__"):
        _check_item(place, model, ctx)
    if name in GROUPS:
        _check_columns(place, model, ctx)
    for expression in first if name in DOMAINS or name in GROUPS else []:
        _check_domain(place, model, name, expression)
    _check_paths(place, model, name, ctx)


def _check_item(place: Place, model: str, ctx: MethodContext) -> None:
    """Checks `record["name"]` and `record["name"] = value`."""
    key = ctx.args[0][0]
    base = place.kind(ctx.context.base) if isinstance(ctx.context, IndexExpr) else None
    # `values["lines"]["name"]`: of the types that the dict holds, only one is of records.
    if not isinstance(key, StrExpr) or isinstance(base, UnionType):
        return
    if len(ctx.args) > 1:
        _check_value(place, model, key, ctx.args[1][0])
        return
    error = place.types.core.field_error(place.module, model, key.value, place.api.path)
    if error:
        place.fail("odoo-field", error, key)


def _check_paths(place: Place, model: str, name: str, ctx: MethodContext) -> None:
    """Checks orders and lists of fields."""
    first = ctx.args[0] if ctx.args else []
    orders: list[Expression] = []
    paths: list[Expression] = []
    if name == "sorted":
        orders = first
    elif name in LAMBDAS:
        paths = first
    elif name in DOMAINS and not name.endswith("read_group"):
        orders = _passed(ctx, "order")
    if name in FIELD_LISTS:
        paths = ctx.args[FIELD_LISTS[name]] if FIELD_LISTS[name] < len(ctx.args) else []
    for expression in orders:
        _check_order(place, model, expression)
    for expression in paths:
        for text, item in place.texts(expression):
            if text:
                _check_path(place, model, text, item)


def _check_order(place: Place, model: str, expression: Expression) -> None:
    """Checks the fields of `"date desc, id"`."""
    for term in expression.value.split(",") if isinstance(expression, StrExpr) else []:
        words = term.split()
        if words:
            _check_path(place, model, words[0].split(":")[0], expression)


def _check_path(place: Place, model: str, path: str, expression: Context) -> None:
    _, error = place.types.core.path(place.module, model, path)
    core, file = place.types.core, place.api.path
    if error and not any(core.is_asked(file, name) for name in path.split(".")):
        place.fail("odoo-field", error, expression)


def _check_columns(place: Place, model: str, ctx: MethodContext) -> None:
    """Checks the fields that groups and aggregates name."""
    for name in COLUMNS:
        waiting = [*_passed(ctx, name)]
        while waiting:
            expression = waiting.pop()
            if isinstance(expression, (ListExpr, TupleExpr)):
                waiting += expression.items
            if not isinstance(expression, StrExpr):
                continue
            column = expression.value
            if name == "fields":
                match = OLD_COLUMN.fullmatch(column)
                column = (match[2] or match[1]) if match else "id"
            _check_column(place, model, column, expression)
    for expression in _passed(ctx, "order"):
        for term in expression.value.split(",") if isinstance(expression, StrExpr) else []:
            if words := term.split():
                _check_column(place, model, words[0], expression)


def _check_column(place: Place, model: str, column: str, expression: Context) -> None:
    [(_, _, error)] = place.types.core.group(place.module, model, [column])
    if error and not place.types.core.is_asked(place.api.path, column):
        place.fail(error[0], error[1], expression)


def _check_domain(place: Place, model: str, method: str, expression: Expression) -> None:
    core = place.types.core
    for path, term, item in _terms(place, expression, expression.line):
        if isinstance(path, StrExpr) and core.is_asked(place.api.path, path.value):
            continue
        for message in core.check_domain(place.module, model, method, [term]):
            place.fail("odoo-domain", message, item)
        parts = item.args if isinstance(item, CallExpr) else getattr(item, "items", [])
        if isinstance(path, StrExpr) and len(parts) == 3:
            _check_compared(place, model, path.value, parts[1], parts[2])
            _check_kinds(place, (place.module, model, method), (path.value, parts[1]), parts[2])


def _check_compared(
    place: Place, model: str, path: str, operator: Expression, value: Expression
) -> None:
    """Checks the ids in `("partner_id", "=", record.id)`."""
    if not isinstance(operator, StrExpr) or operator.value not in ID_OPERATORS:
        return
    before, _, last = path.rpartition(".")
    wanted: str | None = model
    if name := before if last == "id" else path:
        field, _ = place.types.core.path(place.module, model, name)
        wanted = field.comodel if field else None
    if wanted:
        _check_ids(place, wanted, value, "odoo-domain")


def _check_kinds(
    place: Place, where: tuple[str, str, str], term: tuple[str, Expression], value: Expression
) -> None:
    """Checks the type of the value in `("size", "=", value)`; the core reads literals itself."""
    path, operator = term
    if not isinstance(operator, StrExpr):
        return
    if isinstance(value, (ListExpr, TupleExpr)) and operator.value in LIST_OPERATORS:
        for item in value.items:
            if not isinstance(item, (ListExpr, StarExpr, TupleExpr)):
                _check_kinds(place, where, (path, StrExpr("=")), item)
        return
    kind = place.kind(value) if _plain(value) is ... else None
    if kind is None or place.written.is_reassigned(value):
        return
    error = place.types.core.compared_error(where, (path, operator.value), place.types.names(kind))
    if error:
        place.fail("odoo-domain", error, value)


def _terms(
    place: Place, domain: Expression, line: int
) -> Iterator[tuple[Expression | None, object, Expression]]:
    """The first items of the terms, their values and themselves."""
    for part, seen in place.written.parts(domain, line):
        items = part.items if isinstance(part, (ListExpr, TupleExpr)) else []
        if isinstance(part, ListComprehension):
            items = [part.generator.left_expr]
        for item in items:
            if isinstance(item, StarExpr):
                yield from _terms(place, item.expr, seen)
            elif isinstance(item, (TupleExpr, ListExpr)):
                yield (item.items[0] if item.items else None), _plain(item), item
        if isinstance(part, UnaryExpr):
            yield from _terms(place, part.expr, seen)
        if not isinstance(part, CallExpr) or not isinstance(part.callee, RefExpr):
            continue
        name = part.callee.fullname.rpartition(".")[2]
        if isinstance(part.callee, MemberExpr):
            name = part.callee.name
        if name == "Domain" and len(part.args) == 3:
            yield part.args[0], tuple(map(_plain, part.args)), part
        elif name == "Domain" and len(part.args) == 1:
            yield from _terms(place, part.args[0], seen)
        elif name in ("AND", "OR") and part.args and isinstance(part.args[0], ListExpr):
            for one in part.args[0].items:
                yield from _terms(place, one, seen)


def _plain(expression: Expression) -> object:
    """The value of a literal; the ellipsis stands for what only running code knows."""
    if isinstance(expression, (StrExpr, IntExpr)):
        return expression.value
    if isinstance(expression, TupleExpr):
        return tuple(_plain(item) for item in expression.items)
    if isinstance(expression, ListExpr):
        return [_plain(item) for item in expression.items]
    if isinstance(expression, NameExpr) and expression.name in ("True", "False", "None"):
        return {"True": True, "False": False, "None": None}[expression.name]
    if isinstance(expression, UnaryExpr) and isinstance(expression.expr, IntExpr):
        return -expression.expr.value
    return ...


def check_values(place: Place, model: str, expression: Expression, line: int) -> None:
    """Checks the names and the values in `{"name": value}` and in lists of such dicts, as they
    are at a line."""
    removed = place.written.removed(expression)
    _check_items(place, model, place.written.items(expression, line), removed)
    for part, seen in place.written.parts(expression, line):
        if isinstance(part, ListExpr):
            for item in part.items:
                check_values(place, model, item, seen)
        elif isinstance(part, ListComprehension):
            check_values(place, model, part.generator.left_expr, seen)
        elif isinstance(part, DictExpr):
            _check_items(place, model, part.items, removed)


def _check_items(
    place: Place,
    model: str,
    items: Iterable[tuple[Expression | None, Expression]],
    removed: set[str],
) -> None:
    """Checks the keys and values of a dict, except for the keys that the code takes out."""
    for key, value in items:
        if isinstance(key, StrExpr) and key.value not in removed:
            _check_value(place, model, key, value)


def _check_value(place: Place, model: str, key: StrExpr, value: Expression) -> None:
    types = place.types
    field = types.core.field(place.module, model, key.value)
    if field is None:
        error = types.core.field_error(place.module, model, key.value, place.api.path)
        if error:
            place.fail("odoo-field", error, key)
        return
    if field.keys is not None and isinstance(value, StrExpr):
        error = types.core.key_error(place.module, model, key.value, value.value)
        if error:
            place.fail("odoo-value", error, value)
    if field.kind in X2MANY and field.comodel:
        _check_commands(place, field.comodel, value, value.line)
    elif field.comodel:
        _check_ids(place, field.comodel, value)
    kind = place.kind(value)
    if place.makes_new and field.kind == "many2one" and field.comodel and _is_dict(kind):
        # `new({"partner_id": {"name": "x"}})`: the record it leads to is a new one too.
        check_values(place, field.comodel, value, value.line)
        return
    if isinstance(kind, Overloaded):
        return  # `cls.uid`: a property with a setter read from the class.
    if isinstance(value, StrExpr) and field.value in ("int", "float") and _is_number(value.value):
        return  # Odoo converts the text.
    if kind and not types.may_take(place.file, field, kind):
        _refuse(place, model, key.value, field, kind, value)


def _is_dict(kind: ProperType | None) -> bool:
    return isinstance(kind, Instance) and kind.type.fullname == "builtins.dict"


def _is_number(text: str) -> bool:
    try:
        float(text)
    except ValueError:
        return False
    return True


def _refuse(
    place: Place, model: str, name: str, field: FieldType, kind: Type, value: Expression
) -> None:
    text = format_type(kind, place.api.options)
    message = f'Field "{name}" of Odoo model "{model}" is {field.kind} and does not take {text}'
    place.fail("odoo-value", message, value)


def _check_commands(place: Place, model: str, value: Expression, line: int) -> None:
    """Checks the values inside of `(0, 0, {…})` and `Command.create({…})`."""
    for part, seen in place.written.parts(value, line):
        items = part.items if isinstance(part, (ListExpr, TupleExpr)) else []
        if isinstance(part, ListComprehension):
            items = [part.generator.left_expr]
        for item in items:
            _check_command(place, model, item, seen)


def _check_command(place: Place, model: str, item: Expression, line: int) -> None:
    """Checks one command, or all that `*commands` puts into the list."""
    if isinstance(item, StarExpr):
        _check_commands(place, model, item.expr, line)
    elif isinstance(item, TupleExpr):
        for one in item.items[1:]:
            _check_ids(place, model, one)
        if len(item.items) == 3:
            check_values(place, model, item.items[2], line)
    elif isinstance(item, CallExpr) and isinstance(item.callee, MemberExpr):
        owner = item.callee.expr
        if isinstance(owner, RefExpr) and owner.fullname.endswith(".Command"):
            for argument in item.args:
                _check_ids(place, model, argument)
            for argument in item.args[-1:]:
                check_values(place, model, argument, line)


def _check_ids(place: Place, model: str, value: Expression, code: str = "odoo-value") -> None:
    """Checks that `record.id` and `records.ids` are of the model that is wanted."""
    for owner, item in _owners(place, value):
        if error := place.types.core.ids_error(place.module, model, owner):
            place.fail(code, error, item)


def _owners(place: Place, value: Expression) -> Iterator[tuple[str, Expression]]:
    """The models whose ids an expression gives."""
    parts: list[Expression] = []
    if isinstance(value, (ListExpr, TupleExpr)):
        parts = value.items
    elif isinstance(value, ListComprehension):
        parts = [value.generator.left_expr]
    elif isinstance(value, StarExpr):
        parts = [value.expr]
    elif isinstance(value, ConditionalExpr):
        parts = [value.if_expr, value.else_expr]
    elif isinstance(value, OpExpr) and value.op in ("or", "+", "and"):
        parts = [value.right] if value.op == "and" else [value.left, value.right]
    for part in parts:
        yield from _owners(place, part)
    if isinstance(value, MemberExpr) and value.name in ("id", "ids"):
        kind = place.kind(value.expr)
        model = place.types.model_of_type(kind) if kind else None
        if model:
            yield model, value
