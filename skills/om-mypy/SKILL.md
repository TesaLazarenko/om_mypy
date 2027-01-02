---
name: om-mypy
description: Checks a changed Odoo 17-20 module with om-mypy, mypy that understands Odoo models. Use AFTER every change of Python, XML or CSV files of a module, however small, before you say that the work is done; also when you review or port a module, look for the cause of AttributeError, KeyError, Invalid field or External ID not found, need the type of an expression with records, or see mypy messages with codes odoo-field, odoo-model, odoo-depends, odoo-domain, odoo-value, odoo-method, odoo-xmlid, odoo-data. It finds fields, methods, models, XML ids and groups that do not exist, domains and values that do not fit their fields, missing depends and wrong types, in code, views and data files, without running Odoo or a database. Do NOT use it when only JavaScript, CSS, translations or documents change - it does not read them.
---

# om-mypy

`om-mypy` runs mypy with a plugin that reads the sources of Odoo and knows what each model consists of after all
`_inherit`, as the module sees it through its `depends`. It starts no Odoo and changes no sources; its cache is
`.mypy_cache`.

## Run it

In the directory with the `pyproject.toml` that has `[tool.om_mypy]`, or anywhere below:

```bash
om-mypy my_module
```

Give names of modules, not paths. Without names it checks all modules of the project: do that when you changed something
that other modules use. The first run may take a minute or more, later ones take seconds.

- **No such command.** Try `.venv/bin/om-mypy` and `uv run om-mypy`. If it is not there either, tell the user and give
  them the link: https://github.com/TesaLazarenko/om_mypy/blob/main/README.en.md. Do not install it without their
  consent.
- **`no pyproject.toml has the section [tool.om_mypy]`.** Look for the directories, or ask the user, add the section to
  `pyproject.toml` in the root of the project and say that you did:

  ```toml
  [tool.om_mypy]
  odoo = "../odoo"      # has the package odoo: a clone of Odoo or site-packages
  addons = ["addons"]   # directories that hold modules, not the modules themselves
  ```

Exit code: 0 no mistakes, 1 there are messages, 2 the command could not work: then nothing was checked.

## How to work

1. Before you change a module, run the command once and keep the answer, so that you can tell new messages from old
   ones.
2. After the change run it again and read all of the answer. Messages that you caused are yours to correct. Tell the
   user about the old ones, but correct them only if the task allows it.
3. Open the line of every message and make sure before you change anything. `did you mean` is the closest name, not
   always the right one.
4. Run it again until your messages are gone.

To learn a type, put `reveal_type(order.partner_id)` on a line, run the command and remove the line.

## What the messages mean

| Code | What to do |
|---|---|
| `attr-defined`, `odoo-field`, `odoo-method`, `odoo-model` | there is no such name: find the right one in the sources of this version of Odoo |
| `odoo-depends` | the name exists, but the module does not depend on its owner: add the dependency only if the task allows it, otherwise find another way |
| `odoo-domain` | the path, the operator or the value of a term cannot work |
| `odoo-value` | the field does not take this value, or the `Selection` has no such key |
| `odoo-xmlid` | no file of data that a manifest lists creates this id: look for a typo or a file missing in `data` |
| `odoo-data` | Odoo cannot load the file: broken XML, or the manifest names a file that does not exist |
| others, such as `union-attr`, `arg-type`, `var-annotated` | usual mypy, see below |

An empty field reads as `False`, so an optional text field is `str | Literal[False]`. Messages about that, and requests
for annotations, are often strictness and not bugs: correct them where an empty value really breaks the code, and do
not rewrite working code only to silence them.

If a message is false, say why and put `# type: ignore[code]` on that line, in XML `<!-- type: ignore -->`. Never switch
a code off for the whole project, cast to `Any` or use `getattr` to hide a message.

## When you port a module to another version of Odoo

Point `odoo` in `[tool.om_mypy]` to the sources of the new version first, otherwise the command checks the module against
the old one. Its messages are then the list of names to change.

It does not notice changes that are not about names and types, so look for them yourself. The scripts in
`odoo/upgrade_code` of the new sources show many of them. The most frequent:

- since Odoo 18 a list view is `<list>` instead of `<tree>`, and `view_mode` has `list`;
- since Odoo 19 `_sql_constraints` does nothing: write `_code_unique = models.Constraint("unique(code)", "…")`. The name
  must start with `_`, or the module cannot be imported. `om-mypy` 0.2.1 and older say nothing about both.

## What it does not tell

`Success` does not mean that the module works. The command does not check the code of server actions, the expressions
`t-if` and `t-out`, JavaScript, fields `x_…` from the database, names made at run time and what the code should do. So
run the tests of the module too.
