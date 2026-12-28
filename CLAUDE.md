# Idea
- Minimal: mypy does the main work, `om_struct` gives it the structure of Odoo models.
- Rules and decisions are written in Rust (`src/`). Python (`python/om_mypy/`) only connects them to mypy.
- Do not copy code from `odoo_typing` or Odoo: they are LGPL, this project is Apache-2.0.

# Completeness
- A need that we take on is closed in full: no reduced "first version", nothing put off for later, nothing knowingly
  left half done. Stages of a plan give only the order of work.
- What really cannot be done is said openly, with the reason.

# Git
- Never push without the user's explicit request: no branches, no tags, no forced updates. A request covers only that
  one push; ask again for the next one.
- Commits and local tags are allowed without asking. Say in the report that they are not pushed.

# Code
- Limits and lints are in `clippy.toml`, `rustfmt.toml` and `[lints]` of `Cargo.toml`. Before a commit run
  `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `uv run pytest`.
- An exception to a lint needs a reason: `#[expect(clippy::..., reason = "...")]`.
- Few comments: a comment usually hides a design problem, so fix the name, the type or the structure instead. A short
  docstring that says what a function does is fine.
- No code for theoretical cases: mention such a case and change the code only if the user says so.
- Every source file starts with the two lines of copyright and SPDX license.
- `README.md` is Ukrainian and the main one, `README.en.md` is its English copy: change both together.
