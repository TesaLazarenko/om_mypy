# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""What a file writes into variables and attributes."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from dataclasses import dataclass
from functools import partial
from operator import is_ as is_same

from mypy.nodes import (
    AssignmentStmt,
    Block,
    CallExpr,
    ClassDef,
    ConditionalExpr,
    Decorator,
    DelStmt,
    DictExpr,
    Expression,
    ExpressionStmt,
    ForStmt,
    FuncDef,
    IfStmt,
    IndexExpr,
    ListExpr,
    MatchStmt,
    MemberExpr,
    MypyFile,
    NameExpr,
    Node,
    OperatorAssignmentStmt,
    OpExpr,
    StarExpr,
    Statement,
    StrExpr,
    TryStmt,
    TupleExpr,
    Var,
    WhileStmt,
    WithStmt,
)
from mypy.traverser import NameAndMemberCollector

# Methods that take something out of a list or a dict.
REMOVING = frozenset({"clear", "pop", "popitem", "remove"})


@dataclass(frozen=True)
class Assigned:
    """A variable that a function sets. The value is absent when only running code knows it."""

    target: NameExpr
    value: Expression | None = None
    is_declared: bool = False
    put: Callable[[Expression], None] = lambda _: None


def assigned(block: Block) -> Iterator[Assigned]:
    """The variables that a function sets, in the order of the code."""
    for statement in statements(block):
        if isinstance(statement, AssignmentStmt):
            for target in statement.lvalues:
                yield from _assigned_by(statement, target)
        elif isinstance(statement, ForStmt):
            yield from map(Assigned, _names_in(statement.index))
        elif isinstance(statement, WithStmt):
            for one in statement.target:
                yield from map(Assigned, _names_in(one))


def _assigned_by(statement: AssignmentStmt, target: Expression) -> Iterator[Assigned]:
    value = statement.rvalue
    if isinstance(target, NameExpr):
        is_declared = statement.unanalyzed_type is not None
        yield Assigned(target, value, is_declared, partial(setattr, statement, "rvalue"))
    elif (
        isinstance(target, (TupleExpr, ListExpr))
        and isinstance(value, (TupleExpr, ListExpr))
        and len(target.items) == len(value.items)
        and not any(isinstance(one, StarExpr) for one in [*target.items, *value.items])
    ):
        for index, (name, one) in enumerate(zip(target.items, value.items, strict=True)):
            if isinstance(name, NameExpr):
                yield Assigned(name, one, put=partial(value.items.__setitem__, index))
            else:
                yield from map(Assigned, _names_in(name))
    else:
        yield from map(Assigned, _names_in(target))


def _names_in(target: Expression | None) -> Iterator[NameExpr]:
    if isinstance(target, NameExpr):
        yield target
    elif isinstance(target, (TupleExpr, ListExpr)):
        for item in target.items:
            yield from _names_in(item)


def parts(node: object) -> Iterator[Node]:
    """A statement or an expression with everything in it except classes. mypy does not let plugins
    extend its own visitors."""
    if isinstance(node, (list, tuple)):
        for one in node:
            yield from parts(one)
    elif isinstance(node, (Statement, Expression)) and not isinstance(node, ClassDef):
        yield node
        for name in _parts_of(node):
            yield from parts(getattr(node, name))


def replace(node: Node, change: Callable[[Node], Node]) -> None:
    """Puts what `change` gives in the place of every part of the node."""

    def changed(value: object) -> object:
        if isinstance(value, (list, tuple)):
            items = [changed(one) for one in value]
            return value if all(map(is_same, items, value)) else type(value)(items)
        return change(value) if isinstance(value, Expression) else value

    for one in parts(node):
        for name in _parts_of(one):
            value = getattr(one, name)
            new = changed(value)
            if new is not value:
                setattr(one, name, new)


def _parts_of(node: Node) -> tuple[str, ...]:
    if isinstance(node, NameExpr):
        return ()  # Its `node` is what the name stands for.
    if isinstance(node, MemberExpr):
        return ("expr",)
    if isinstance(node, AssignmentStmt):
        return ("lvalues", "rvalue")  # mypy itself lists `rvalues`, which there is not.
    return getattr(node, "__match_args__", ())


def statements(block: Block | None) -> Iterator[Statement]:
    """The statements in a block, in their order, without those of functions and classes."""
    for statement in block.body if block else []:
        yield statement
        parts: list[Block | None] = []
        if isinstance(statement, IfStmt):
            parts = [*statement.body, statement.else_body]
        elif isinstance(statement, (ForStmt, WhileStmt)):
            parts = [statement.body, statement.else_body]
        elif isinstance(statement, WithStmt):
            parts = [statement.body]
        elif isinstance(statement, MatchStmt):
            parts = [*statement.bodies]
        elif isinstance(statement, TryStmt):
            parts = [
                statement.body,
                *statement.handlers,
                statement.else_body,
                statement.finally_body,
            ]
        for part in parts:
            yield from statements(part)


class Written:
    """The values of assignments, and what a local variable with one assignment holds."""

    def __init__(
        self,
        tree: MypyFile,
        popped: list[tuple[int, int, str]],
        closed: list[tuple[int, int, str]],
    ) -> None:
        self._closed = {(line, column) for line, column, _ in closed}
        self._targets: dict[Node, tuple[int, int]] = {}
        self._values: dict[int, Expression] = {}
        self._assigned: dict[Node, list[tuple[int, Expression]]] = {}
        self._added: dict[Node, list[tuple[int, Expression]]] = {}
        self._items: dict[Node, list[tuple[int, Expression, Expression]]] = {}
        self._unclear: set[Node] = set()
        # What a function gets: its parameters, and the variables that loops go with over them.
        self._given: set[Node] = set()
        self._loops: dict[Node, list[Node]] = {}
        self._removed: dict[Node, set[str]] = {}
        self._keys: set[str] = set()
        self._refilled: set[Node] = set()
        body = Block(tree.defs)
        self._read(body)
        names = NameAndMemberCollector()
        body.accept(names)
        keys = {(line, column): key for line, column, key in popped}
        for member in names.member_exprs:
            if member.name in REMOVING:
                spot = (member.expr.line, member.expr.column)
                self._remove(member.expr, keys.get(spot) if member.name == "pop" else None)

    def value(self, target: Expression) -> Expression | None:
        """What an assignment gives to the target."""
        return self._values.get(id(target))

    def parts(
        self, expression: Expression, line: int, *, is_inner: bool = False
    ) -> Iterator[tuple[Expression, int]]:
        """The expressions that make up the value at a line: both sides of `+`, both ends of a
        condition, what the variable got before. With each comes the line at which its own
        variables count, so that `domain = [*domain, …]` leads to an end."""
        node = _local(expression)
        if is_inner and self.removed(expression):
            return
        if node and self._is_plain(node):
            [(start, first)] = self._assigned[node]
            for before, value in ((start, first), *self._added.get(node, [])):
                if start <= before < line:
                    yield from self.parts(value, before, is_inner=True)
        elif isinstance(expression, OpExpr) and expression.op in ("+", "or", "|", "&"):
            yield from self.parts(expression.left, line, is_inner=True)
            yield from self.parts(expression.right, line, is_inner=True)
        elif isinstance(expression, ConditionalExpr):
            yield from self.parts(expression.if_expr, line, is_inner=True)
            yield from self.parts(expression.else_expr, line, is_inner=True)
        elif not node:
            yield expression, line

    def items(self, expression: Expression, line: int) -> list[tuple[Expression, Expression]]:
        """The keys and values that `values["name"] = …` put into a dict before a line."""
        node = _local(expression)
        if node is None or not self._is_plain(node):
            return []
        [(start, _)] = self._assigned[node]
        items = self._items.get(node, [])
        return [(key, value) for before, key, value in items if start < before < line]

    def given_items(
        self, expression: Expression, line: int
    ) -> Iterator[tuple[Expression, Expression]]:
        """The keys and values that a function puts into a dict that it gets, or into each dict of
        a list, before a line. The dict may have any other keys."""
        node = _local(expression)
        nodes = [node, *self._loops.get(node, [])] if node else []
        given = [one for one in nodes if one in self._given and one not in self._assigned]
        for one in given:
            for before, key, value in self._items.get(one, []):
                if before < line:
                    yield key, value

    def removed(self, expression: Expression) -> set[str]:
        """The keys that the function takes out of the dict."""
        node = _local(expression)
        return self._removed.get(node, set()) if node else set()

    def values(self, expression: Expression, key: str) -> list[Expression] | None:
        """All that a dict ever holds under a key; none when other code may change the dict."""
        node = _local(expression)
        if node is None or not self._is_plain(node) or self._targets[node] not in self._closed:
            return None
        [(_, made)] = self._assigned[node]
        if not isinstance(made, DictExpr) or any(name is None for name, _ in made.items):
            return None
        later = [(name, value) for _, name, value in self._items.get(node, [])]
        return [
            value
            for name, value in [*made.items, *later]
            if isinstance(name, StrExpr) and name.value == key
        ]

    def is_reassigned(self, expression: Expression) -> bool:
        """Whether a variable gets several values: mypy knows the type of the first one only."""
        node = _local(expression)
        return node is not None and len(self._assigned.get(node, [])) > 1

    def is_key_written(self, key: str) -> bool:
        """Whether the file puts something under the key into any dict."""
        return key in self._keys

    def may_get_keys(self, expression: Expression) -> bool:
        """Whether the dict in a variable gets keys that only running code knows."""
        return _local(expression) in self._refilled

    def _is_plain(self, node: Node) -> bool:
        return len(self._assigned.get(node, [])) == 1 and node not in self._unclear

    def _read(self, block: Block) -> None:
        for statement in statements(block):
            if isinstance(statement, AssignmentStmt):
                self._assign(statement)
            elif isinstance(statement, OperatorAssignmentStmt):
                self._write_key(statement.lvalue)
                if node := _local(statement.lvalue):
                    self._added.setdefault(node, []).append((statement.line, statement.rvalue))
            elif isinstance(statement, DelStmt) and isinstance(statement.expr, IndexExpr):
                key = statement.expr.index
                self._remove(statement.expr.base, key.value if isinstance(key, StrExpr) else None)
            elif isinstance(statement, ExpressionStmt):
                self._call(statement)
            elif isinstance(statement, ForStmt):
                self._loop(statement)
            elif isinstance(statement, WithStmt):
                for target in filter(None, statement.target):
                    self._forget(target)
            elif isinstance(statement, ClassDef):
                self._read(statement.defs)
            else:
                function = statement.func if isinstance(statement, Decorator) else statement
                if isinstance(function, FuncDef):
                    self._given.update(one.variable for one in function.arguments)
                    self._read(function.body)

    def _assign(self, statement: AssignmentStmt) -> None:
        for target in statement.lvalues:
            if isinstance(target, (TupleExpr, ListExpr)):
                self._forget(target)
            self._values[id(target)] = statement.rvalue
            self._write_key(target)
            if node := _local(target):
                self._targets[node] = (target.line, target.column)
                self._assigned.setdefault(node, []).append((statement.line, statement.rvalue))
            elif isinstance(target, IndexExpr) and (node := _local(target.base)):
                item = (statement.line, target.index, statement.rvalue)
                self._items.setdefault(node, []).append(item)

    def _call(self, statement: ExpressionStmt) -> None:
        """Reads `values.update({…})`, `values.setdefault("name", …)` and `domain.append(…)`."""
        call = statement.expr
        callee = call.callee if isinstance(call, CallExpr) else None
        if not isinstance(call, CallExpr) or not isinstance(callee, MemberExpr):
            return
        node = _local(callee.expr)
        if callee.name in ("setdefault", "update"):
            self._write_keys(callee.expr, call)
        if node is None:
            return
        items = self._items.setdefault(node, [])
        if callee.name == "setdefault" and len(call.args) == 2:
            items.append((statement.line, call.args[0], call.args[1]))
        elif callee.name == "update":
            for name, value in zip(call.arg_names, call.args, strict=True):
                if isinstance(value, DictExpr) and name is None:
                    items += [(statement.line, key, one) for key, one in value.items if key]
                elif name is not None:
                    key = StrExpr(name)
                    key.set_line(value)
                    items.append((statement.line, key, value))
        elif callee.name in ("append", "extend") and len(call.args) == 1:
            value = ListExpr(call.args) if callee.name == "append" else call.args[0]
            self._added.setdefault(node, []).append((statement.line, value))

    def _write_key(self, target: Expression) -> None:
        if not isinstance(target, IndexExpr):
            return
        if isinstance(target.index, StrExpr):
            self._keys.add(target.index.value)
        elif node := _local(target.base):
            self._refilled.add(node)

    def _write_keys(self, owner: Expression, call: CallExpr) -> None:
        for name, value in zip(call.arg_names, call.args, strict=True):
            if name is not None:
                self._keys.add(name)
            elif isinstance(value, StrExpr):
                self._keys.add(value.value)
            elif isinstance(value, DictExpr) and all(
                isinstance(key, StrExpr) for key, _ in value.items
            ):
                self._keys.update(key.value for key, _ in value.items if isinstance(key, StrExpr))
            elif node := _local(owner):
                self._refilled.add(node)

    def _loop(self, statement: ForStmt) -> None:
        self._forget(statement.index)
        index, over = _local(statement.index), _local(statement.expr)
        if index is None or index in self._given:
            self._given.discard(index) if index else None
        elif over:
            self._given.add(index)
            self._loops.setdefault(over, []).append(index)

    def _remove(self, target: Expression, key: str | None) -> None:
        node = _local(target)
        if node and key is not None:
            self._removed.setdefault(node, set()).add(key)
        elif node:
            self._unclear.add(node)

    def _forget(self, target: Expression) -> None:
        """Only running code knows what the variables hold."""
        for one in target.items if isinstance(target, (TupleExpr, ListExpr)) else [target]:
            if node := _local(one):
                self._unclear.add(node)


def _local(expression: Expression) -> Var | None:
    if isinstance(expression, NameExpr) and isinstance(expression.node, Var):
        return expression.node
    return None
