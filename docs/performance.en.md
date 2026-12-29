# Speed of `om_mypy`

[Українська](performance.md) | **English**

The time and the memory that a check of Odoo 18 modules takes with the plugin 0.1.0 and mypy 2.5.0.

| What was checked | First run | Unchanged | After a change of a file |
|---|---|---|---|
| a project of 12 modules, 270 files | 6.6 s, 370 MB | 0.4 s, 66 MB | 1.1 s, 206 MB |
| `sale_stock`, 48 files | 15.6 s, 498 MB | 0.4 s, 80 MB | 1.6 s, 213 MB |
| 36 standard modules, 2831 files | 44.7 s, 1014 MB | 1.4 s, 135 MB | 4.1 s, 415 MB |

- **The first run** is the longest, as mypy reads Odoo and all dependencies of the modules. So it takes longer for
  `sale_stock` alone than for a project with fewer dependencies.
- **Unchanged**: the result comes from the cache in `.mypy_cache`.
- **After a change of a file** mypy checks again only what the change touches, while the plugin reads the structure of Odoo
  anew.
- **A weaker machine** needs more time: Odoo is read on several cores.

Measured on 2026-12-29 on Linux, Python 3.12, 14 cores of AMD Ryzen 7 6800H. The numbers are medians of three runs, the
memory is the peak of a run. The caches of mypy and of the plugin were removed before the first run.
