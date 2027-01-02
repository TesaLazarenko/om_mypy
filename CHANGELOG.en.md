# Changes

[Українська](CHANGELOG.md) | **English**

## 0.2.2

- For Odoo 19.0 and newer the plugin reports `_sql_constraints`, which Odoo ignores, and `models.Constraint`, `models.Index`
  and `models.UniqueIndex` whose names do not start with `_`: with such a name the module cannot be imported.
- There is a ready skill for AI agents: it tells the agent to check the module after every change. The README tells how to
  install it.

## 0.2.1

- When a module does not import its own files with models and another module does, the types of the fields of such models no
  longer become `Any` depending on who else imports these files, and no old messages stay after a change.

## 0.2.0

- A dict or a list of dicts that a method passes to `create`, `write`, `new` or `copy` may hold values of different types:
  mypy no longer objects to `vals["price"] = 1` after `vals = {"name": "x"}`, and each value is checked against its field.
- The plugin follows such dicts through several assignments, `dict(…)`, `{**base}`, `.copy()`, `rows.append(vals)`, loops
  over rows and `vals["line_ids"].append(…)`; domains in variables through several assignments.

## 0.1.0

The first release.

- Models, fields, methods and the environment of Odoo 17.0, 18.0, 19.0 and 20.0 have types without annotations in your code.
- The plugin checks names of models, fields and methods in texts, domains, values of fields, XML ids and dependencies of
  modules.
- The same names are checked in the XML and CSV files of the manifest.
- The command `om-mypy` finds the modules and runs mypy, and `om-mypy --stubs` writes the types of models for editors.
- Ready packages are there for Linux (x86-64 and ARM).

What the plugin does not know and the share of false messages:
[README](https://github.com/TesaLazarenko/om_mypy/blob/main/README.en.md),
[quality](https://github.com/TesaLazarenko/om_mypy/blob/main/docs/quality.en.md).
