# How `om_mypy` works

[Українська](how-it-works.md) | **English**

This document is for those who change the code of the plugin or want to know where a message comes from. To use the
plugin, the [README](../README.en.md) is enough.

## Who does what

| Part | What it does |
|---|---|
| mypy | infers and checks types |
| [`om_struct`](https://github.com/TesaLazarenko/om_struct) | knows the structure: the classes of a model and their order, fields, methods, dependencies of modules |
| `src/` in Rust | decides what of this structure mypy needs, checks names in texts, writes messages |
| `python/om_mypy/` | passes the questions of mypy to the core and turns the answers into types of mypy |

The core knows nothing about the classes of mypy: it answers with words such as `str`, `records`, `date`. `types.py`
translates them.

## Why there is a command `om-mypy`

mypy looks modules up in directories before it loads plugins. To Odoo every module is `odoo.addons.<name>` wherever it
lies. So the command makes a directory of links in `.mypy_cache/om_mypy` where that is so, runs mypy there and gives the
messages back with the real paths. Odoo 19 and 20 have no `odoo/__init__.py`, so for `from odoo import models` the
command adds a stub with the names that Odoo gives to the package when it starts.

Several commands at the same time do not disturb each other: links that are right stay, and new ones appear in one step.

## How mypy sees a model

**The order of classes.** In Python a class with `_inherit = "sale.order"` has only one base, `models.Model`. Before mypy
reads the body of the class, the plugin puts into its MRO the classes that Odoo would put there: those of the modules
that this one depends on. So `self.name`, `super().create(…)` and the check of overridden methods work by the usual rules
of mypy.

**The view of a module.** A model consists of different classes depending on where you look from. `self.env["sale.order"]`
has the fields of `sale_stock` in the module `sale_stock` and does not have them in `sale`. The plugin builds a class of
records of its own for every module.

**Fields.** A field is declared as `Any`, and the plugin gives the type when mypy reads or sets the attribute. Reading and
setting have different types: a `Date` field reads as `date | Literal[False]` and also takes a text.

**Records in annotations.** The class that creates a model stands for its records in every module: the records that your
module sees suit it, and a variable with such an annotation has the fields from other modules too. The plugin reads `Self`
in the methods of a model as the class itself: mypy asks plugins nothing about the methods of a type variable. Whoever
calls such a method still gets their own records.

**Domains and values.** Names are checked in dicts, lists and domains written in a call or an assignment, also in
`Command.create({…})`, `[… for … in …]` and in the parts of a sum. When a call gets a local variable, the plugin takes
what was written into it before: the value of the only assignment, what `+=` and `values["name"] = …` add.

**Extra keys.** A key that `create`, `write`, `copy` or `new` of the model takes out with `pop("…")` need not be a field.

**What is missing.** mypy asks about a name that the classes lack through `__getattr__`. The plugin reports a mistake only
when `om_struct` is sure that there is no such name. The models that inherit an abstract model may have the name: then
the plugin says nothing.

## The cache and the daemon

Every file depends on the packages of the modules that its module depends on, and a fingerprint of the structure of the
module is a part of the data of the cache. It includes what is known outside of the dependencies about the names in the
files of the module: which module has a model, and which models that inherit an abstract one have such a name. When a dependency gets a field, mypy checks the files that see it even if they
have not changed themselves.

`dmypy` works the same way: before a check the plugin reads the sources again if some file is newer than what it knows.
The command `om-mypy` does not start the daemon, because `dmypy` does not support `--follow-imports=silent`: it would show
the mistakes of Odoo itself as well.

## Strict mode

`--strict` demands annotations that you cannot add to Odoo. So in the files of Odoo and of others' modules the plugin takes
all functions and decorators (`http.route`, `ormcache`, `users`) as annotated with `Any` and allows the names that
`odoo.fields` takes from other files. Your own functions are checked with the full strict mode.

## Limits

| What is missing | Why |
|---|---|
| the model of the record in `env.ref("…")` | only XML and CSV know it |
| fields `x_…` and methods replaced at run time | the sources do not have them |
| types of values in `read` and `search_read` | a row is `dict[str, Any]`, because names of fields are often computed |
| attributes made with `setattr` | the name is known only at run time |
| values that change their type: `total = False`, then `total = 5` | mypy decides that; an annotation helps |
| names in a variable that is assigned several times or from which something is removed | only running code shows what it holds in the call |
| names added with `append` and `update` | the same |
| `ormcache` from `odoo.tools` of Odoo 20 in strict mode | the name is deprecated there; take it from `odoo.api` |
| `super().x()` after `hasattr(super(), "x")` | mypy does not connect such a check with the call |
| the global `env` in scripts for `odoo shell` | the file does not define it; `# type: ignore` helps |
| a check on modules of Enterprise | their code is closed; the rules are the same, but the plugin has not been run on it |

## How it is checked

- `tests/modules`: modules in which a comment above a line tells which type or message must be there. All four versions of
  Odoo check them.
- `tests/strict`: a module with annotations passes `--strict` without messages, and mistakes put into it are found.
- `tests/test_command.py`: after different changes the answer from the cache is the same as without it; the same
  for `dmypy`; settings, paths, runs at the same time.
- The standard modules of Odoo 17–20 and the repositories of OCA for 19.0 are checked in full: the plugin does not crash,
  and new groups of messages were looked at by hand.
