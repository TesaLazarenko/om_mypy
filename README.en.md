# om_mypy

[Українська](README.md) | **English**

A mypy plugin for Odoo modules. It reads the sources of Odoo and of your modules and explains to mypy what mypy cannot
see: which classes a model consists of, which fields and methods it has and what of that your module sees. Odoo is not
started and no database is needed.

Odoo 17.0, 18.0, 19.0 and 20.0 are supported. You do not have to annotate your code.

## Quick start

You need Linux and Python 3.10 or newer (3.12 for Odoo 20). Rust is not needed.

**1. Install** the latest release, best into the environment that has the libraries of Odoo: then mypy knows their types
as well.

With `pip`:

```bash
pip install -r https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt
```

Or with [`uv`](https://docs.astral.sh/uv/):

```bash
uv pip install -r https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt
```

Both take the ready package for your system (x86-64 or ARM) together with mypy, and the same commands update the plugin.
The address with a tag gives one version: `…/releases/download/v0.2.2/install.txt`.

If `uv` manages your project and its `pyproject.toml` has the section `[project]`, add the plugin to the dependencies:

```bash
uv add --dev "$(curl -fsSL https://github.com/TesaLazarenko/om_mypy/releases/latest/download/install.txt | grep "$(uname -m)")"
```

The command takes the latest release and pins it in the project; run it again to update. Only the package for a processor
like yours is written down: on another one `uv` skips the plugin.

**2. Say where Odoo is.** Make a `pyproject.toml` in the directory with your modules:

```text
project/
├── odoo/                 a clone of Odoo
└── my_addons/
    ├── pyproject.toml    the settings
    └── sale_note/        your module
```

```toml
[tool.om_mypy]
odoo = "../odoo"
addons = ["."]
```

**3. Run** in the directory with `pyproject.toml`:

```bash
om-mypy
```

The command checks all your modules and shows the file and the line of every mistake, or `Success` if there are none:

```text
sale_note/models/sale_order.py:9: error: Odoo model "sale.order.line" has no field "nmae"; did you mean "name"?  [odoo-field]
sale_note/models/sale_order.py:15: error: Odoo model "res.partner" has no attribute "emial"; did you mean "email"?  [attr-defined]
Found 2 errors in 1 file (checked 4 source files)
```

To check one module, name it: `om-mypy sale_note`. The first run takes longer, later ones use the cache.

What next: [everything it finds](#what-it-finds), [hints in the editor](#editors),
[your own settings of mypy](#your-own-settings-of-mypy), [how to switch a message off](#how-to-switch-a-message-off).

## What it finds

```python
class SaleOrder(models.Model):
    _inherit = "sale.order"

    note_count = fields.Integer(compute="_compute_note_count")

    @api.depends("order_line.nmae")
    def _compute_note_count(self):
        for order in self:
            order.note_count = len(order.order_line.filtered("name"))

    def action_note(self):
        reveal_type(self.partner_id.country_id.code)
        if self.state == "confirmed":
            self.write({"client_order_ref": 5, "note_cuont": 1})
        self.env["stock.picking"].search([("origin", "=", self.name)])
        return self.partner_id.emial
```

```text
sale_order.py:10: error: Odoo model "sale.order.line" has no field "nmae"; did you mean "name"?  [odoo-field]
sale_order.py:15: note: Revealed type is "str"
sale_order.py:16: error: "confirmed" is not a key of the selection "state" (draft, sent, sale, cancel)  [odoo-value]
sale_order.py:17: error: Odoo model "sale.order" has no field "note_cuont"; did you mean "note_count"?  [odoo-field]
sale_order.py:18: error: Odoo model "stock.picking" belongs to the module "stock", which is not among the dependencies of "sale_note"  [odoo-depends]
sale_order.py:19: error: Odoo model "res.partner" has no attribute "emial"; did you mean "email"?  [attr-defined]
```

| Code | What the message is about |
|---|---|
| `attr-defined` | the model has no such field or method |
| `odoo-model` | the model does not exist, or Odoo does not load the file with its class or loads it too late |
| `odoo-depends` | the model, or the record with an XML id, belongs to a module that is not among the dependencies |
| `odoo-field` | a wrong name of a field in a text: `related`, `depends`, `constrains`, `onchange`, `_order`, `mapped`, `create`, `write`…; an unknown parameter of a field: `fields.Char(requierd=True)`; a column in an SQL constraint; a constraint that Odoo does not take: `_sql_constraints` since 19.0, or `models.Constraint` with a name that does not start with `_`; `search_default_…` without such a filter; a key of a row that `read` has not read |
| `odoo-method` | a wrong name of a method in `compute`, `inverse`, `search`, `selection`, `group_expand` |
| `odoo-domain` | a term of a domain that cannot work: the operator, the path, a field without search, the id of a record of another model, a value of a wrong type |
| `odoo-value` | the field does not take such a value, the id is of a record of another model, a `Selection` has no such key, or Odoo has no such `ondelete`, `aggregator` or function of `_read_group` |
| `odoo-xmlid` | an XML id that no file of data creates, or a record of another model: `env.ref`, `has_group`, `groups=`, `_for_xml_id`, `t-call`, `report_name` |
| `odoo-data` | a file of data that Odoo cannot load: broken XML, or a file from the manifest that is not there |

The same names are checked in the XML and CSV files that the manifest lists: models, fields and values of records, `ref`,
`eval`, `%(…)d`, views with their buttons, domains and conditions, menus, groups. The message shows the line of the file:

```text
views/sale_order.xml:14: error: Odoo model "sale.order" has no field "note_cuont"; did you mean "note_count"?  [odoo-field]
```

All other messages are the usual ones of mypy: wrong arguments of methods, types that do not fit, `None` where nobody
expects it.

### How to switch a message off

- on one line of Python: `# type: ignore[odoo-field]`, the code is at the end of the message;
- on one line of XML: `<!-- type: ignore -->`;
- in the whole project: `disable_error_code` in the [settings of mypy](#your-own-settings-of-mypy).

## Settings

The section `[tool.om_mypy]` of `pyproject.toml` has two keys:

| Key | What to give |
|---|---|
| `odoo` | the directory that holds the package `odoo`: a clone of the Odoo repository or `site-packages`. The standard modules are added automatically |
| `addons` | the directories that **hold** modules: yours and those of OCA. Without the key it is the directory of `pyproject.toml` |

Paths are relative to the directory of `pyproject.toml`. Run the command there or in any directory below. It checks all
modules in `addons`. You can name single modules and, after `--`, options of mypy:

```bash
om-mypy sale_note -- --strict
```

The first run takes longer: mypy reads Odoo and the dependencies of the modules. Later it takes them from the cache in
`.mypy_cache`; when nothing has changed, the answer comes in about a second. Measurements:
[docs/performance.en.md](docs/performance.en.md).

### Editors

Pyright, VS Code and PyCharm do not run plugins of mypy. For them the command writes the types of the models as the
named modules see them:

```bash
om-mypy --stubs typings sale_note
```

Then `self.env["sale.order"].` offers the fields of the model, and `partner_id.country_id.code` has a type. Without names
of modules all modules in `addons` count. Say where the directory is:

- Pyright: `"stubPath": "typings"` in `pyrightconfig.json`;
- VS Code: `"python.analysis.stubPath": "typings"`;
- PyCharm: mark `typings` as a directory with sources (not tried in PyCharm itself yet).

Run the command again after you add models or fields. The directory has links to Odoo and to the modules, so keep it out
of git. Do not add it to `mypy_path`: the plugin does not need it.

### AI agents

There is a ready [skill](skills/om-mypy/SKILL.md): it tells the agent to check the module with `om-mypy` after every change
and explains how to read the messages. This command installs it for Claude Code:

```bash
curl -fL --create-dirs -o ~/.claude/skills/om-mypy/SKILL.md https://raw.githubusercontent.com/TesaLazarenko/om_mypy/main/skills/om-mypy/SKILL.md
```

To give the skill to the whole team, put the file into `.claude/skills/om-mypy/` of your project. The skill does not
install the plugin itself: take the steps of the [quick start](#quick-start) first.

### Your own settings of mypy

Without them `om-mypy` switches on `check_untyped_defs`, `ignore_missing_imports` and `allow_redefinition`. If the project
has a `mypy.ini` or a section `[tool.mypy]`, those are used, so add the plugin there. They are looked for from the current
directory up to the one with `[tool.om_mypy]`.

```toml
[tool.mypy]
plugins = ["om_mypy.plugin"]
check_untyped_defs = true
ignore_missing_imports = true
allow_redefinition = true
```

Without `check_untyped_defs` mypy skips methods that have no annotations, and most methods in Odoo have none.

With `allow_redefinition` a variable may change its type (`orders = orders.read(["name"])`), as it often does in Odoo.
Without it mypy takes for a mistake both the assignment and what follows it. On 36 standard modules of Odoo 18 there are
17 % fewer messages with this option.

### Annotations

Annotations are optional, but mypy checks more with them. The class of a model in an annotation means records of the
model:

```python
def _prepare_note(self, partner: ResPartner) -> dict[str, Any]: ...
```

An empty field reads as `False` in Odoo, so an optional text field has the type `str | Literal[False]`. With
`required=True` it is just `str`.

## What it does not know

- **XML ids made at run time** (`env.ref(f"account.{company.id}_tax")`) give `Any`. The plugin finds the others in the
  XML and CSV files that the manifest lists.
- **Python in XML**: the code of server actions and the expressions `t-if`, `t-out` in templates are not checked.
- **Fields from the database** and Odoo Studio (`x_…`) are unknown: the code does not have them.
- **A dict that does not go into a record.** When a method passes `vals` to `create`, `write`, `new` or `copy`, each key is
  checked against its field. For other dicts and in functions outside of classes mypy takes all values for texts after
  `vals = {"name": "x"}` and objects to `vals["price"] = 1`. The annotation `vals: dict[str, Any] = {…}` helps.
- **Unavailable modules.** If Odoo cannot load a module (a dependency is missing, `installable: False`, another version),
  the command says so and checks it in part. When a dependency is missing, the plugin says nothing about the names that
  it could give: XML ids, fields, keys of a `Selection`, methods of `super()`.
- **Optional methods.** After `hasattr(super(), "x")` a file may call `super().x()`: another module gives it.
- **Optional modules.** When a file asks whether a model or a field is there (`"sale.order" in self.env`,
  `hasattr(self, "x")`, `"x" in self._fields`, `"x" in record`), the plugin says nothing about this name in the whole
  file. A look into values (`"x" in vals`, `vals.get("x")`) is not such a question. You can ask about a module too:
  `env["ir.module.module"]._get("sale").state == "installed"`; then the plugin says nothing about the models, fields and
  records of `sale`. A search (`env["ir.module.module"].search([("name", "=", "sale")])`) and
  `env.ref("base.module_sale")` ask the same. When the code of that module is not there (it is of Enterprise, for
  example), the plugin says nothing in the whole file about unknown models and fields, except those close to known
  ones: these are typos. A question about a model of the module (`"sale.order" in self.env`) or about its record
  (`env.ref("sale.…", raise_if_not_found=False)`) means the same.

All limits and how everything works: [docs/how-it-works.en.md](docs/how-it-works.en.md). The share of false messages and
the maturity of the project: [docs/quality.en.md](docs/quality.en.md).

## Development

Ready packages are only for Linux. On macOS the plugin can be built from the code, but it has not been tested there. For
this you need [Rust](https://rustup.rs) and git:

```bash
pip install git+https://github.com/TesaLazarenko/om_mypy.git
```

The tests:

```bash
cargo test
```

```bash
OM_MYPY_ODOO_SOURCES=/src/odoo uv run pytest
```

`OM_MYPY_ODOO_SOURCES` is a directory with the sources of Odoo in `17.0`, `18.0`, `19.0` and `20.0`. Without it the
tests that need Odoo are skipped.

License: [Apache-2.0](LICENSE). Licenses of third-party libraries in the built package:
[LICENSE-THIRD-PARTY](LICENSE-THIRD-PARTY).
