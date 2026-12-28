# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""A directory for editors, which check code with something else than mypy and its plugins."""

from __future__ import annotations

import ast
from pathlib import Path

from om_mypy._native import Core

MODELS = "om_mypy_models"  # The stub of the models.
# What the stub knows better about the environment.
KNOWN = ("__getitem__", "user", "company", "companies")
# What the environment gets from `__new__`, where nobody looks for attributes.
SET = {
    "cr": "'odoo.sql_db.BaseCursor'",
    "uid": "int",
    "context": "typing.Any",
    "su": "bool",
}


def write(core: Core, odoo: str, directory: Path, modules: list[str]) -> None:
    """Makes a directory in which an editor finds Odoo, the modules and the types of models.

    The file with the environment is a copy there that takes models from the stub. Odoo 17 does not
    tell the types of `record.env` and `env.cr`, so the copies of its files do.
    """
    is_new = Path(odoo, "odoo/orm").is_dir()
    files = {"orm/environments.py" if is_new else "api.py": _with_models}
    if not is_new:
        files["models.py"] = _with_environment
    texts = {
        name: change(Path(odoo, "odoo", name).read_text(encoding="utf-8"))
        for name, change in files.items()
    }
    core.write_stubs(directory, modules, texts)


def _with_models(source: str) -> str:
    lines = source.splitlines()
    found = _class(source, "Environment")
    for node in reversed(found.body):
        if isinstance(node, ast.FunctionDef) and node.name in KNOWN:
            first = min([node.lineno, *(one.lineno for one in node.decorator_list)])
            del lines[first - 1 : node.end_lineno]
    known = _declared(found)
    attributes = [f"    {name}: {kind}" for name, kind in SET.items() if name not in known]
    head = found.lineno - 1
    lines[head + 1 : head + 1] = attributes
    lines[head] = lines[head].replace("Environment(", f"Environment({MODELS}.Environment, ", 1)
    lines[head:head] = ["import typing", "import odoo.sql_db", f"import {MODELS}"]
    return "\n".join([*lines, ""])


def _with_environment(source: str) -> str:
    found = _class(source, "BaseModel")
    if "env" in _declared(found):
        return source
    lines = source.splitlines()
    docstring = found.body[0]
    lines.insert(docstring.end_lineno or docstring.lineno, "    env: api.Environment")
    return "\n".join([*lines, ""])


def _declared(found: ast.ClassDef) -> set[str]:
    fields = [node.target for node in found.body if isinstance(node, ast.AnnAssign)]
    return {field.id for field in fields if isinstance(field, ast.Name)}


def _class(source: str, name: str) -> ast.ClassDef:
    classes = (node for node in ast.parse(source).body if isinstance(node, ast.ClassDef))
    return next(node for node in classes if node.name == name)
