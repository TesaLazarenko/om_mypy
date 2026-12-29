# Quality: false messages and maturity

[Українська](quality.md) | **English**

As of 2026-12-29: `om_mypy` 0.1.0 with mypy 2.5.0. The code: 36 standard modules of Odoo 18 with their tests. This is
mature code of others with few plain mistakes, so the share of false messages is rather higher here than in new code.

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

There are 1479 of them. Of a random sample of 100 messages:

| Right | Strictness | False |
|---|---|---|
| 14 | 73 | 13 |

The error of such a sample is about ±7 in 100. One reader judged them, the one who develops `om_mypy`; the line between
strictness and false is a matter of convention in places.

Most messages are the strictness of mypy itself: `False` in optional fields and requests for annotations. To see mostly
mistakes about Odoo, look at the codes `odoo-…` and `attr-defined`, or switch off what you do not need, for example
`disable_error_code = ["var-annotated"]`.

## Maturity

What is there:

- tests on Odoo 17, 18, 19 and 20, in the usual and the strict mode; after each of 25 kinds of changes the cache gives the
  same answer as a clean run;
- the standard modules of four versions and 763 modules of OCA for 18.0 were checked in full without a crash;
- the plugin finds all 43 mistakes planted into a trial module (36 in Python, 7 in XML); the author of `om_mypy` made
  them up;
- the same tests pass on GitHub after every change of code, and every release tests the ready packages for Linux on x86-64 and ARM;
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
