# Quality: false messages, maturity, comparison

[Українська](quality.md) | **English**

As of 2026-12-29: `om_mypy` 0.1.0 with mypy 2.5.0 against `odoo_typing` (revision `0c068a8`) with mypy 2.4.1, as it does
not support a newer one. The code: 36 standard modules of Odoo 18 with their tests. This is mature code of others with few
plain mistakes, so the share of false messages is rather higher here than in new code.

## The share of false messages

Every message was compared with the code and put into one of three groups:

- **right**: there is no such name, key or filter, the ids are of another model, the code is dead or needs a module that it
  does not require;
- **strictness**: what is said about types is true, but the code works: an optional field may be `False`, mypy asks for an
  annotation;
- **false**: what is said is not true, or the code itself takes care of the case.

### The plugin's own checks

Names of fields, models and methods, keys, domains, XML ids, XML files. All messages were read, not a sample.

| | Total | False | Share |
|---|---|---|---|
| before the fixes of 2026-12-29 | 207 | about 69 | 33 % |
| after | 157 | 20 | **13 %** |

None of the right messages has gone. The 20 false ones that remain:

- 10: code for modules that are not among the dependencies; the check is in another function or made in a way that the
  plugin does not recognise;
- 4: a dict in `defaultdict(lambda: {"lines": records})` whose keys have different types;
- 3: tests that skip themselves when another module is installed;
- 2: a number written as a text, which Odoo converts;
- 1: a special word in a domain that a method of the model handles.

### All messages, with those of mypy

A random sample: 100 messages of each plugin.

| | Messages in total | Right | Strictness | False |
|---|---|---|---|---|
| `om_mypy` | 1479 | 14 | 73 | 13 |
| `odoo_typing` | 1217 | 3 | 82 | 15 |

The error of such a sample is about ±7 in 100, so the plugins do not differ in the share of false messages, while
`om_mypy` shows more real mistakes. One reader judged them, the one who develops `om_mypy`; the line between strictness
and false is a matter of convention in places.

Most messages are the strictness of mypy itself: `False` in optional fields and requests for annotations. To see mostly
mistakes about Odoo, look at the codes `odoo-…` and `attr-defined`, or switch off what you do not need, for example
`disable_error_code = ["var-annotated"]`.

## Maturity

What is there:

- tests on Odoo 17, 18, 19 and 20, in the usual and the strict mode; after each of 25 kinds of changes the cache gives the
  same answer as a clean run;
- the standard modules of four versions and 763 modules of OCA for 18.0 were checked in full without a crash;
- the same tests pass on GitHub after every push, and every release tests the ready packages for Linux on x86-64 and ARM;
- the limits are described in [how-it-works.en.md](how-it-works.en.md), the speed in
  [performance.en.md](performance.en.md).

What is still missing:

- 0.1.0 is the first release, there has been no wide use yet;
- ready packages are only for Linux, the plugin has not been tested on macOS;
- the plugin has not been tried on modules of Enterprise and in PyCharm;
- a known case of the cache: if a module does not import its own directory `models` while another module imports a file of
  it, an old message may stay after a change. Removing `.mypy_cache` helps.

Conclusion: the plugin is ready for daily checks of your own modules. Make it a condition for merging only for new
messages, or after the present ones have been looked through.

## Differences from `odoo_typing`

| | `om_mypy` | `odoo_typing` |
|---|---|---|
| Language of the rules | Rust; Python only connects them to mypy | Python |
| Structure of the models | the library `om_struct` | its own parser |
| License | Apache-2.0 | LGPL-3.0 |
| mypy | 2.5 | 2.1–2.4 |
| XML and CSV files | checks them | does not |
| Installation | needs a package built for your system | pure Python |
| Planted mistakes: Python | 36 of 36 | 33 of 36 |
| Planted mistakes: XML | 7 of 7 | 0 of 7 |

The author of `om_mypy` planted the mistakes, so this test may favour it a little. In Python `odoo_typing` missed an unknown
XML id with `raise_if_not_found=False`, a comparison with a key that does not exist and a field of records in a
`defaultdict`.

Speed and memory, `odoo_typing` → `om_mypy`, medians of three runs:

| | 12 own modules | `sale_stock` | 36 standard |
|---|---|---|---|
| First run, s | 12.2 → 7.0 | 18.8 → 16.4 | 86.4 → 47.2 |
| Unchanged, s | 0.82 → 0.38 | 0.88 → 0.44 | 2.49 → 1.37 |
| After a change of a file, s | 2.02 → 1.17 | 3.18 → 1.68 | 6.18 → 4.22 |
| The same on one core, processor time, s | 1.88 → 2.08 | 2.95 → 2.41 | 5.70 → 7.19 |
| Memory of the first run, MB | 261 → 368 | 315 → 497 | 808 → 998 |

The first three rows and the memory of `odoo_typing` were measured earlier on the same day, not in turns with `om_mypy`.
A part of the difference may come from the version of mypy.

`om_mypy` is faster when there are several cores, and it sees data files. `odoo_typing` needs less memory, is sometimes
faster on one core and installs without a build not only on Linux.
