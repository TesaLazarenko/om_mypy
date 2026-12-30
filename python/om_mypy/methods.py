# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Types and checks of expressions with records."""

from __future__ import annotations

from collections.abc import Sequence

from mypy.checker import TypeChecker
from mypy.checkmember import analyze_member_access
from mypy.erasetype import remove_instance_last_known_values
from mypy.errorcodes import ATTR_DEFINED, ErrorCode
from mypy.messages import format_type
from mypy.nodes import (
    ARG_NAMED_OPT,
    ARG_POS,
    ARG_STAR2,
    CallExpr,
    Context,
    Expression,
    IndexExpr,
    LambdaExpr,
    ListExpr,
    MemberExpr,
    NameExpr,
    RefExpr,
    StrExpr,
    SuperExpr,
    TupleExpr,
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

from om_mypy._native import Checked, Core, FieldType
from om_mypy.classes import CODES, own_classes
from om_mypy.nodes import Span, span_of
from om_mypy.types import BASES, Types, any_type, flatten

DATE = "datetime.date"
DEFAULT_DICT = "collections.defaultdict"
STARTS = ("builtins.bool", "builtins.int")
LEARNED = ("builtins.list", "builtins.set")
# Parameters without a type that are values of fields.
VALUES = frozenset(Core.names("values"))


class Place:
    """A file that is being checked."""

    def __init__(self, types: Types, api: CheckerPluginInterface) -> None:
        assert isinstance(api, TypeChecker)
        self.types = types
        self.api = api
        self.file = api.tree.fullname
        self.module = types.viewer(self.file)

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

    def find(self, span: Span) -> Expression | None:
        """The expression at a place."""
        return self.types.tree(self.api.tree).find(span)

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


def container(types: Types, ctx: FunctionContext) -> Type:
    """An empty container of anything where mypy would ask for an annotation. What a `defaultdict`
    makes is known: `defaultdict(lambda: self.env["res.partner"])` holds partners."""
    made = get_proper_type(ctx.default_return_type)
    if types.is_strict or not isinstance(made, Instance):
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
    they share, and nothing could be done with it. Values of records are `Any`."""
    if known := _read_value(types, ctx):
        return known
    parts = flatten(ctx.default_return_type)
    others = [one for one in parts if not _is_object(one) and not isinstance(one, AnyType)]
    if len(others) < len(parts) and (kind := _kept(types, ctx, others)):
        return kind
    return _without_object(ctx.default_return_type, 2)


def _read_value(types: Types, ctx: MethodContext) -> Type | None:
    """What `row["name"]` gives in a row of `read`."""
    row = get_proper_type(ctx.type)
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if not isinstance(row, Instance) or not row.extra_attrs or not isinstance(key, StrExpr):
        return None
    place = Place(types, ctx.api)
    context = ctx.context
    base = context.base if isinstance(context, IndexExpr) else key
    is_written, may_be_written = types.core.is_key_written(
        place.api.path, key.value, base.line, base.column
    )
    if is_written:
        return None
    kinds = row.extra_attrs.attrs
    if found := kinds.get(f"[{key.value}]"):
        return found
    if isinstance(context, IndexExpr) and not may_be_written:
        names = ", ".join(name.strip("[]") for name in kinds)
        place.fail("odoo-field", f'"{key.value}" is not among the fields read: {names}', key)
    return None


def _kept(types: Types, ctx: MethodContext, others: list[ProperType]) -> Type | None:
    """The type of what `values["name"]` gives when the function itself has put it there; one of
    the others when the key may be missing."""
    context = ctx.context
    owner = context.base if isinstance(context, IndexExpr) else None
    if isinstance(context, CallExpr) and isinstance(context.callee, MemberExpr):
        owner = context.callee.expr
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if not isinstance(owner, NameExpr) or not isinstance(key, StrExpr):
        return None
    place = Place(types, ctx.api)
    is_sure, spans = types.core.kept(place.api.path, key.value, owner.line, owner.column)
    values = [place.find(span) for span in spans]
    kinds = [place.kind(value) if value else None for value in values]
    plain = [one for one in kinds if isinstance(one, Instance) and not one.args]
    if not plain or len(plain) != len(kinds) or len({one.type for one in plain}) != 1:
        return None
    if _is_object(plain[0]):
        return None
    kind = plain[0].copy_modified(last_known_value=None)
    if is_sure:
        return kind
    # `get("name", "")` of a dict with `Any` gives `Any`, without the type of the default.
    for default in ctx.arg_types[1] if len(ctx.arg_types) > 1 else []:
        others = [*others, *flatten(remove_instance_last_known_values(default))]
    return UnionType.make_union([kind, *(one for one in others if not is_same_type(one, kind))])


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
    _check_id(Place(types, ctx.api), _first(ctx.args), is_sure=True)
    return ctx.default_return_type


def _check_id(place: Place, first: Expression | None, *, is_sure: bool) -> None:
    """Checks the XML id that a call gets first."""
    if not isinstance(first, StrExpr) or not place.module:
        return
    where = place.module, place.api.path
    error = place.types.core.reference_error(where, first.value, is_sure)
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
        error = types.model_error(place.module, name, place.api.path) if place.module else None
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
    if name == "id" and (at.line, at.column, name) in types.tree(place.api.tree).new_ids:
        return any_type()  # Before a record is saved its id is a `NewId`.
    model = types.model_of(receiver.type.fullname)
    symbol = receiver.type.get(name)
    if name == "_name":
        return types.named("str")
    if model is None:
        return default
    if name == "display_name" and types.field(place.module, model, name) is None:
        return types.named("str")  # Odoo 17 and 18 add it to all models but abstract ones.
    if symbol is None:
        return _missing(place, model, name, ctx)
    own = own_classes(receiver.type, name, place.receiver(receiver))
    node = symbol.node
    is_open = isinstance(node, Var) and isinstance(get_proper_type(node.type), AnyType)
    module = place.module or types.viewer(receiver.type.module_name)
    field = types.field(module, model, name)
    if not is_open and owner not in BASES and not (field and ctx.is_lvalue):
        return types.lift(place.file, default, own)
    if field is None:
        return default if ctx.is_lvalue else place.receiver(default)
    spot = (at.line, at.column, name)
    if field.keys is not None and place.module and spot in types.tree(place.api.tree).texts:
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
    if field.comodel and place.module and at.column >= 0:
        _check_assigned(place, place.module, field, (at.line, at.column, name))
    spot = (at.line, at.column, name)
    is_text = field.value in ("int", "float") and spot in place.types.tree(place.api.tree).texts
    if is_text and place.types.core.is_set_to_number(place.api.path, spot):
        return UnionType.make_union([accepted, place.types.named("str")])
    return accepted


def _check_assigned(
    place: Place, module: str, field: FieldType, spot: tuple[int, int, str]
) -> None:
    """Checks the records in `record.name = value`."""
    found = place.types.core.check_assigned((module, place.api.path), field, spot)
    if found is None:
        return
    span, checked = found
    is_asking = checked.values or checked.ids
    value = place.find(span) if is_asking else None
    if value:
        with place.api.msg.filter_errors():
            place.api.expr_checker.accept(value)  # mypy reads the target before the value.
    _answer(place, module, checked)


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
    field = types.field(module, model, target.name)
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


def signature(types: Types, name: str, taken: str, ctx: MethodSigContext) -> FunctionLike:
    """Types of parameters that Odoo leaves out."""
    default = ctx.default_signature
    if not default.arg_types or not ctx.args or not ctx.args[0]:
        return default
    if taken == "load":
        # `load=False` or `load=None` gives ids alone, although Odoo 19 and 20 want a text.
        kinds = [
            any_type() if name == "load" else kind
            for name, kind in zip(default.arg_names, default.arg_types, strict=True)
        ]
        return default.copy_modified(arg_types=kinds)
    first = _taken(Place(types, ctx.api), name, taken, ctx)
    if first is None:
        return default
    return default.copy_modified(arg_types=[first, *default.arg_types[1:]])


def _taken(place: Place, name: str, taken: str, ctx: MethodSigContext) -> Type | None:
    """The type of the first parameter; none when it stays as Odoo writes it."""
    types, default = place.types, ctx.default_signature
    first = get_proper_type(default.arg_types[0])
    if taken == "values" and isinstance(first, AnyType):
        if default.arg_names[0] not in VALUES:
            return None
        return UnionType.make_union([types.named(one) for one in Core.values_for(name)])
    if taken == "values":
        if name != "create" or default.arg_kinds[0] != ARG_POS:
            return None
        values = types.generic("builtins.dict", types.named("str"), any_type())
        return UnionType.make_union([first, values])
    if taken == "ids":
        # Nothing gives no records.
        return UnionType.make_union([types.optional([first]), types.named("none")])
    if taken == "terms":
        # A list of terms in a variable is a `list[tuple[…]]`, which a list of unions refuses.
        return UnionType.make_union([first, types.generic("typing.Sequence", any_type())])
    written = ctx.args[0][0]
    if not isinstance(written, LambdaExpr) or written.arg_kinds[:1] != [ARG_POS]:
        return None
    # Any truth value will do, and further parameters only keep values of the loop around.
    kinds = [place.receiver(ctx.type)]
    kinds += [any_type()] * (len(written.arg_kinds) - 1)
    return CallableType(
        kinds,
        written.arg_kinds,
        written.arg_names,
        any_type(),
        place.api.named_type("builtins.function"),
    )


def result(types: Types, name: str, given: str, checks: str, ctx: MethodContext) -> Type:
    """What a method of records gives; checks the names that it gets."""
    place = Place(types, ctx.api)
    receiver = get_proper_type(place.receiver(ctx.type))
    model = types.model_of_type(receiver)
    default = ctx.default_return_type
    if model and place.module and checks == "item":
        _check_item(place, place.module, model, ctx)
    elif model and place.module and checks:
        _check_call(place, place.module, model, name, ctx)
    if given in ("groups", "rows", "values"):
        made = _made(place, model, (name, given), receiver, ctx) if model else None
        if made:
            return made
        given = ""
    is_flag = given == "true" and get_proper_type(default) == types.named("bool")
    if not given or not (is_flag or _is_loose(types, default)):
        own = own_classes(receiver.type, name, receiver) if isinstance(receiver, Instance) else {}
        return types.lift(place.file, default, own)
    if given == "records":
        return receiver
    if given == "item":
        return _indexed(place, model, receiver, ctx)
    if given == "true" and _must_stay_true(place):
        return LiteralType(True, place.api.named_type("builtins.bool"))
    return types.named(given)


def _made(
    place: Place, model: str, method: tuple[str, str], receiver: ProperType, ctx: MethodContext
) -> Type | None:
    """What a method makes of the fields that a call names."""
    name, given = method
    if given == "values":
        return _mapped(place, model, name, receiver, ctx)
    if given == "groups":
        return _groups(place, model, receiver, ctx)
    if not _gives_rows(place.types, ctx.default_return_type):
        return None
    return place.types.generic("builtins.list", _row(place, model, ctx))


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


def super_result(types: Types, name: str, given: str, checks: str, ctx: FunctionContext) -> Type:
    """What `super().create(values)` gives."""
    call = ctx.context
    callee = call.callee if isinstance(call, CallExpr) else None
    if not isinstance(callee, SuperExpr) or not callee.info:
        return ctx.default_return_type
    if types.model_of(callee.info.fullname) is None:
        return ctx.default_return_type
    records = Instance(callee.info, [])
    return result(types, name, given, checks, MethodContext(records, *ctx))


def _is_loose(types: Types, kind: Type) -> bool:
    proper = get_proper_type(kind)
    if isinstance(proper, Instance):
        name = proper.type.fullname
        return name in BASES or types.model_of(name) is not None
    return isinstance(proper, AnyType)


def _indexed(place: Place, model: str | None, receiver: Type, ctx: MethodContext) -> Type:
    key = ctx.args[0][0] if ctx.args and ctx.args[0] else None
    if isinstance(key, StrExpr):
        field = place.types.field(place.module, model, key.value) if model else None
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
    load = _load(loads[0]) if loads else "names"
    return types.row(types.core.row(place.module, model, names, load=load))


def _load(load: Expression) -> str:
    if isinstance(load, StrExpr):
        return "names" if load.value == "_classic_read" else "ids"
    is_empty = isinstance(load, NameExpr) and load.name in ("False", "None")
    return "ids" if is_empty else "unclear"


def _passed(ctx: MethodContext, name: str) -> list[Expression]:
    """The expressions for a parameter."""
    if name in ctx.callee_arg_names:
        return ctx.args[ctx.callee_arg_names.index(name)]
    return []


def _check_call(place: Place, module: str, model: str, name: str, ctx: MethodContext) -> None:
    """Checks the names of fields and the values that a call passes."""
    if not any(ctx.args):
        return
    given = [
        (parameter, [span_of(one) for one in values])
        for parameter, values in zip(ctx.callee_arg_names, ctx.args, strict=True)
    ]
    checked = place.types.core.check_call((module, place.api.path), model, name, given)
    method = name if name in ("filtered_domain", "new") else "search"
    _answer(place, module, checked, (model, method))


def _check_item(place: Place, module: str, model: str, ctx: MethodContext) -> None:
    """Checks `record["name"]` and `record["name"] = value`."""
    key = ctx.args[0][0]
    base = place.kind(ctx.context.base) if isinstance(ctx.context, IndexExpr) else None
    # `values["lines"]["name"]`: of the types that the dict holds, only one is of records.
    if not isinstance(key, StrExpr) or isinstance(base, UnionType):
        return
    core = place.types.core
    if len(ctx.args) > 1:
        where = module, place.api.path
        checked = core.check_item(where, model, key.value, span_of(ctx.args[1][0]))
        if checked:
            _answer(place, module, checked)
            return
    error = core.field_error(module, model, key.value, place.api.path)
    if error:
        place.fail("odoo-field", error, key)


def _answer(
    place: Place, module: str, checked: Checked, call: tuple[str, str] = ("", "search")
) -> None:
    """Shows the mistakes that the core has found, and tells it the types that it asks about."""
    core = place.types.core
    for code, message, span in checked.findings:
        place.fail(code, message, _context(span))
    for span, model, name, field in checked.values:
        value = place.find(span)
        if value:
            _check_value(place, module, (model, name, field), value, makes_new=call[1] == "new")
    for owner, span, wanted, code in checked.ids:
        records = place.find(owner)
        kind = place.kind(records) if records else None
        found = place.types.model_of_type(kind) if kind else None
        error = core.ids_error(module, wanted, found) if found and found != wanted else None
        if error:
            place.fail(code, error, _context(span))
    for span, path, operator in checked.compared:
        value = place.find(span)
        kind = place.kind(value) if value else None
        if kind:
            where = module, *call
            error = core.compared_error(where, (path, operator), place.types.names(kind))
            if error:
                place.fail("odoo-domain", error, _context(span))


def _check_value(
    place: Place,
    module: str,
    target: tuple[str, str, FieldType],
    value: Expression,
    *,
    makes_new: bool,
) -> None:
    """Checks whether the type of a value suits the field."""
    model, name, field = target
    kind = place.kind(value)
    if makes_new and field.kind == "many2one" and field.comodel and _is_dict(kind):
        # `new({"partner_id": {"name": "x"}})`: the record it leads to is a new one too.
        where = module, place.api.path
        checked = place.types.core.check_values(where, field.comodel, span_of(value))
        _answer(place, module, checked, (field.comodel, "new"))
        return
    if kind is None or isinstance(kind, Overloaded):
        return  # `cls.uid`: a property with a setter read from the class.
    if not place.types.may_take(place.file, field, kind):
        text = format_type(kind, place.api.options)
        message = f'Field "{name}" of Odoo model "{model}" is {field.kind} and does not take {text}'
        place.fail("odoo-value", message, value)


def _context(span: Span) -> Context:
    place = Context(span[0], span[1])
    place.end_line, place.end_column = span[2:]
    return place


def _is_dict(kind: ProperType | None) -> bool:
    return isinstance(kind, Instance) and kind.type.fullname == "builtins.dict"
