# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""A module with annotations passes `--strict`, and its mistakes do not."""

from __future__ import annotations

from pathlib import Path

import pytest

from conftest import STRICT, VERSIONS, make_project, newer

FILE = "good/models/good.py"


@pytest.mark.parametrize("version", VERSIONS)
def test_strict(tmp_path: Path, version: str) -> None:
    project = make_project(tmp_path, version, STRICT)
    options = ("good", *(newer(version) or ("--",)), "--strict")
    assert project.check(*options).startswith("Success")
    if version == "20.0":  # Odoo has moved it there and deprecates the old place.
        project.edit(FILE, "@tools.ormcache", "@api.ormcache")
        project.edit(FILE, ", models, tools", ", models")
        assert project.check(*options).startswith("Success")

    project.edit(FILE, "def action_open(self) -> dict[str, Any]:", "def action_open(self):")
    project.edit(FILE, "return self.good_ids.filtered", "return self.partner_id.filtered")
    project.edit(FILE, "        return records\n", "        return True\n")
    project.edit(FILE, "totals: defaultdict[str, float] =", "totals =")
    output = project.check(*options)
    assert "Function is missing a return type annotation  [no-untyped-def]" in output
    assert 'has no attribute "partner_id"' in output
    assert "Incompatible return value type" in output
    assert "Returning Any from function" in output
    assert 'Need type annotation for "totals"' in output
    assert "Found 5 errors in 1 file" in output
