# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The tree of a file as mypy keeps it."""

from __future__ import annotations

from collections.abc import Callable, Iterator, Sequence
from operator import is_ as is_same

from mypy.nodes import (
    AssignmentStmt,
    Block,
    ClassDef,
    Context,
    Decorator,
    Expression,
    ForStmt,
    FuncDef,
    IfStmt,
    MatchStmt,
    MemberExpr,
    MypyFile,
    NameExpr,
    Node,
    OverloadedFuncDef,
    Statement,
    TryStmt,
    WhileStmt,
    WithStmt,
)

# The lines and the columns where a part of a file begins and ends.
Span = tuple[int, int, int, int]

# An attribute: the line, the column and the name.
Spot = tuple[int, int, str]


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
        for part in _blocks(statement):
            yield from statements(part)


def _blocks(statement: Statement) -> list[Block | None]:
    """The blocks of a statement that is not a function or a class."""
    if isinstance(statement, IfStmt):
        return [*statement.body, statement.else_body]
    if isinstance(statement, (ForStmt, WhileStmt)):
        return [statement.body, statement.else_body]
    if isinstance(statement, WithStmt):
        return [statement.body]
    if isinstance(statement, MatchStmt):
        return [*statement.bodies]
    if isinstance(statement, TryStmt):
        return [
            statement.body,
            *statement.handlers,
            statement.else_body,
            statement.finally_body,
        ]
    return []


class Tree:
    """Finds the expressions of a file by their places; knows the attributes that the core tells
    something about: the ids of new records and what gets texts or is compared with them."""

    def __init__(self, file: MypyFile, spots: tuple[set[Spot], set[Spot]]) -> None:
        self.file = file
        self.new_ids, self.texts = spots
        self._known: dict[Statement, dict[Span, Expression]] = {}

    def find(self, span: Span) -> Expression | None:
        """The expression at a place."""
        return self._find(self.file.defs, span)

    def _find(self, body: Sequence[Statement], span: Span) -> Expression | None:
        for statement in body:
            if not statement.line <= span[0] <= (statement.end_line or statement.line):
                continue
            for block in _inner(statement):
                if found := self._find(block.body, span):
                    return found
            if found := self._expressions(statement).get(span):
                return found
        return None

    def _expressions(self, statement: Statement) -> dict[Span, Expression]:
        """All expressions of a statement by their places."""
        known = self._known.get(statement)
        if known is None:
            known = self._known[statement] = {}
            for one in parts(statement):
                if isinstance(one, Expression):
                    known.setdefault(span_of(one), one)
        return known


def _inner(statement: Statement) -> list[Block]:
    """The blocks of a statement, a function or a class."""
    if isinstance(statement, OverloadedFuncDef):
        return [block for item in statement.items for block in _inner(item)]
    if isinstance(statement, Decorator):
        return [statement.func.body]
    if isinstance(statement, FuncDef):
        return [statement.body]
    if isinstance(statement, ClassDef):
        return [statement.defs]
    return [block for block in _blocks(statement) if block]
