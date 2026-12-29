# Speed of `om_mypy`

[Українська](performance.md) | **English**

Measurements of 2026-12-28: the time and the memory that a check of Odoo 18 modules takes.

## What was compared

| Name in the tables | What it is |
|---|---|
| Python | the predecessor `odoo_typing` in pure Python (commit `0c068a8`), mypy 2.4.1 |
| 0.3.3 | `om_mypy` with `om_struct` 0.3.3 (commit `3bf9016`), mypy 2.5.0 |
| 0.3.4 | `om_mypy` with `om_struct` 0.3.4, mypy 2.5.0 |

Sets of modules:

- **12 own** – an application project of 12 modules on Odoo 18, 270 files;
- **`sale_stock`** – one standard module, 48 files;
- **36 standard** – `sale`, `account`, `stock`, `mrp`, `website`, `point_of_sale` and others, 2831 files.

Scenarios:

- **first run** – without the caches of mypy and of the plugin (the disk cache of the system stays warm);
- **unchanged** – the run again;
- **after a change** – a new function is appended to one file of a model.

Python 3.12.3, a container with 14 cores (AMD Ryzen 7 6800H). The numbers are medians: of 5 runs for 12 own and
`sale_stock`, of 3 for 36 standard.

## Time, seconds

| Set | Scenario | Python | 0.3.3 | 0.3.4 |
|---|---|---|---|---|
| 12 own | first run | 9.49 | 5.64 | 5.42 |
| | unchanged | 0.64 | 0.34 | 0.34 |
| | after a change | 1.67 | 1.17 | 0.94 |
| `sale_stock` | first run | 15.67 | 13.31 | 13.70 |
| | unchanged | 0.74 | 0.35 | 0.35 |
| | after a change | 2.71 | 1.41 | 1.34 |
| 36 standard | first run | 68.05 | 37.60 | 37.52 |
| | unchanged | 1.92 | 1.35 | 1.31 |
| | after a change | 4.71 | 3.80 | 3.25 |

- **Against Python** `om_mypy` 0.3.4 is 1.1–1.8 times faster on the first run and 1.4–2.1 times on later ones.
- **0.3.4 against 0.3.3:** after a change of a file it is 20 % faster (12 own) and 14 % (36 standard). On the first run
  and on an unchanged one the difference is within the noise of the measurements.

## Memory, MB (the peak of a run)

| Set | Scenario | Python | 0.3.3 | 0.3.4 |
|---|---|---|---|---|
| 12 own | first run | 260 | 372 | 343 |
| | after a change | 124 | 201 | 177 |
| `sale_stock` | first run | 319 | 507 | 478 |
| | after a change | 160 | 227 | 203 |
| 36 standard | first run | 808 | 937 | 909 |
| | after a change | 234 | 360 | 330 |

0.3.4 takes 3–12 % less memory than 0.3.3, but more than Python.

## On one core

`om_mypy` reads Odoo on several cores, `odoo_typing` on one. The same check held on one core, processor time in seconds
(other programs loaded the machine during these runs, so the time of the clock is of no use):

| Set | Scenario | Python | 0.3.3 | 0.3.4 |
|---|---|---|---|---|
| 12 own | first run | 9.39 | 6.53 | 6.41 |
| | after a change | 1.53 | 1.76 | 1.62 |
| `sale_stock` | first run | 15.11 | 15.80 | 14.92 |
| | after a change | 2.42 | 2.19 | 2.01 |
| 36 standard | first run | 66.58 | 40.81 | 39.77 |
| | after a change | 4.71 | 5.99 | 5.64 |

Without more cores these versions mostly lost after a change: on 12 own and 36 standard they are 6–27 % slower than
`odoo_typing`. After a change of any file `om_mypy` derives everything again, while `odoo_typing` keeps what it has read
on disk and reads only the changed module again.

### Without the repeated work

`om_mypy` still takes nothing from the last run, but within one run it no longer does the same twice. A run after a
change, processor time on one core, seconds (medians of 13, 9 and 5 runs, the variants took turns; a separate series, so
the columns Python and "before" differ a little from those above):

| Set | Python | before | after | after / Python |
|---|---|---|---|---|
| 12 own | 1.70 | 1.72 | 1.64 | 0.95 |
| `sale_stock` | 2.63 | 2.09 | 2.04 | 0.78 |
| 36 standard | 5.00 | 5.80 | 4.49 | 0.90 |

Where the time goes, seconds:

| Step | 12 own, before | after | 36 standard, before | after |
|---|---|---|---|---|
| read Odoo and the modules | 0.47 | 0.46 | 0.44 | 0.44 |
| fingerprints of the modules for the cache of mypy | 0.21 | 0.16 | 1.46 | 0.86 |
| check XML and CSV | 0.00 | 0.00 | 0.75 | 0.16 |
| look whether files have changed (also in an unchanged run) | 0.16 | 0.13 | 0.16 | 0.12 |

- The files of a module that may create records in code are read once, not for each unknown XML id.
- The search for changes and records passes over `static/src`, `static/lib`, `static/tests` and `static/description`:
  they are almost half of the directories of Odoo. Files in them that the manifest lists are read.
- On all 14 cores a run after a change is faster too: by 13 % for 36 standard (3.14 → 2.74 s) and by 2 % for the others.
- 36 standard need 21 MB more memory (356 against 335), the other sets as much as before.
- The messages are the same on all three sets.

On 12 own the advantage is small: reading all of Odoo and mypy itself take most of the time there. Also, mypy with
`om_mypy` reads the whole module of the changed file again (36 standard: 76 files against 50): without the dependency on
its own package the next run loses errors, so it stays.

## `om_struct` 0.3.6 against 0.3.4

Measurements of 2026-12-29 with the same code of the plugin. This is a separate series, so its numbers cannot be compared
with the tables above. Medians: 5 runs for 12 own and 3 for the others; on one core 9, 7 and 7 runs, the variants took turns.

| Set | Scenario | 0.3.4 | 0.3.6 |
|---|---|---|---|
| 12 own | first run, s | 6.92 | 6.90 |
| | after a change, s | 1.16 | 1.13 |
| | after a change on one core, processor time, s | 2.07 | 2.03 |
| `sale_stock` | first run, s | 16.19 | 16.21 |
| | after a change, s | 1.60 | 1.59 |
| | after a change on one core, processor time, s | 2.53 | 2.48 |
| 36 standard | first run, s | 45.13 | 44.69 |
| | after a change, s | 3.70 | 3.60 |
| | after a change on one core, processor time, s | 5.53 | 5.36 |

- On one core a run after a change is 2–3 % faster. On all cores the difference is close to the error of measurement, an
  unchanged run takes the same.
- In `dmypy` reading the structure again after a change of a file now takes 35 ms instead of 90 (36 standard): `om_struct`
  runs only the affected files again. This does not help a usual run, which starts from nothing each time.
- The first run needs 1–2 % more memory; after a change 36 standard need 367 MB against 350.
- The messages are the same on all three sets. So are all 3.6 million answers of the core about models, fields and data
  files of all modules of Odoo 17–20.

## The rules moved to Rust

Measurements of 2026-12-29: the plugin before (commit `a737f20`) and after the analysis of code, the checks of calls and the
rules of types moved from Python to Rust. A separate series, the variants took turns. Medians of 3 runs, for the first runs
and changes of 36 standard of 2.

| Set | Scenario | before | after |
|---|---|---|---|
| 12 власних | first run, s | 7.01 | 6.67 |
| | after a change, s | 1.15 | 1.17 |
| | after a change on one core, processor time, s | 2.09 | 2.07 |
| | memory of the first run, MB | 368 | 366 |
| | calls into Rust after a change | 1715 | 2365 |
| `sale_stock` | first run, s | 16.34 | 15.66 |
| | after a change, s | 1.59 | 1.56 |
| | after a change on one core, processor time, s | 2.42 | 2.38 |
| | memory of the first run, MB | 498 | 502 |
| 36 стандартних | first run, s | 48.35 | 45.05 |
| | after a change, s | 4.19 | 4.14 |
| | after a change on one core, processor time, s | 7.20 | 7.19 |
| | memory of the first run, MB | 999 | 1006 |
| | calls into Rust after a change | 17695 | 6361 |

- The first run is 4–7 % faster. After a change the difference is within the noise: there the time goes to reading Odoo and
  to mypy itself.
- On 12 own there are more calls than before, because Rust now also chooses the function for each name, once for each.
  The whole choice takes about 2 ms.
- The messages are the same on these sets and on 28 thousand more files of the standard modules of Odoo 18–20.

## How to read the comparison with Python

- **They do not check the same.** The number of errors: 12 own – 103 against 105, `sale_stock` – 11 against 22,
  36 standard – 1217 against 2251. On the big set these are different amounts of work. Only `om_mypy` checks XML and
  CSV. 0.3.3 and 0.3.4 gave the same output on all sets.
- **The versions of mypy differ**, as `odoo_typing` does not support 2.5. mypy 2.5.0 itself without plugins is 6–15 %
  faster than 2.4.1 (36 standard: 34.9 against 40.8 s).
