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

Without more cores the advantage after a change mostly goes away: on 12 own and 36 standard `om_mypy` is then 6–20 %
slower than `odoo_typing`.

The reason: after a change of any file `om_mypy` derives everything again. Processor time on one core, seconds:

| Step | 12 own | 36 standard |
|---|---|---|
| read Odoo and the modules | 0.45 | 0.43 |
| fingerprints of the modules for the cache of mypy | 0.19 | 1.45 |
| check XML and CSV | 0.00 | 0.75 |
| look whether files have changed (also in an unchanged run) | 0.16 | 0.16 |

`odoo_typing` instead keeps what it has read on disk and reads only the changed module again. Also, mypy with `om_mypy`
reads the whole module of the changed file again (36 standard: 76 files against 50): without the dependency on its own
package the next run loses errors, so it stays.

## How to read the comparison with Python

- **They do not check the same.** The number of errors: 12 own – 103 against 105, `sale_stock` – 11 against 22,
  36 standard – 1217 against 2251. On the big set these are different amounts of work. Only `om_mypy` checks XML and
  CSV. 0.3.3 and 0.3.4 gave the same output on all sets.
- **The versions of mypy differ**, as `odoo_typing` does not support 2.5. mypy 2.5.0 itself without plugins is 6–15 %
  faster than 2.4.1 (36 standard: 34.9 against 40.8 s).
