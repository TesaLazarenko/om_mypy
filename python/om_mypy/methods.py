# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Types and checks of expressions with records."""

from __future__ import annotations

from collections.abc import Iterator
from operator import is_ as is_same

from mypy.checker import TypeChecker
from mypy.checkmember import analyze_member_access
from mypy.errorcodes import ATTR_DEFINED
from mypy.messages import format_type
from mypy.nodes import (
    ARG_POS,
    CallExpr,
    Context,
    DictExpr,
    Expression,
    IntExpr,
    LambdaExpr,
    ListComprehension,
    ListExpr,
    MemberExpr,
    NameExpr,
    RefExpr,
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
from mypy.types import (
    AnyType,
    CallableType,
    FunctionLike,
    Instance,
    LiteralType,
    ProperType,
    TupleType,
    Type,
    TypeType,
    UnionType,
    get_proper_type,
)

from om_mypy._native import FieldType
from om_mypy.classes import CODES
from om_mypy.types import BASES, Types, any_type, flatten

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
LAMBDAS = frozenset({"filtered", "grouped", "mapped", "sorted"})
SIGNATURES = LAMBDAS | DOMAINS | {"create", "browse"}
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

    def fail(self, code: str, message: str, place: Context) -> None:
        """Reports once: for `x in y` mypy reads `x` again and takes any message, although it has
        shown it already, for a sign that `in` does not work."""
        watchers = [*self.api.errors.get_watchers()][::-1]
        key = (self.file, place.line, place.column, message)
        before = self.types.reported.setdefault(key, watchers)
        if len(before) < len(watchers) and all(map(is_same, before, watchers)):
            return
        self.types.reported[key] = watchers
        self.api.fail(message, place, code=CODES[code])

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


def environment_item(types: Types, ctx: MethodContext) -> Type:
    """`env["res.partner"]`."""
    return _item(types, ctx) or ctx.default_return_type


def any_result(ctx: MethodContext) -> Type:
    """`env.ref("base.main_partner")`: only files of data tell the model."""
    return any_type()


def converted(ctx: MethodContext) -> Type:
    """`fields.Date.to_date("2026-01-31")`: only an empty value converts to nothing."""
    default = get_proper_type(ctx.default_return_type)
    if not isinstance(default, UnionType) or not ctx.args or not ctx.args[0]:
        return ctx.default_return_type
    value, kind = ctx.args[0][0], get_proper_type(ctx.arg_types[0][0])
    is_date = isinstance(kind, Instance) and kind.type.has_base("datetime.date")
    if not is_date and not (isinstance(value, StrExpr) and value.value):
        return ctx.default_return_type
    return UnionType.make_union([one for one in flatten(default) if isinstance(one, Instance)])


def registry_item(types: Types, ctx: MethodContext) -> Type:
    """`env.registry["res.partner"]`."""
    records = get_proper_type(_item(types, ctx))
    return TypeType(records) if isinstance(records, Instance) else ctx.default_return_type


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
    model = types.model_of(receiver.type.fullname)
    symbol = receiver.type.get(name)
    if model is None:
        return default
    if symbol is None:
        return _missing(place, model, name, ctx)
    if name == "_name":
        return types.named("str")
    node = symbol.node
    is_open = isinstance(node, Var) and isinstance(get_proper_type(node.type), AnyType)
    if not is_open and owner not in BASES:
        return place.receiver(default)
    module = place.module or types.viewer(receiver.type.module_name)
    field = types.core.field(module, model, name)
    if field is None:
        return default if ctx.is_lvalue else place.receiver(default)
    if field.keys is not None and place.module and ctx.context.column >= 0:
        spot = (ctx.context.line, ctx.context.column, name)
        for error in types.core.key_errors(place.module, model, place.api.path, spot):
            place.fail("odoo-value", error, ctx.context)
    if not ctx.is_lvalue:
        return types.value(place.file, field)
    return _assignable(place, field, name, ctx.context)


def _assignable(place: Place, field: FieldType, name: str, at: Context) -> Type:
    """What an assignment to a field takes; Odoo converts texts such as `"5"` to numbers."""
    accepted = place.types.accepted(place.file, field)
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
    if name == "create":
        if isinstance(first, AnyType) or default.arg_kinds[0] != ARG_POS:
            return default
        values = types.generic("builtins.dict", types.named("str"), any_type())
        wide = UnionType.make_union([first, values])
        return default.copy_modified(arg_types=[wide, *default.arg_types[1:]])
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
        kinds: list[Type] = [place.receiver(ctx.type)]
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
    known = types.core.result_of(name)
    is_flag = known == "true" and get_proper_type(default) == types.named("bool")
    if not known or not (is_flag or _is_loose(types, default)):
        return types.lift(place.file, default)
    if known == "records":
        return receiver
    if known == "item":
        return _indexed(place, model, receiver, ctx)
    return types.named(known)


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
    columns: list[tuple[str, Expression]] = []
    for name in ("groupby", "aggregates"):
        for expression in _passed(ctx, name):
            if not isinstance(expression, (ListExpr, TupleExpr)):
                return default
            texts = place.texts(expression)
            if len(texts) != len(expression.items):
                return default
            columns.extend(texts)
    items: list[Type] = []
    answer = types.core.group(place.module, model, [text for text, _ in columns])
    for (kind, field, error), (_, expression) in zip(answer, columns, strict=True):
        if error and place.module:
            place.fail("odoo-field", error, expression)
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


def _passed(ctx: MethodContext, name: str) -> list[Expression]:
    """The expressions for a parameter."""
    if name in ctx.callee_arg_names:
        return ctx.args[ctx.callee_arg_names.index(name)]
    return []


def _check_call(place: Place, model: str, name: str, ctx: MethodContext) -> None:
    """Checks the names of fields that a call passes as texts."""
    first = ctx.args[0] if ctx.args else []
    for expression in first if name in VALUES else []:
        check_values(place, model, expression)
    for expression in first if name in DOMAINS else []:
        _check_domain(place, model, name, expression)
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
    if error and not place.types.core.is_asked(place.api.path, path):
        place.fail("odoo-field", error, expression)


def _check_domain(place: Place, model: str, method: str, expression: Expression) -> None:
    if not isinstance(expression, ListExpr):
        return
    for item in expression.items:
        if not isinstance(item, (TupleExpr, ListExpr)):
            continue
        path = item.items[0] if item.items else None
        core = place.types.core
        if isinstance(path, StrExpr) and core.is_asked(place.api.path, path.value):
            continue
        for message in core.check_domain(place.module, model, method, [_plain(item)]):
            place.fail("odoo-domain", message, item)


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


def check_values(place: Place, model: str, expression: Expression) -> None:
    """Checks the names and the values in `{"name": value}` and in lists of such dicts."""
    if isinstance(expression, ListExpr):
        for item in expression.items:
            check_values(place, model, item)
    elif isinstance(expression, ListComprehension):
        check_values(place, model, expression.generator.left_expr)
    elif isinstance(expression, DictExpr):
        for key, value in expression.items:
            if isinstance(key, StrExpr):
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
    if field.kind in ("one2many", "many2many") and field.comodel:
        for values in _commands(value):
            check_values(place, field.comodel, values)
    kind = place.kind(value)
    if isinstance(value, StrExpr) and field.value in ("int", "float") and _is_number(value.value):
        return  # Odoo converts the text.
    if kind and not types.may_take(place.file, field, kind):
        _refuse(place, model, key.value, field, kind, value)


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


def _commands(value: Expression) -> Iterator[Expression]:
    """The values inside of `(0, 0, {…})` and `Command.create({…})`."""
    for item in value.items if isinstance(value, (ListExpr, TupleExpr)) else []:
        if isinstance(item, TupleExpr) and len(item.items) == 3:
            yield item.items[2]
        elif isinstance(item, CallExpr) and isinstance(item.callee, MemberExpr):
            owner = item.callee.expr
            if isinstance(owner, RefExpr) and owner.fullname.endswith(".Command"):
                yield from item.args[-1:]
