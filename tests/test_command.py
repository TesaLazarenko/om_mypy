# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The command: settings, paths, and the same answers however mypy is started."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

import pytest

import om_mypy
from conftest import Project, make_project, newer

ITEM = "shop/models/item.py"


def change_field(project: Project) -> None:
    project.edit(ITEM, "price = fields.Float()", "price = fields.Char(required=True)")


def change_method(project: Project) -> None:
    project.edit(ITEM, "def sell(self, price: float)", "def sell(self, price: float, when: str)")


def change_body(project: Project) -> None:
    project.edit(ITEM, "        return self.mark()\n", "        return self.mark() and self.nmae\n")


def add_field(project: Project) -> None:
    project.edit(
        ITEM, "    data = fields.Json()\n", "    data = fields.Json()\n    extra = fields.Char()\n"
    )


def remove_class(project: Project) -> None:
    project.edit("shop/models/more.py", '_inherit = "shop.item"', '_inherit = "shop.tag"')


def change_mixin(project: Project) -> None:
    project.edit(ITEM, "def mark(self) -> bool:", "def mark(self) -> str:")


def change_selection(project: Project) -> None:
    project.edit(ITEM, '("sold", "Sold")]', '("sold", "Sold"), ("open", "Open")]')


def add_dependency(project: Project) -> None:
    project.edit("shop/__manifest__.py", '["base"]', '["base", "shop_far"]')


def remove_dependency(project: Project) -> None:
    project.edit("shop_ext/__manifest__.py", '["shop"]', '["base"]')


def remove_import(project: Project) -> None:
    project.edit(
        "shop_ext/models/__init__.py", "import annotated, item, later", "import annotated, item"
    )


def add_file(project: Project) -> None:
    text = (project.root / "shop_ext/models/later.py").read_text(encoding="utf-8")
    (project.root / "shop_ext/models/new.py").write_text(
        text.replace("even_later", "newest"), encoding="utf-8"
    )
    project.edit(
        "shop_ext/models/__init__.py", "import annotated, item, later", "import item, later, new"
    )


def rename_outside(project: Project) -> None:
    """Neither module is among the dependencies of `shop`, whose messages change."""
    project.edit("shop/models/closing.py", "stage = fields.Char()", "stage_id = fields.Char()")
    project.edit("shop_far/models/far.py", '_name = "shop.far"', '_name = "shop.fra"')


def change_taken_out(project: Project) -> None:
    """The method takes a key that is no field out of the values that others give it."""
    project.edit("shop/models/written.py", 'vals.pop("lines"', 'vals.pop("rows"')


def change_asked(project: Project) -> None:
    """A file asks whether the module of the field is there."""
    project.edit("shop_ext/models/item.py", "extra = fields.Integer()", "extra2 = fields.Integer()")


def change_record(project: Project) -> None:
    project.edit("shop/data/shop.xml", 'id="first"', 'id="primary"')


def change_list_of_files(project: Project) -> None:
    project.edit("shop/__manifest__.py", '"data/shop.item.csv", ', "")


def lend_record(project: Project) -> None:
    """Another module creates the record that `shop` lacks."""
    project.edit("shop_far/far.xml", 'id="far"', 'id="shop.frist"')


def add_far_filter(project: Project) -> None:
    """A module outside of the dependencies adds the filter that `shop` turns on."""
    view = """<record id="far_search" model="ir.ui.view">
        <field name="arch" type="xml"><search><filter name="slod"/></search></field>
    </record>
</odoo>"""
    project.edit("shop_far/far.xml", "</odoo>", view)


def change_far_field(project: Project) -> None:
    project.edit("shop_far/models/far.py", "far_note", "far_text")


def change_far_key(project: Project) -> None:
    """A comparison may name a key that a module outside of the dependencies adds."""
    project.edit("shop_far/models/far.py", '("far", "Far")', '("fur", "Far")')


def change_far_question(project: Project) -> None:
    """The field that a file asks for no longer comes with the method."""
    project.edit("shop_far/models/far.py", "    far_code = fields.Char()\n", "")


def add_absent_module(project: Project) -> None:
    """The module that a file looks for comes, and has nothing of what the file wants of it."""
    module = project.root / "shop_enterprise"
    module.mkdir()
    (module / "__init__.py").touch()
    (module / "__manifest__.py").write_text('{"name": "Enterprise", "depends": ["base"]}')


def remove_module(project: Project) -> None:
    (project.root / "shop_far").rename(project.root.parent / "elsewhere")


def part_controllers(project: Project) -> None:
    """The class next to the controller of `shop_ext` extends another one."""
    project.edit(
        "shop/controllers/more.py", "class ShopMore(Shop)", "class ShopMore(http.Controller)"
    )
    project.edit("shop/controllers/more.py", "return super().shop(**kwargs)", 'return ""')


def add_controller(project: Project) -> None:
    """A new class gives what the controller of `shop_ext` lacks."""
    text = "from .main import Shop\n\n\nclass New(Shop):\n    def _no_values(self): ...\n"
    (project.root / "shop/controllers/new.py").write_text(text, encoding="utf-8")
    project.edit("shop/controllers/__init__.py", "main, more", "main, more, new")


CHANGES = [
    part_controllers,
    add_controller,
    change_field,
    change_method,
    change_body,
    add_field,
    remove_class,
    change_mixin,
    change_selection,
    add_dependency,
    remove_dependency,
    remove_import,
    add_file,
    rename_outside,
    change_taken_out,
    change_asked,
    change_record,
    change_list_of_files,
    lend_record,
    add_far_filter,
    change_far_field,
    change_far_key,
    change_far_question,
    add_absent_module,
    remove_module,
]


def messages(output: str) -> list[str]:
    """The answers without the last line, which counts files."""
    return sorted(output.splitlines()[:-1])


@pytest.mark.parametrize("change", CHANGES, ids=lambda change: change.__name__)
def test_a_cache_gives_what_a_clean_run_gives(
    project: Project, change: Callable[[Project], None]
) -> None:
    before = project.check()
    assert messages(project.check()) == messages(before)
    change(project)
    after = messages(project.check())
    assert after == messages(project.check("--", "--cache-dir=other"))
    assert after != messages(before)


def test_a_cache_of_another_build_of_the_plugin_is_dropped(project: Project) -> None:
    plugin = project.root / "plugin" / "om_mypy"
    shutil.copytree(Path(om_mypy.__file__).parent, plugin)

    def check() -> list[str]:
        command = [sys.executable, "-c", "from om_mypy.command import main; main()"]
        environment = {**os.environ, "PYTHONPATH": str(plugin.parent)}
        done = subprocess.run(
            command, cwd=project.root, env=environment, capture_output=True, text=True, check=False
        )
        assert done.stderr == ""
        return messages(done.stdout)

    first = check()
    with (plugin / "methods.py").open("a", encoding="utf-8") as file:
        file.write("\n\ndef attribute(*_: object) -> Type:\n    return any_type()\n")
    second = check()
    assert second != first
    shutil.rmtree(project.root / ".mypy_cache")
    assert second == check()


def test_models_in_files_that_their_module_does_not_import(project: Project) -> None:
    """Odoo loads the file for `shop_aside`, which `shop_top` does not depend on."""
    model = """from odoo import fields, models


class Thing(models.Model):
    _name = "shop.thing"

    size = fields.Integer()
"""
    user = "from odoo.addons.shop_lazy.models import thing\n"
    top = """from odoo.api import Environment


def look(env: Environment) -> None:
    reveal_type(env["shop.thing"].size)
"""
    files = {
        "shop_lazy/__manifest__.py": '{"name": "Lazy", "depends": ["base"]}',
        "shop_lazy/__init__.py": "",
        "shop_lazy/models/__init__.py": "",
        "shop_lazy/models/thing.py": model,
        "shop_user/__manifest__.py": '{"name": "User", "depends": ["shop_lazy"]}',
        "shop_user/__init__.py": "from . import user\n",
        "shop_user/user.py": user,
        "shop_aside/__manifest__.py": '{"name": "Aside", "depends": ["shop_lazy"]}',
        "shop_aside/__init__.py": user,
        "shop_top/__manifest__.py": '{"name": "Top", "depends": ["shop_user"]}',
        "shop_top/__init__.py": "from . import top\n",
        "shop_top/top.py": top,
    }
    for name, text in files.items():
        (project.root / name).parent.mkdir(parents=True, exist_ok=True)
        (project.root / name).write_text(text, encoding="utf-8")
    seen = 'top.py:5: note: Revealed type is "int"'
    assert seen in project.check()
    project.edit("shop_user/user.py", user, "")
    assert project.check() == project.check("--", "--cache-dir=other")
    assert seen in project.check()


def test_a_cache_knows_names_in_files_for_browsers(project: Project) -> None:
    """Only this file of `shop_far` names the model."""
    tool = "shop_far/static/src/tool.py"
    (project.root / tool).parent.mkdir(parents=True)
    (project.root / tool).write_text(
        "from odoo.api import Environment\n\n\ndef find(env: Environment) -> None:\n    str(env)\n",
        encoding="utf-8",
    )
    project.check("shop_far")
    project.edit(tool, "    str(env)\n", '    str(env)\n    env["shop.referring"]\n')
    before = messages(project.check("shop_far"))
    assert 'belongs to the module "shop"' in before[0]
    project.edit("shop/models/references.py", '"shop.referring"', '"shop.referred"')
    after = messages(project.check("shop_far"))
    assert after == messages(project.check("shop_far", "--", "--cache-dir=other"))
    assert after != before
    project.edit("shop/models/references.py", '"shop.referred"', '"shop.referring"')
    assert messages(project.check("shop_far")) == before


def test_a_cache_knows_data_among_files_for_browsers(project: Project) -> None:
    data = "shop_far/static/src/data.xml"
    (project.root / data).parent.mkdir(parents=True)
    (project.root / data).write_text(
        '<odoo><record id="more" model="shop.far"/></odoo>\n', encoding="utf-8"
    )
    project.edit("shop_far/__manifest__.py", '"far.xml"', '"far.xml", "./static/src/data.xml"')
    assert "Success" in project.check("shop_far")
    project.edit(data, "shop.far", "shop.fra")
    assert 'Unknown Odoo model "shop.fra"' in project.check("shop_far")


def test_a_lone_carriage_return_ends_a_line(project: Project) -> None:
    """The keys that `create` takes out are found below it."""
    text = '"""' + "x\r" * 20 + '"""'
    project.edit("shop/models/written.py", "class Copying(", f"TEXT = {text}\n\n\nclass Copying(")
    assert 'has no field "lines"' not in project.check("shop")


@pytest.mark.parametrize("options", [(), ("--strict",)], ids=["plain", "strict"])
def test_a_change_inside_of_odoo(tmp_path: Path, options: tuple[str, ...]) -> None:
    """mypy reads a part of Odoo again, and what the plugin adds to its files stays."""
    odoo = tmp_path / "source"
    project = make_project(tmp_path / "project", "20.0")
    skip = shutil.ignore_patterns("*.po", "*.pot", "static", "tests")
    shutil.copytree(project.odoo / "odoo", odoo / "odoo", ignore=skip)
    (odoo / "addons").mkdir()
    project.edit("pyproject.toml", str(project.odoo), str(odoo))
    options = (*(newer("20.0") or ("--",)), *options)
    before = project.check(*options)
    for file in ("tools/misc.py", "addons/base/models/res_partner.py"):
        with (odoo / "odoo" / file).open("a", encoding="utf-8") as source:
            source.write("\n\ndef added(value: int) -> int:\n    return value\n")
        assert project.check(*options) == before


def test_a_daemon_gives_what_a_clean_run_gives(project: Project) -> None:
    def clean() -> list[str]:
        """Only the command tells about data files."""
        return [line for line in messages(project.check()) if re.match(r"shop.*\.py:", line)]

    def daemon(*arguments: str) -> str:
        """The daemon checks the directory that the command made."""
        root = project.root / ".mypy_cache" / "om_mypy"
        command = [sys.executable, "-m", "mypy.dmypy", *arguments]
        environment = {**os.environ, "MYPYPATH": str(root)}
        done = subprocess.run(
            command, cwd=project.root, env=environment, capture_output=True, text=True, check=False
        )
        assert done.returncode in (0, 1), done.stderr
        return done.stdout

    def answers() -> list[str]:
        options = ["--namespace-packages", "--explicit-package-bases", "--config-file"]
        settings = str(project.root / ".mypy_cache/om_mypy/mypy.ini")
        packages = [f"-podoo.addons.{name}" for name in ("shop", "shop_ext", "shop_far")]
        output = daemon("run", "--", *options, settings, *packages)
        start = ".mypy_cache/om_mypy/odoo/addons/"
        return sorted(
            line.removeprefix(start)
            for line in output.splitlines()
            if line.startswith(f"{start}shop")
        )

    try:
        wanted = clean()
        assert answers() == wanted
        for change in (
            change_field,
            change_method,
            add_field,
            add_file,
            change_mixin,
            rename_outside,
            change_record,
            add_far_filter,
        ):
            change(project)
            wanted = clean()
            assert answers() == wanted, change
    finally:
        daemon("stop")


def test_one_module_with_an_option_of_mypy(project: Project) -> None:
    output = project.check("shop_far", "--", "--disallow-any-expr")
    assert output.endswith("(checked 4 source files)\n")
    assert "shop/" not in output.replace("shop_far/", "")


def test_paths_are_real_for_modules_elsewhere(project: Project, tmp_path_factory) -> None:
    here = tmp_path_factory.mktemp("work")
    (project.root / "pyproject.toml").rename(here / "pyproject.toml")
    config = here / "pyproject.toml"
    config.write_text(
        config.read_text(encoding="utf-8") + f'addons = ["{project.root}"]\n', encoding="utf-8"
    )
    output = Project(here, project.odoo).check("shop_far", "shop_ext")
    assert f"{project.root}/shop_ext/models/item.py:" in output


def test_settings_are_found_from_a_directory_below(project: Project) -> None:
    config = project.root / "pyproject.toml"
    text = config.read_text(encoding="utf-8")
    settings = '[tool.mypy]\nplugins = ["om_mypy.plugin"]\ncheck_untyped_defs = true\n'
    override = '[[tool.mypy.overrides]]\nmodule = "odoo.addons.shop_ext.*"\nignore_errors = true\n'
    config.write_text(text + settings + override, encoding="utf-8")
    assert "shop_ext/" not in project.check()
    assert "shop_ext/" not in Project(project.root / "shop", project.odoo).check()
    config.write_text(text + override, encoding="utf-8")
    assert 'add "om_mypy.plugin" to plugins' in project.start().communicate()[1]


def test_output_for_programs_has_real_paths(project: Project) -> None:
    lines = project.check("shop", "--", "--output=json").splitlines()
    files = {json.loads(line)["file"] for line in lines if line.startswith("{")}
    assert ITEM.replace("item", "values") in files
    assert all(file.startswith("shop/") for file in files)


def test_mistakes_in_data_files_count(project: Project) -> None:
    """mypy finds nothing in `shop_far`; the mistake is in its data file only."""
    project.edit("shop_far/far.xml", "</odoo>", '<record id="new" model="shop.itme"/></odoo>')
    for _ in range(2):  # The second run remembers the first one.
        process = project.start("shop_far")
        lines = process.communicate()[0].splitlines()
        assert process.returncode == 1
        assert len(lines) == 2, lines
        assert lines[0].startswith("shop_far/far.xml:") and lines[0].endswith("[odoo-model]")
        assert lines[1].startswith("Found 1 error in 1 file (checked ")
    process = project.start("shop_far", "--", "--disable-error-code=odoo-model")
    assert "Success" in process.communicate()[0]
    assert process.returncode == 0


def test_names_of_python_modules_do_no_harm(project: Project) -> None:
    models = project.root / "shop_far/models"
    (models / "token.py").write_text("import odoo.absent\n", encoding="utf-8")
    process = Project(models, project.odoo).start("shop_far/")
    output, notes = process.communicate()
    assert "in 5 source files" in output, notes


def test_arguments(project: Project) -> None:
    assert "usage: om-mypy" in project.start("--help").communicate()[0]
    assert project.start("--version").communicate()[0].startswith("om-mypy ")
    assert "om-mypy -- --strict" in project.start("--strict").communicate()[1]


def test_a_closed_pipe_ends_the_command(project: Project) -> None:
    process = project.start()
    assert process.stdout and process.stderr
    process.stdout.close()
    assert process.stderr.read() == ""


def test_a_broken_manifest_is_reported(project: Project) -> None:
    (project.root / "shop_far" / "__manifest__.py").write_text("{", encoding="utf-8")
    process = project.start("shop_ext")
    output, _ = process.communicate()
    assert "shop_far/__manifest__.py:1: error: Odoo cannot read the manifest" in output
    assert process.returncode == 1


def test_an_unavailable_module_is_named(project: Project) -> None:
    project.edit("shop_ext/__manifest__.py", '"depends": [', '"depends": ["absent", ')
    output, notes = project.start("shop_ext").communicate()
    assert "shop_ext is checked only in part: depends on absent, which is not loaded" in notes
    assert "shop_ext/models/item.py:32: error:" in output


def test_names_of_an_absent_module_are_not_mistakes(project: Project) -> None:
    """Nobody can tell what a dependency that is not here gives."""
    data = """<odoo>
    <record id="one" model="shop.item"><field name="mood">absent</field></record>
    <record id="absent.one" model="shop.item"/>
    <record id="two" model="ir.ui.view">
        <field name="inherit_id" ref="absent.view"/>
        <field name="arch" type="xml">
            <field name="day" invisible="mood == 'absent'" context="{'default_absent': 1}"/>
        </field>
    </record>
    <record id="three" model="ir.ui.view"><field name="inherit_id" ref="base.gone"/></record>
</odoo>
"""
    (project.root / "shop_ext/extra.xml").write_text(data, encoding="utf-8")
    project.edit("shop_ext/__manifest__.py", '"license"', '"data": ["extra.xml"], "license"')
    call = "        super()._absent()\n"
    project.edit("shop_ext/models/item.py", "        # ! Too many", call + "        # ! Too many")
    mistakes = [
        '"absent" is not a key of the selection "mood"',
        'Unknown XML id "absent.view"',
        'for "default_absent"',
        '"_absent" undefined in superclass',
    ]
    output = project.check("shop_ext")
    assert all(one in output for one in mistakes), output
    project.edit("shop_ext/__manifest__.py", '"depends": [', '"depends": ["absent", ')
    output = project.start("shop_ext").communicate()[0]
    assert not [one for one in mistakes if one in output], output
    assert 'Unknown XML id "base.gone"' in output


def test_a_directory_without_modules_is_reported(project: Project) -> None:
    for module in project.root.glob("shop*"):
        module.rename(project.root.parent / f"elsewhere_{module.name}")
    assert "no modules in" in project.start().communicate()[1]


def test_commands_can_run_at_the_same_time(project: Project) -> None:
    started = [project.start(name) for name in ("shop", "shop_ext", "shop_far", "shop")]
    ended = [process.communicate() for process in started]
    assert all(errors == "" for _, errors in ended)
    # When several commands create the cache at once, mypy may do without it in one of them.
    first, last = (
        [line for line in messages(output) if not line.startswith("mypy: note: ")]
        for output in (ended[0][0], ended[3][0])
    )
    assert first == last


def test_the_settings_of_the_project_are_used(project: Project) -> None:
    config = project.root / "pyproject.toml"
    text = config.read_text(encoding="utf-8")
    config.write_text(f"{text}[tool.mypy]\nstrict = true\n", encoding="utf-8")
    process = project.start()
    assert 'add "om_mypy.plugin" to plugins' in process.communicate()[1]
    assert process.returncode == 2
    config.write_text(
        f'{text}[tool.mypy]\nplugins = ["om_mypy.plugin"]\nignore_missing_imports = true\n',
        encoding="utf-8",
    )
    # Without `check_untyped_defs` mypy skips methods that have no annotations.
    output = project.check("shop")
    assert "By default the bodies of untyped functions are not checked" in output


@pytest.mark.parametrize(
    ("section", "message"),
    [
        ("", "no pyproject.toml has the section [tool.om_mypy]"),
        ("[tool.om_mypy]\n", 'needs odoo = "path to Odoo"'),
        ('[tool.om_mypy]\nodoo = "nowhere"\n', "nowhere"),
        ('[tool.om_mypy]\nodoo = "."\nadon = []\n', "unknown key 'adon'"),
        ('[tool.om_mypy]\nodoo = "."\naddons = "x"\n', "is not a list of paths"),
        ("[tool.om_mypy\n", "pyproject.toml"),
    ],
)
def test_wrong_settings_are_explained(tmp_path: Path, section: str, message: str) -> None:
    (tmp_path / "pyproject.toml").write_text(section, encoding="utf-8")
    process = Project(tmp_path, tmp_path).start()
    output, errors = process.communicate()
    assert (process.returncode, output) == (2, "")
    assert errors.startswith("om-mypy: ")
    assert message in errors
    assert errors.count("\n") == 1


def test_an_unknown_module_is_named(project: Project) -> None:
    process = project.start("shpo")
    assert process.communicate()[1] == "om-mypy: no module 'shpo'\n"
    assert process.returncode == 2


def test_odoo_20_needs_its_python(tmp_path: Path) -> None:
    process = make_project(tmp_path, "20.0").start("shop", "--", "--python-version", "3.11")
    output, errors = process.communicate()
    assert "Odoo 20.0 needs Python 3.12" in output + errors
    assert process.returncode == 1
