# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Classes of models, built the way Odoo builds them."""

from __future__ import annotations

from collections.abc import Iterator
from operator import is_ as is_same

from mypy.errorcodes import ATTR_DEFINED, ErrorCode
from mypy.mro import MroError, calculate_mro
from mypy.mro import merge as merge_bases
from mypy.nodes import (
    ARG_POS,
    ARG_STAR,
    ARG_STAR2,
    GDEF,
    MISSING_FALLBACK,
    Argument,
    AssignmentStmt,
    Block,
    CallExpr,
    CastExpr,
    ClassDef,
    ComparisonExpr,
    ConditionalExpr,
    Context,
    Decorator,
    DictExpr,
    DictionaryComprehension,
    Expression,
    FuncDef,
    ImportFrom,
    IndexExpr,
    ListExpr,
    Lvalue,
    MemberExpr,
    MypyFile,
    NameExpr,
    Node,
    OpExpr,
    RefExpr,
    Statement,
    StrExpr,
    SuperExpr,
    SymbolTableNode,
    TempNode,
    TupleExpr,
    TypeInfo,
    TypeVarExpr,
    UnaryExpr,
    Var,
)
from mypy.plugin import AnalyzeTypeContext, ClassDefContext, SemanticAnalyzerPluginInterface
from mypy.plugins.common import add_method_to_class
from mypy.semanal import SemanticAnalyzer
from mypy.traverser import NameAndMemberCollector
from mypy.typeanal import TypeAnalyser
from mypy.types import (
    AnyType,
    CallableType,
    Instance,
    LiteralType,
    NoneType,
    Type,
    TypeList,
    UnboundType,
    UnionType,
)

from om_mypy.types import BASES, Types, add_fields, add_variable, any_type, merge
from om_mypy.written import assigned, replace, statements

# A method of texts that nobody calls by its name.

CODES = {
    name: ErrorCode(name, description, "Odoo")
    for name, description in {
        "odoo-model": "Name of a model that does not exist",
        "odoo-depends": "Model of a module that is not among the dependencies",
        "odoo-field": "Name of a field that does not exist",
        "odoo-method": "Name of a method that does not exist",
        "odoo-domain": "Term of a domain that cannot work",
        "odoo-value": "Value that a field does not take",
        "odoo-xmlid": "XML id of a record that no file of data creates",
        "odoo-data": "File of data that Odoo cannot load",
    }.items()
}

# Names that the plugin adds to modules of Odoo to write types with them.
VARIABLE = "_OmMypyMethod"
CALLABLE = "_OmMypyCallable"
ITERATOR = "_OmMypyIterator"
SELF = "_OmMypySelf"

# The priority that mypy gives to an ordinary `from … import …`.
PRI_HIGH = 5

# Where a class keeps the names of its methods that return `Self`.
METADATA = "om_mypy"

# Functions of Odoo that return a decorator and do not say so.
RETURN_DECORATORS = frozenset({"ondelete", "route", "standalone", "tagged", "users"})

# The modules of Odoo with the class of controllers.
HTTP = ("odoo.http", "odoo.http.routing_map")

# Attributes of every model that a model may compute in a property: Odoo only reads them.
COMPUTED = ("_order", "_rec_names_search", "_table_query")


def set_bases(types: Types, ctx: ClassDefContext) -> None:
    """Puts the classes that Odoo puts under this one into its MRO."""
    info = ctx.cls.info
    _name_self(ctx.cls)
    answer = types.core.bases(info.fullname)
    if answer is None:
        return
    _add_field_classes(types, ctx.api)
    found = [_info(ctx.api, name) for name in answer.classes if name != info.fullname]
    infos = [one for one in found if one]
    if len(infos) != len(found) and not ctx.api.final_iteration:
        ctx.api.defer()
        return
    info.mro = merge(info, infos, info.mro[1:])
    info.fallback_to_any = any(one.fallback_to_any for one in info.mro)
    types.use(ctx.api.cur_mod_id, info.mro)


def base_frozendict(ctx: ClassDefContext) -> None:
    """`frozendict` of Odoo 20 is a function in the form of a class: it gives a mapping proxy."""
    info = ctx.cls.info
    if ctx.cls.base_type_exprs:
        return
    proxy = _info(ctx.api, "types.MappingProxyType")
    if proxy is None:
        ctx.api.defer()
        return
    info.bases = [Instance(proxy, list(info.defn.type_vars))]
    info.mro = []
    calculate_mro(info)


def _name_self(cls: ClassDef) -> None:
    """Writes the class in place of `Self`. mypy asks plugins nothing about the methods of a type
    variable, so a method with `-> Self` would get no checks; `own_classes` turns the class back
    into the records that the method is called on."""
    methods = set()
    for function in functions(cls):
        kind = function.type
        if isinstance(kind, CallableType):
            named = kind.copy_modified(
                arg_types=[_without_self(one, cls.info) for one in kind.arg_types],
                ret_type=_without_self(kind.ret_type, cls.info),
            )
            if named.ret_type is not kind.ret_type:
                methods.add(function.name)
            function.type = function.unanalyzed_type = named
    if methods:
        cls.info.metadata[METADATA] = {"self": sorted(methods)}


def _without_self(kind: Type, info: TypeInfo) -> Type:
    """The same object when it has no `Self`."""
    if isinstance(kind, UnboundType):
        if kind.name.rpartition(".")[2] == "Self" and not kind.args:
            return Instance(info, [])
        items = [_without_self(one, info) for one in kind.args]
        return kind if all(map(is_same, items, kind.args)) else kind.copy_modified(args=items)
    if isinstance(kind, (TypeList, UnionType)):
        items = [_without_self(one, info) for one in kind.items]
        if all(map(is_same, items, kind.items)):
            return kind
        if isinstance(kind, TypeList):
            return TypeList(items, kind.line, kind.column)
        return UnionType(items, kind.line, kind.column, uses_pep604_syntax=True)
    return kind


def own_classes(info: TypeInfo, name: str, records: Type) -> dict[TypeInfo, Type]:
    """The classes that stand for the records themselves in the result of a method."""
    owners = [one for one in info.mro if name in one.metadata.get(METADATA, {}).get("self", ())]
    return dict.fromkeys(owners, records)


def self_annotation(types: Types, ctx: AnalyzeTypeContext) -> Type:
    """`Self` inside of the methods of a model."""
    assert isinstance(ctx.api, TypeAnalyser) and isinstance(ctx.api.api, SemanticAnalyzer)
    info = ctx.api.api.type
    if info and types.model_of(info.fullname) is not None:
        return Instance(info, [])
    return _analyzed(types, ctx)


def _add_field_classes(types: Types, api: SemanticAnalyzerPluginInterface) -> None:
    """Modules add classes of their own to `odoo.fields` at run time."""
    tree = api.modules.get("odoo.fields")
    for name in types.core.field_classes() if tree else ():
        if tree and name not in tree.names:
            variable = Var(name, any_type())
            variable._fullname = f"odoo.fields.{name}"
            variable.is_ready = True
            tree.names[name] = SymbolTableNode(GDEF, variable, plugin_generated=True)


def _info(api: SemanticAnalyzerPluginInterface, name: str) -> TypeInfo | None:
    found = api.lookup_fully_qualified_or_none(name)
    node = found.node if found else None
    return node if isinstance(node, TypeInfo) and node.mro else None


def set_members(types: Types, ctx: ClassDefContext) -> None:
    """Declares the fields and checks the names that the class writes as texts."""
    info = ctx.cls.info
    if types.model_of(info.fullname) is None:
        return
    _type_members(types, ctx.cls)
    answer = types.core.bases(info.fullname)
    if answer:
        add_fields(info, answer.extra)
    api = ctx.api
    assert isinstance(api, SemanticAnalyzer)
    open_parents(types, api, ctx.cls)
    keep_false(api, ctx.cls)
    open_domains(ctx.cls)
    open_empty(ctx.api, ctx.cls)
    unknown = declare_assigned(ctx.cls)
    if api.errors.file in api.errors.ignored_files:
        return
    module = types.viewer(info.fullname)
    model = types.model_of(info.fullname) or ""
    for target in unknown:
        error = types.core.attribute_error(module, model, target.name, api.errors.file)
        if error:
            api.fail(error, target, serious=True, code=ATTR_DEFINED)
    for finding in types.core.check_class(info.fullname):
        place = Context(finding.line, finding.column)
        api.fail(finding.message, place, serious=True, code=CODES[finding.code])


def _type_members(types: Types, cls: ClassDef) -> None:
    """Lets the hook of attributes tell the types of fields, and gives settings of the model such
    as `_order` the types that Odoo declares."""
    info = cls.info
    base = next((one for one in info.mro if one.fullname in BASES), None)
    fields = set(types.core.class_fields(info.fullname))
    fields |= {name for name in replaceable(cls) if name in info.names}
    typed = set()
    for name, symbol in info.names.items():
        node = symbol.node
        if not isinstance(node, Var) or (node.type is not None and not node.is_inferred):
            continue
        if name in fields or (name.startswith("_") and base and name in base.names):
            declared = base.names[name].node if base and name in base.names else None
            is_known = isinstance(declared, Var) and not declared.is_inferred and name not in fields
            known = declared.type if isinstance(declared, Var) and is_known else None
            if isinstance(known, Instance) and known.type.name == "frozendict":
                known = None  # `_inherits = {…}` is a plain dict that Odoo freezes.
            node.type = known or any_type()
            node.is_inferred = False
            node.is_ready = True
            typed.add(node)
    assignments = (one for one in cls.defs.body if isinstance(one, AssignmentStmt))
    for assignment in assignments:
        for target in assignment.lvalues:
            if isinstance(target, NameExpr) and target.node in typed:
                target.is_inferred_def = False


def replaceable(cls: ClassDef) -> set[str]:
    """Names that a class sets to an empty value or to an object of the database, both of which
    other classes of the model replace with something else."""
    found = set()
    for statement in cls.defs.body:
        if isinstance(statement, AssignmentStmt) and _is_replaceable(statement.rvalue):
            found |= {one.name for one in statement.lvalues if isinstance(one, NameExpr)}
    return found


def _is_replaceable(value: Expression) -> bool:
    if isinstance(value, CallExpr):
        maker = value.callee
        name = maker.name if isinstance(maker, (NameExpr, MemberExpr)) else ""
        return name in ("Constraint", "Index", "UniqueIndex")
    return is_empty(value)


def is_empty(value: Expression) -> bool:
    if isinstance(value, TupleExpr):
        return not value.items
    return isinstance(value, NameExpr) and value.name in ("False", "None")


def declare_assigned(cls: ClassDef) -> list[MemberExpr]:
    """Records take values only for the names that their classes have, so an assignment does not
    declare an attribute as mypy thinks; gives the assignments to other names."""
    slots = _slots(cls)
    for name in slots:
        add_variable(cls.info, name, any_type())
    found = [
        target
        for function in functions(cls)
        for target in _own_targets(function)
        if cls.info.get(target.name) is None and target.name not in slots
    ]
    for target in found:
        if target.name not in cls.info.names:
            add_variable(cls.info, target.name, any_type())
    return found


def _own_targets(function: FuncDef) -> Iterator[MemberExpr]:
    """The attributes of its first argument that a method assigns."""
    if function.is_static or not function.arguments:
        return
    first = function.arguments[0].variable.name
    for assignment in _assignments(function.body):
        yield from _attributes(assignment.lvalues, first)


def functions(cls: ClassDef) -> Iterator[FuncDef]:
    """The methods that a class writes."""
    for statement in cls.defs.body:
        if function := _function(statement):
            yield function


def _function(statement: Statement) -> FuncDef | None:
    function = statement.func if isinstance(statement, Decorator) else statement
    return function if isinstance(function, FuncDef) else None


def open_parents(types: Types, api: SemanticAnalyzer, cls: ClassDef) -> None:
    """Allows `super().x()` after `hasattr(super(), "x")`, and any name of `super()` in a module
    with a dependency that is not here: reads as `Any` what no parent has."""
    module = types.core.module_of(cls.info.module_name) or ""
    optional = types.core.optional_parents(module, api.errors.file)
    if optional is not None and not optional:
        return
    parents = cls.info.mro[1:]

    def opened(node: Node) -> Node:
        if not isinstance(node, SuperExpr) or any(node.name in one.names for one in parents):
            return node
        is_optional = optional is None or node.name in optional
        return TempNode(any_type(), context=node) if is_optional else node

    for function in functions(cls):
        replace(function.body, opened)


def open_domains(cls: ClassDef) -> None:
    """Lets variables hold any terms: `domain = [("name", "=", "x")]` may get `("id", "=", 1)`
    later, but mypy would take the first term for the type of all."""
    for function in functions(cls):
        domains = _domains(function)
        if not domains:
            continue
        names = NameAndMemberCollector()
        function.body.accept(names)
        for name, one in domains.items():
            uses = (use for use in names.name_exprs if use.name == name)
            first = min(uses, key=lambda use: (use.line, use.column))
            if one.lvalues == [first] and one.type is None:
                one.type = one.unanalyzed_type = any_type()


def open_empty(api: SemanticAnalyzerPluginInterface, cls: ClassDef) -> None:
    """Lets `False` stand for a missing value: after `partner = False` a variable may get a record,
    and one with a record may lose it. mypy would take the first value for the type of all."""
    for function in functions(cls):
        found = list(assigned(function.body))
        declared = {one.target.name for one in found if one.is_declared}
        filled = {one.target.name for one in found if one.value is None or not _is_flag(one.value)}
        items = _filled_dicts(function)
        for one in found:
            name, value = one.target.name, one.value
            if value is None or name in declared:
                continue
            if name in filled and _is_false(value):
                one.put(_cast(value, any_type()))
            elif name in items:
                one.put(_open_items(api, value))


def _filled_dicts(function: FuncDef) -> set[str]:
    """The variables with dicts that get something else than flags: `result[key] = record`."""
    return {
        target.base.name
        for statement in _assignments(function.body)
        for target in statement.lvalues
        if isinstance(target, IndexExpr)
        and isinstance(target.base, NameExpr)
        and not _is_flag(statement.rvalue)
    }


def _open_items(api: SemanticAnalyzerPluginInterface, value: Expression) -> Expression:
    """Opens the values of a dict that starts with nothing but flags."""
    if isinstance(value, DictExpr) and all(_is_flag(one) for _, one in value.items):
        value.items = [
            (key, _cast(one, any_type()) if _is_false(one) else one) for key, one in value.items
        ]
    elif isinstance(value, DictionaryComprehension) and _is_false(value.value):
        value.value = _cast(value.value, any_type())
    elif (
        isinstance(value, CallExpr)
        and isinstance(value.callee, MemberExpr)
        and value.callee.name == "fromkeys"
        and _is_false(value.args[-1])
    ):
        return _cast(value, api.named_type("builtins.dict", [any_type(), any_type()]))
    return value


def keep_false(api: SemanticAnalyzerPluginInterface, cls: ClassDef) -> None:
    """Makes `partner if … else False` a record or `False`. mypy would widen `False` to `bool`, and
    `if partner:` would leave `True` there. A variable that had a value before keeps its type."""
    false = LiteralType(False, api.named_type("builtins.bool"))
    for function in functions(cls):
        set_before = set()
        for one in assigned(function.body):
            if one.value:
                _keep(one.value, any_type() if one.target.name in set_before else false)
            set_before.add(one.target.name)
        for statement in _assignments(function.body):
            if isinstance(statement.lvalues[0], (IndexExpr, MemberExpr)):
                _keep(statement.rvalue, false)


def _keep(value: Expression, false: Type) -> None:
    """Gives a type to the `False` that a condition or `or` may end with."""
    if _is_flag(value):
        return
    if isinstance(value, ConditionalExpr):
        value.if_expr, value.else_expr = (
            _cast(one, false) if _is_false(one) else one for one in (value.if_expr, value.else_expr)
        )
        _keep(value.if_expr, false)
        _keep(value.else_expr, false)
    elif isinstance(value, OpExpr) and value.op == "or" and _is_false(value.right):
        value.right = _cast(value.right, false)


def _cast(value: Expression, kind: Type) -> CastExpr:
    cast = CastExpr(value, kind)
    cast.set_line(value)
    return cast


def _is_false(value: Expression) -> bool:
    return isinstance(value, NameExpr) and value.name == "False"


def _is_flag(value: Expression) -> bool:
    """Whether the expression can give nothing but `True` and `False`."""
    if isinstance(value, OpExpr):
        return value.op in ("and", "or") and _is_flag(value.left) and _is_flag(value.right)
    if isinstance(value, ConditionalExpr):
        return _is_flag(value.if_expr) and _is_flag(value.else_expr)
    if isinstance(value, UnaryExpr):
        return value.op == "not"
    is_name = isinstance(value, NameExpr) and value.name in ("True", "False")
    return is_name or isinstance(value, ComparisonExpr)


def _domains(function: FuncDef) -> dict[str, AssignmentStmt]:
    """The variables that ever get a domain, each with its first assignment."""
    parameters = {argument.variable.name for argument in function.arguments}
    assigned: dict[str, AssignmentStmt] = {}
    domains = set()
    for one in _assignments(function.body):
        for target in one.lvalues:
            if not isinstance(target, NameExpr) or target.name in parameters:
                continue
            assigned.setdefault(target.name, one)
            if _is_domain(target.name, one.rvalue):
                domains.add(target.name)
    return {name: one for name, one in assigned.items() if name in domains}


def _is_domain(name: str, value: Expression) -> bool:
    if not isinstance(value, ListExpr):
        return False
    if not value.items:
        return name.endswith("domain")
    return all(map(_is_term, value.items))


def _is_term(item: Expression) -> bool:
    if isinstance(item, TupleExpr):
        return len(item.items) == 3 and isinstance(item.items[1], StrExpr)
    return isinstance(item, StrExpr) and item.value in ("&", "|", "!")


def _slots(cls: ClassDef) -> list[str]:
    """The names in `__slots__` that a class adds."""
    for statement in cls.defs.body:
        if isinstance(statement, AssignmentStmt) and isinstance(statement.lvalues[0], NameExpr):
            value = statement.rvalue
            if statement.lvalues[0].name == "__slots__" and isinstance(
                value, (TupleExpr, ListExpr)
            ):
                return [one.value for one in value.items if isinstance(one, StrExpr)]
    return []


def prepare(types: Types, ctx: ClassDefContext) -> None:
    """Reads a class that is not a model the way that its authors mean it.

    An empty value of the class is a place for values of its subclasses and objects. What class
    methods assign is an attribute, as mypy thinks of `self`: tests of Odoo keep their records in
    `cls.partner = …`.
    """
    _report_unloaded(ctx)
    _join_controllers(types, ctx)
    assert isinstance(ctx.api, SemanticAnalyzer)
    open_parents(types, ctx.api, ctx.cls)
    keep_false(ctx.api, ctx.cls)
    open_domains(ctx.cls)
    open_empty(ctx.api, ctx.cls)
    for statement in ctx.cls.defs.body:
        if isinstance(statement, AssignmentStmt):
            if statement.type is None and is_empty(statement.rvalue):
                statement.type = statement.unanalyzed_type = any_type()
        elif isinstance(statement, Decorator) and statement.func.arguments:
            _prepare_decorated(types, ctx.cls.info, statement)
        elif isinstance(statement, FuncDef) and statement.arg_names[:1] == ["env"]:
            _prepare_sitemap(types, ctx.api, statement)


def _join_controllers(types: Types, ctx: ClassDefContext) -> None:
    """Puts under a controller the classes of other modules that extend the same one: Odoo makes
    one class of them all, with the last loaded first."""
    info = ctx.cls.info
    try:
        own = _written_mro(info)
        extended = {one for one in own[1:] if _is_controller(one)}
        if not extended:
            return
        module = types.core.module_of(info.module_name) or ""
        found = [_info(ctx.api, name) for name in reversed(types.core.controllers(module))]
        orders = [_written_mro(one) for one in found if one and one not in own]
        orders = [one for one in orders if not extended.isdisjoint(one)]
        ends = [one for one in orders if not any(one[0] in other[1:] for other in orders)]
        info.mro = merge_bases([own, *ends, [info, *(one[0] for one in ends)]])
    except MroError:
        return
    info.fallback_to_any = any(one.fallback_to_any for one in info.mro)
    types.use(ctx.api.cur_mod_id, info.mro)


def _written_mro(info: TypeInfo) -> list[TypeInfo]:
    """The MRO without the classes that the plugin adds: Odoo joins the classes as written."""
    bases = [one.type for one in info.bases]
    return [info, *merge_bases([*map(_written_mro, bases), bases])]


def _is_controller(info: TypeInfo) -> bool:
    is_own = info.fullname.startswith("odoo.addons.")
    return is_own and any(one.name == "Controller" for one in info.mro if one.module_name in HTTP)


def _prepare_decorated(types: Types, info: TypeInfo, method: Decorator) -> None:
    """Lets a class method declare attributes as `self` does."""
    names = {one.name for one in method.original_decorators if isinstance(one, NameExpr)}
    if "classmethod" not in names:
        return
    owner = method.func.arguments[0].variable
    owner.is_self = True
    if _sets_environment(method.func, owner.name) and not info.get("env"):
        add_variable(info, "env", types.named("Environment"))


def _prepare_sitemap(types: Types, api: SemanticAnalyzerPluginInterface, function: FuncDef) -> None:
    """`def sitemap_shop(env, rule, qs)` in a controller: `route(sitemap=sitemap_shop)` takes it as
    a function, so it gets no `self`."""
    function.is_static = True
    if function.type is None:
        kinds: list[Type] = [types.named("Environment")]
        kinds += [any_type()] * (len(function.arguments) - 1)
        fallback = api.named_type("builtins.function")
        kind = CallableType(kinds, function.arg_kinds, function.arg_names, any_type(), fallback)
        function.type = function.unanalyzed_type = kind


def _report_unloaded(ctx: ClassDefContext) -> None:
    """Tells why a class that looks like a model is none: Python never runs its file."""
    parts = ctx.cls.info.module_name.split(".")
    bases = [one.fullname for one in ctx.cls.base_type_exprs if isinstance(one, RefExpr)]
    names = [
        statement.rvalue
        for statement in ctx.cls.defs.body
        if isinstance(statement, AssignmentStmt)
        for target in statement.lvalues
        if isinstance(target, NameExpr) and target.name in ("_name", "_inherit")
    ]
    is_model = any(map(is_base, bases)) and names
    is_computed = not all(isinstance(one, (StrExpr, ListExpr, TupleExpr)) for one in names)
    if is_model and not is_computed and "tests" not in parts:
        text = f'Odoo does not load the class "{ctx.cls.name}": the module does not import its file'
        ctx.api.fail(text, ctx.cls, code=CODES["odoo-model"])


def is_base(name: str) -> bool:
    """Whether the name is a class of the ORM for models."""
    return name.startswith(("odoo.models.", "odoo.orm.")) and name.endswith("Model")


def _sets_environment(function: FuncDef, owner: str) -> bool:
    """Whether a mixin of tests has `cls.env = cls.env(…)`, which does not tell its type."""
    return any(
        target.name == "env"
        for assignment in _assignments(function.body)
        for target in _attributes(assignment.lvalues, owner)
    )


def _attributes(targets: list[Lvalue], owner: str) -> Iterator[MemberExpr]:
    """The assigned attributes of one name."""
    for target in targets:
        if isinstance(target, (TupleExpr, ListExpr)):
            yield from _attributes(target.items, owner)
        elif (
            isinstance(target, MemberExpr)
            and isinstance(target.expr, NameExpr)
            and target.expr.name == owner
        ):
            yield target


def _assignments(block: Block | None) -> Iterator[AssignmentStmt]:
    """The assignments in a block, in their order."""
    return (one for one in statements(block) if isinstance(one, AssignmentStmt))


def add_attributes(types: Types, ctx: ClassDefContext) -> None:
    """Declares what Odoo sets on a class of its own in ways that mypy does not see."""
    info = ctx.cls.info
    type_decorators(types, ctx.api)
    if info.fullname in BASES:
        _type_iteration(ctx)
        _widen_flags(ctx.cls)
    for name, kind in types.core.attributes(info.fullname):
        if name in info.names:
            continue
        value = types.named(kind)
        if kind != "any" and isinstance(value, AnyType) and not ctx.api.final_iteration:
            ctx.api.defer()
        else:
            add_variable(info, name, value)
    if info.name == "Request":
        open_class(ctx)  # `request.website`, `request.cart`
        assert isinstance(ctx.api, SemanticAnalyzer)
        for statement in ctx.api.modules[info.module_name].defs:
            if isinstance(statement, AssignmentStmt) and not statement.type:
                _set_type(statement, ("request",), Instance(info, []))


def open_base_model(ctx: ClassDefContext) -> None:
    """Makes mypy ask the plugin about names that a class of a model lacks: classes that are
    loaded later may have them."""
    if ctx.cls.fullname not in BASES:
        return
    open_class(ctx)
    for statement in ctx.cls.defs.body:
        if isinstance(statement, AssignmentStmt):
            _set_type(statement, COMPUTED, any_type())
            if statement.type is None and is_empty(statement.rvalue):
                _set_type(statement, tuple(ctx.cls.info.names), any_type())


def _set_type(statement: AssignmentStmt, names: tuple[str, ...], kind: Type) -> None:
    """Gives variables a type in place of the one that mypy would infer."""
    for target in statement.lvalues:
        if isinstance(target, NameExpr) and target.name in names and isinstance(target.node, Var):
            target.node.type = kind
            target.node.is_inferred = False
            target.node.is_ready = True
            target.is_inferred_def = False


def open_class(ctx: ClassDefContext) -> None:
    """Allows any attribute."""
    if "__getattr__" in ctx.cls.info.names:
        return
    text = ctx.api.named_type("builtins.str")
    name = Argument(Var("name", text), text, None, ARG_POS)
    value = Argument(Var("value", any_type()), any_type(), None, ARG_POS)
    add_method_to_class(ctx.api, ctx.cls, "__getattr__", [name], any_type())
    # mypy asks the plugin about an unknown name in an assignment only if the method is decorated.
    is_model = ctx.cls.fullname in BASES
    add_method_to_class(
        ctx.api, ctx.cls, "__setattr__", [name, value], NoneType(), is_staticmethod=is_model
    )


def type_decorators(types: Types, api: SemanticAnalyzerPluginInterface) -> None:
    """Odoo 17 and 18 leave decorators without types, which would hide the methods under them.

    Annotates them before mypy reads the functions, as if the source had `method: T) -> T`.
    """
    plain, makers = types.core.decorators()
    tree = api.modules.get(api.cur_mod_id)
    if tree is None:
        return
    for name in (*plain, *makers):
        found = tree.names.get(name)
        function = found.node if found else None
        if not isinstance(function, FuncDef):
            continue
        if isinstance(function.type, CallableType) and name == "depends":
            # Odoo 18 writes `*args: str`, but takes a function too.
            texts = [any_type() for _ in function.type.arg_types]
            kind = function.type.copy_modified(arg_types=texts)
            function.type = function.unanalyzed_type = kind
        if function.type is not None:
            continue
        variable = _type_variable(api, tree)
        fallback = api.named_type("builtins.function")
        same = CallableType([variable], [ARG_POS], [None], variable, fallback)
        kind = same
        if name in makers:
            count = len(function.arg_kinds)
            any_types: list[Type] = [any_type()] * count
            # Written as in a source: the variable belongs to the decorator, not to its maker.
            made = UnboundType(CALLABLE, [TypeList([variable]), variable])
            kind = CallableType(any_types, function.arg_kinds, function.arg_names, made, fallback)
        function.type = kind
        function.unanalyzed_type = kind


def _type_iteration(ctx: ClassDefContext) -> None:
    """Records of Odoo 17 do not tell what a loop over them gives."""
    tree = ctx.api.modules[ctx.cls.info.module_name]
    for function in functions(ctx.cls):
        if function.name != "__iter__" or function.type is not None:
            continue
        for name, full_name in ((ITERATOR, "typing.Iterator"), (SELF, "typing_extensions.Self")):
            known = ctx.api.lookup_fully_qualified(full_name)
            tree.names[name] = SymbolTableNode(GDEF, known.node, plugin_generated=True)
        fallback = ctx.api.named_type("builtins.function")
        made = UnboundType(ITERATOR, [UnboundType(SELF)])
        kind = CallableType([any_type()], [ARG_POS], ["self"], made, fallback)
        function.type = function.unanalyzed_type = kind


def annotate(types: Types, file: MypyFile) -> None:
    """`--strict` forbids calls of functions and decorators without annotations, also of those that
    only their authors can annotate."""
    plain, makers = types.core.decorators()
    typed_later = {"__iter__", *plain, *makers}
    for node in file.defs:
        found = functions(node) if isinstance(node, ClassDef) else [_function(node)]
        for function in found:
            if function and function.name not in typed_later:
                _annotate(function)


def import_moved_cache(file: MypyFile) -> list[tuple[int, str, int]]:
    """Odoo 20 gives `odoo.tools.ormcache` from a function `__getattr__`, which has no types.
    Writes the imports that it stands for, and tells the modules that they need."""
    moved = [
        ImportFrom("odoo.orm", 0, [("cache", None)]),
        ImportFrom("odoo.orm.cache", 0, [("ormcache", None)]),
    ]
    for one in moved:
        one.set_line(1)
        one.is_top_level = True
        file.imports.append(one)
    file.defs[:0] = moved
    return [(PRI_HIGH, one.id, 1) for one in moved]


def _annotate(function: FuncDef) -> None:
    kind = function.type
    made = _any_function() if function.name in RETURN_DECORATORS else any_type()
    if kind is None:
        count = len(function.arg_kinds)
        fallback = Instance(MISSING_FALLBACK, [])
        kind = CallableType(
            [any_type()] * count, function.arg_kinds, function.arg_names, made, fallback
        )
    elif isinstance(kind, CallableType) and isinstance(kind.ret_type, AnyType):
        kind = kind.copy_modified(ret_type=made)
    function.type = function.unanalyzed_type = kind


def _any_function() -> CallableType:
    """`Callable[..., Any]`."""
    return CallableType(
        [any_type(), any_type()],
        [ARG_STAR, ARG_STAR2],
        [None, None],
        any_type(),
        Instance(MISSING_FALLBACK, []),
        is_ellipsis_args=True,
    )


def _widen_flags(cls: ClassDef) -> None:
    """`write` and `unlink` always give `True`, but modules write `-> bool` over them."""
    for function in functions(cls):
        kind = function.unanalyzed_type
        if isinstance(kind, CallableType) and isinstance(kind.ret_type, UnboundType):
            made = kind.ret_type
            if made.name.endswith("Literal") and [str(one) for one in made.args] == ["True"]:
                wide = UnboundType("bool")
                function.type = function.unanalyzed_type = kind.copy_modified(ret_type=wide)


def _type_variable(api: SemanticAnalyzerPluginInterface, tree: MypyFile) -> UnboundType:
    if VARIABLE not in tree.names:
        top = api.named_type("builtins.object")
        variable = TypeVarExpr(VARIABLE, f"{tree.fullname}.{VARIABLE}", [], top, any_type())
        tree.names[VARIABLE] = SymbolTableNode(GDEF, variable, plugin_generated=True)
        known = api.lookup_fully_qualified("typing.Callable")
        tree.names[CALLABLE] = SymbolTableNode(GDEF, known.node, plugin_generated=True)
    return UnboundType(VARIABLE)


def annotation(types: Types, ctx: AnalyzeTypeContext) -> Type:
    """`product_id: fields.Many2one` in a named tuple stands for the value of such a field."""
    assert isinstance(ctx.api, TypeAnalyser) and isinstance(ctx.api.api, SemanticAnalyzer)
    if ctx.api.api.type is None and not ctx.api.api.is_func_scope():
        return any_type()
    return _analyzed(types, ctx)


def _analyzed(types: Types, ctx: AnalyzeTypeContext) -> Type:
    """What mypy makes of the annotation by itself."""
    types.is_analyzing = True
    try:
        return ctx.api.analyze_type(ctx.type)
    finally:
        types.is_analyzing = False
