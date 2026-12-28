# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""What a file writes into variables and attributes."""

from __future__ import annotations

from collections.abc import Iterator

from mypy.nodes import (
    AssignmentStmt,
    Block,
    ClassDef,
    ConditionalExpr,
    Decorator,
    DelStmt,
    Expression,
    ForStmt,
    FuncDef,
    IfStmt,
    IndexExpr,
    ListExpr,
    MatchStmt,
    MypyFile,
    NameExpr,
    Node,
    OperatorAssignmentStmt,
    OpExpr,
    Statement,
    TryStmt,
    TupleExpr,
    Var,
    WhileStmt,
    WithStmt,
)
from mypy.traverser import NameAndMemberCollector

# Methods that take something out of a list or a dict.
REMOVING = frozenset({"clear", "pop", "popitem", "remove"})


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

    def __init__(self, tree: MypyFile) -> None:
        self._values: dict[int, Expression] = {}
        self._assigned: dict[Node, list[tuple[int, Expression]]] = {}
        self._added: dict[Node, list[tuple[int, Expression]]] = {}
        self._items: dict[Node, list[tuple[int, Expression, Expression]]] = {}
        self._unclear: set[Node] = set()
        body = Block(tree.defs)
        self._read(body)
        names = NameAndMemberCollector()
        body.accept(names)
        for member in names.member_exprs:
            if member.name in REMOVING:
                self._forget(member.expr)

    def value(self, target: Expression) -> Expression | None:
        """What an assignment gives to the target."""
        return self._values.get(id(target))

    def parts(self, expression: Expression, line: int) -> Iterator[tuple[Expression, int]]:
        """The expressions that make up the value at a line: both sides of `+`, both ends of a
        condition, what the variable got before. With each comes the line at which its own
        variables count, so that `domain = [*domain, …]` leads to an end."""
        node = _local(expression)
        if node and self._is_plain(node):
            [(start, first)] = self._assigned[node]
            for before, value in ((start, first), *self._added.get(node, [])):
                if start <= before < line:
                    yield from self.parts(value, before)
        elif isinstance(expression, OpExpr) and expression.op in ("+", "or", "|", "&"):
            yield from self.parts(expression.left, line)
            yield from self.parts(expression.right, line)
        elif isinstance(expression, ConditionalExpr):
            yield from self.parts(expression.if_expr, line)
            yield from self.parts(expression.else_expr, line)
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

    def _is_plain(self, node: Node) -> bool:
        return len(self._assigned.get(node, [])) == 1 and node not in self._unclear

    def _read(self, block: Block) -> None:
        for statement in statements(block):
            if isinstance(statement, AssignmentStmt):
                self._assign(statement)
            elif isinstance(statement, OperatorAssignmentStmt):
                if node := _local(statement.lvalue):
                    self._added.setdefault(node, []).append((statement.line, statement.rvalue))
            elif isinstance(statement, DelStmt) and isinstance(statement.expr, IndexExpr):
                self._forget(statement.expr.base)
            elif isinstance(statement, ForStmt):
                self._forget(statement.index)
            elif isinstance(statement, WithStmt):
                for target in filter(None, statement.target):
                    self._forget(target)
            elif isinstance(statement, ClassDef):
                self._read(statement.defs)
            else:
                function = statement.func if isinstance(statement, Decorator) else statement
                if isinstance(function, FuncDef):
                    self._read(function.body)

    def _assign(self, statement: AssignmentStmt) -> None:
        for target in statement.lvalues:
            if isinstance(target, (TupleExpr, ListExpr)):
                self._forget(target)
            self._values[id(target)] = statement.rvalue
            if node := _local(target):
                self._assigned.setdefault(node, []).append((statement.line, statement.rvalue))
            elif isinstance(target, IndexExpr) and (node := _local(target.base)):
                item = (statement.line, target.index, statement.rvalue)
                self._items.setdefault(node, []).append(item)

    def _forget(self, target: Expression) -> None:
        """Only running code knows what the variables hold."""
        for one in target.items if isinstance(target, (TupleExpr, ListExpr)) else [target]:
            if node := _local(one):
                self._unclear.add(node)


def _local(expression: Expression) -> Var | None:
    if isinstance(expression, NameExpr) and isinstance(expression.node, Var):
        return expression.node
    return None
