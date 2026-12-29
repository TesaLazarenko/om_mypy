# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The tree of a file as mypy keeps it."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from operator import is_ as is_same

from mypy.nodes import (
    AssignmentStmt,
    Block,
    ClassDef,
    Context,
    Expression,
    ForStmt,
    IfStmt,
    MatchStmt,
    MemberExpr,
    NameExpr,
    Node,
    Statement,
    TryStmt,
    WhileStmt,
    WithStmt,
)

# The lines and the columns where a part of a file begins and ends.
Span = tuple[int, int, int, int]


def span_of(node: Context) -> Span:
    """Where the node begins and ends."""
    return node.line, node.column, node.end_line or node.line, node.end_column or node.column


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

    for one in list(parts(node)):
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
