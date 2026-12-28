# om_mypy

[Українська](README.md) | English

A mypy plugin for Odoo modules. **State: a skeleton.** mypy loads it, but it has no rules yet.

The work is divided between three parts:

| Part | What it does |
|---|---|
| mypy | infers and checks types |
| `om_struct` | knows the structure: what a model consists of, its fields and methods, what a module sees |
| `om_mypy` | gives mypy this structure; the rules are in `src/` in Rust, `python/` only connects them to mypy |

## Development

It needs Rust, `uv` and the project `om_struct` in the directory `../odoo_module_structure`.

```bash
uv run pytest
```

License: Apache-2.0.
