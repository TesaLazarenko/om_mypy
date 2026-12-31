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

**The border.** Rust reads the code and decides what is a mistake, Python asks mypy about types, builds them and shows the
messages:

- **Choice of the answer.** `hooks.rs` tells once for each name which function of Python answers mypy.
- **Variables.** `reader.rs` reads a file and finds which name stands for which variable and what it holds at each line.
  `opened.rs` finds the assignments whose first value tells mypy too little.
- **Calls.** `calls.rs` checks a whole domain or dict in one call. Where a type decides, it gives the place of the
  expression, and Python finds it in the tree of mypy (`nodes.py`) and compares the types.

A call into Rust costs time, so there are few of them and each does much; Python remembers the small answers that repeat.
What changes the tree of mypy or its classes stays in Python: Rust cannot do it.

mypy counts columns in its own way on lines with letters of several bytes, `lines.rs` repeats that. If a new mypy counts
in another way, the test with Ukrainian letters in `tests/modules` fails.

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

**Controllers.** Odoo makes one class of all the classes that extend the same controller. So the plugin puts into the MRO of
a controller the classes of the dependencies that extend it too, the last loaded first (`src/controllers.rs`): `super()`
and `self` find their methods, and mypy compares their signatures. The classes are looked for in `controllers` and in the
files next to the manifest.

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
what the variable may hold at that place:

- what it was assigned, also in different branches of an `if`; an assignment that surely ran later replaces the ones
  before it, also when it is in every branch or in `with`, and a branch that ends with `return` or `raise` does not count
  after it;
- what `+=`, `values["name"] = …`, `update`, `setdefault`, `append`, `extend` and `values["line_ids"].append(…)` add;
- the keys of the base in `dict(base, name="x")`, `{**base, "name": "x"}` and `base.copy()`;
- changes of a dict after `rows.append(values)` and in the loop `for values in rows`: it is the same dict.

Values that a method puts into the `vals` it gets, or in a loop into rows that another method made, are checked too, but
unknown keys are allowed there, because another module may take them out. A message shows the line where the name is
written.

**Types of values.** After `vals = {"name": "x"}` mypy would take all values for texts. `src/passed.rs` finds the dicts and
lists of a method that reach `create`, `write`, `new`, `copy` or `copy_data`; mypy reads them as `dict[Any, Any]`, and the
plugin checks the type of each value against its field. `vals["name"]` read back has the type of what was written until
the dict is passed on; after that other code may have changed it, so it is `Any`. In rows of a list that gets different
values it is `Any` too. A dict that gets nothing after its only assignment keeps the type that mypy gives it, and
variables with annotations stay as written.

**Extra keys.** A key that `create`, `write`, `copy` or `new` of the model takes out with `pop("…")` need not be a field.

**Ids of records.** To mypy `user.id` is just a number. The plugin remembers whose it is, so `{"partner_id": user.id}`,
`(6, 0, user.ids)` and `("partner_id", "=", user.id)` are mistakes. This is not about models that take ids from tables of
others (`_auto = False`, the actions `ir.actions.*`) and methods of abstract models.

**Values in domains.** `src/compared.rs` checks values against the type of the field: a text that is not a number for a
field with numbers, a number or an impossible date for `date` and `datetime`, a record in place of an id. Before Odoo 19
`in` takes only a list or a tuple, so `("id", "in", record.id)` is a mistake too. The plugin says nothing when the
`search` method of the field gets the value, when at least one of the possible types suits, and when a variable gets
several values: mypy knows the type of the first one only.

**Functions in fields.** In `default=lambda self: …`, `domain=lambda self: …` and `selection=lambda self: …` `self` is a
record of the model that declares the field, so the body of the function is checked like a method.

**Keys of `selection`.** A module outside of the dependencies may add a key, so in a comparison and in a domain only a key
that no module adds is a mistake. Such a key cannot be written: in `create`, `write`, `default` and an assignment only the
dependencies count.

**Questions about a name.** If a file asks `hasattr(partner, "check_vat")`, `"check_vat" in partner._fields` or
`"x.model" in self.env`, the plugin also says nothing about other names of the module without which there would be no such
name.

**Fields with an annotation.** `country_id: Country = fields.Many2one(…)` reads as `Country`, and it takes all that the field
takes: `False`, `None`, an id or records.

**Rows of `read`.** `read` and `search_read` give ordinary dicts, but the plugin remembers the fields in the list:
`row["name"]` has the type of the field, and a key that was not read is a mistake. A many2one reads as
`tuple[int, str] | Any`: it may be empty, but code mostly knows that it is not. Keys that the file itself writes are not
checked.

**XML ids.** `src/data.rs` reads the files in `data` and `demo` of the manifest of a module when somebody refers to its
records. So `env.ref("base.main_company")` gives records of `res.company`. With `raise_if_not_found=False` the type has
`None` only if the module of the record is not among the dependencies. An unknown id with this parameter is a mistake
only for the module itself and its dependencies: there the call always gives `None`. The plugin also knows the records that Odoo
itself creates: `model_…`, `field_…`, `module_…`, records of parents in `_inherits` and in fields with `delegate=True`.
If the data does not have an id, but its name is written in quotes in the module of the record or in the module that
refers to it, the plugin says nothing: code may create the record. A group of a module that is not a dependency is no
mistake: for Odoo nobody is in it.

**Files of data.** `src/xml.rs` checks the XML and CSV files of the manifest against the same models. A view is checked
with the fields of its model; a view that inherits another one also with the fields of the lines inside. mypy cannot
tell about such files, so the plugin prints these messages itself, with regard to the settings of mypy, and the command
adds them to the count in the last line.

**`False` in place of a value.** After `partner = False` a variable of a method may get a record, and one with a record may
get `False`: in Odoo that is a missing value. When something other than a flag is ever put into the variable, the plugin
reads such a `False` as `Any`. If `False` comes first, the variable stays `Any` and its uses are not checked. In functions
outside of classes mypy asks plugins nothing, so there an annotation helps. `partner if … else False` is a record or `False`,
so after `if partner:` a mistake in the name of a field is found. The same goes for `… or False`, and a dict that starts
with `False` in all its values (`dict.fromkeys(ids, False)`) may get anything. Variables with an annotation stay as written.

**Empty containers.** mypy asks for an annotation of `defaultdict(lambda: self.env["res.partner"])` and `OrderedSet()`,
because it does not know the keys. The plugin reads such keys as `Any` and keeps what is known: the values of that
`defaultdict` are partners, and their fields are checked. The same goes for `defaultdict(float)` and
`defaultdict(OrderedSet)`. `lambda: 0`, `lambda: False`, `lambda: None` and `int` only begin the values, so those may be
anything. With `--strict` mypy asks for the annotation as usual.

**What is missing.** mypy asks about a name that the classes lack through `__getattr__`. The plugin reports a mistake only
when `om_struct` is sure that there is no such name. The models that inherit an abstract model may have the name: then
the plugin says nothing.

## The cache and the daemon

Every file depends on the packages of the modules that its module depends on, and the package of a module depends on all
its files with models, even if another module imports them and the package itself does not. A fingerprint of the structure
of the module is a part of the data of the cache. It includes what is known outside of the dependencies about the names in the
files of the module: which module has a model, which models that inherit an abstract one have such a name, and the models
of the records that the files refer to with XML ids. When a dependency gets a field, mypy checks the files that see it
even if they have not changed themselves.

When only a part of a group of files has changed, mypy reads the others again without a word to plugins, and what the
plugin has added to such a file is lost. The plugin adds something only to files of Odoo, so their data in the cache
depends on all sources of Odoo.

The command also leaves the answers that every run asks for in `.mypy_cache/om_mypy/remembered.json`. While no source
changes, the structure is not read at all.

When the plugin itself changes, mypy drops its whole cache: the version it sees is a digest of all files of the plugin.

`dmypy` works the same way: before a check the plugin reads the sources again if some file is newer than what it knows.
The daemon does not watch XML and CSV files, so the plugin changes its version when they change, and `dmypy` starts anew.
The command `om-mypy` does not start the daemon, because `dmypy` does not support `--follow-imports=silent`: it would show
the mistakes of Odoo itself as well.

## Editors

`om-mypy --stubs` makes a directory of links like that of the command. The stub `om_mypy_models.pyi` has a class for every
model: its bases are the classes that build the model, its fields have the types that the plugin gives. The file of Odoo
with the environment is a copy there whose `Environment` takes `env["…"]` from the stub. The copies of the files of Odoo 17
also declare `record.env` and `env.cr`, which Odoo itself does not.

## Strict mode

`--strict` demands annotations that you cannot add to Odoo. So in the files of Odoo and of others' modules the plugin takes
all functions and decorators (`http.route`, `ormcache`, `users`) as annotated with `Any` and allows the names that
`odoo.fields` takes from other files. Your own functions are checked with the full strict mode.

## Limits

| What is missing | Why |
|---|---|
| the model of a record whose XML id is made at run time | the sources do not have the id |
| messages about XML and CSV files in plain `mypy` and `dmypy` | mypy tells only about files of Python, so the command `om-mypy` shows them |
| code of server actions and expressions of templates in XML | the types of their variables are not in the sources |
| fields `x_…` and methods replaced at run time | the sources do not have them |
| attributes made with `setattr` | the name is known only at run time |
| values that change their type without `allow_redefinition`: `total = ""`, then `total = 5` | mypy decides that; this option or an annotation helps |
| types of single keys in `defaultdict(lambda: {"lines": records})` | mypy gives all values of a dict one type |
| a number that is a text in a variable for a field with numbers: `{"sequence": str(i)}` | Odoo converts it, but the plugin sees only `str` and reports it |
| names in a variable whose keys are removed through a variable, and keys made at run time | only running code shows what it holds in the call |
| a dict that another method returns or the caller passes | other modules may change them; what the method itself adds is checked |
| different types in a dict that a function outside of classes passes to `create` | mypy asks plugins nothing about such functions; an annotation helps |
| values of a list that holds different things, and of such a dict when it changes later | they share only the type `object`, with which nothing can be done, so the plugin reads them as `Any` |
| the global `env` in scripts for `odoo shell` | the file does not define it; `# type: ignore` helps |
| a check on modules of Enterprise | their code is closed; the rules are the same, but the plugin has not been run on it |

## How it is checked

- `tests/modules`: modules in which a comment above a line tells which type or message must be there. All four versions of
  Odoo check them.
- `tests/strict`: a module with annotations passes `--strict` without messages, and mistakes put into it are found.
- `tests/test_command.py`: after different changes the answer from the cache is the same as without it; the same
  for `dmypy`; settings, paths, runs at the same time.
- `tests/test_stubs.py`: mypy without the plugin reads the types from the stubs. Pyright was tried by hand on all four
  versions, PyCharm was not.
- The standard modules of Odoo 17–20 and the repositories of OCA for 19.0 are checked in full: the plugin does not crash,
  and new groups of messages were looked at by hand.
