# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""Checks what `om-mypy --stubs` writes for editors: mypy reads it without the plugin."""

from __future__ import annotations

import ast
import os
import re
import subprocess
import sys

import pytest

from conftest import VERSIONS, Project, make_project, newer

CODE = """
from odoo import models
from odoo.api import Environment

def look(env: Environment, records: models.BaseModel) -> None:
    items = env["shop.item"]
    reveal_type(items)  # ShopItem
    reveal_type(items.code)  # str
    reveal_type(items.state)  # Literal['draft'] | Literal['sold'] | Literal['lost']
    reveal_type(items.partner_id.country_id)  # ResCountry
    reveal_type(items.sell(1))  # bool
    reveal_type(items.create({}))  # ShopItem
    reveal_type(records.env["res.users"].partner_id)  # ResPartner
    reveal_type(env.company.currency_id)  # ResCurrency
    reveal_type(env["no.such.model"])  # BaseModel
    for item in items:
        reveal_type(item.price)  # float
"""


@pytest.mark.parametrize("version", VERSIONS)
def test_stubs_tell_types_without_the_plugin(
    tmp_path_factory: pytest.TempPathFactory, version: str
) -> None:
    project = make_project(tmp_path_factory.mktemp("stubs"), version)
    assert project.check("--stubs", "typings", "shop_ext") == ""
    models = (project.root / "typings/om_mypy_models.pyi").read_text(encoding="utf-8")
    ast.parse(models)
    (project.root / "use.py").write_text(CODE, encoding="utf-8")
    options = ["--config-file=", "--follow-imports=silent", "--ignore-missing-imports"]
    options += ["--explicit-package-bases", "--namespace-packages"]
    done = subprocess.run(
        [sys.executable, "-m", "mypy", *options, *newer(version)[1:], "use.py"],
        cwd=project.root,
        env={**os.environ, "MYPYPATH": "typings"},
        capture_output=True,
        text=True,
        check=False,
    )
    found = re.findall(r'use\.py:(\d+): note: Revealed type is "(.*)"', done.stdout)
    given = {int(line): re.sub(r"[\w.]+\.(?=[A-Z])", "", kind) for line, kind in found}
    lines = enumerate(CODE.splitlines(), 1)
    wanted = {number: line.split("  # ")[1] for number, line in lines if "  # " in line}
    assert given == wanted, done.stdout


def test_a_second_run_changes_nothing_in_odoo(project: Project) -> None:
    source = project.odoo / "odoo/orm/environments.py"
    before = source.read_bytes()
    for _ in range(2):
        project.check("--stubs", "typings")
    assert source.read_bytes() == before
    assert not (project.root / "typings/odoo/orm/environments.py").is_symlink()
    assert (project.root / "typings/odoo/orm/fields.py").is_symlink()


def test_wrong_questions(project: Project) -> None:
    assert "needs a directory" in project.start("--stubs").communicate()[1]
    assert "no module 'nope'" in project.start("--stubs", "typings", "nope").communicate()[1]
    (project.root / "typings/odoo").mkdir(parents=True)
    assert "was not made by om_mypy" in project.start("--stubs", "typings").communicate()[1]
