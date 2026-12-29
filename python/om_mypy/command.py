# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The command `om-mypy`: mypy for modules that are not inside of Odoo.

mypy looks modules up by directories before it loads plugins, and to Odoo every module is
`odoo.addons.<name>` wherever it lies. The command makes a directory of links where that is so,
starts mypy in it and gives the messages back with the real paths.
"""

from __future__ import annotations

import json
import os
import re
import sys
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import replace
from functools import partial
from mmap import mmap
from pathlib import Path
from typing import TYPE_CHECKING

from om_mypy import __version__
from om_mypy._native import Core
from om_mypy.config import VARIABLE, ConfigError, find
from om_mypy.remembered import DATA, Known, Remembered, key_of, recall, remember

if TYPE_CHECKING:  # The first import of mypy waits for nothing else.
    from mypy.options import Options

# A section of mypy in one of its files: `[mypy]`, `[mypy-odoo.*]`, `[[tool.mypy.overrides]]`.
FOUND = re.compile(r"Found (\d+) errors? in (\d+) files? \((.*)\)\n")
SUCCESS = re.compile(r"Success: no issues found in (.*)\n")
DATA_ERROR = re.compile(rf"(?P<file>.+\.({'|'.join(DATA)})):\d+: error: ")
SECTION = re.compile(r"^\[+(tool\.)?mypy[\].-]", re.MULTILINE)
HELP = """usage: om-mypy [module ...] [-- option of mypy ...]
       om-mypy --stubs directory [module ...]

Checks modules of Odoo with mypy: the named ones, or all in the directories that `addons` in
[tool.om_mypy] of pyproject.toml lists. With --stubs, writes stubs of the models that these modules
see, for editors."""
CACHE = Path(".mypy_cache")
OPTIONS = ("--namespace-packages", "--explicit-package-bases", "--follow-imports=silent")
OWN_CONFIG = (
    "[mypy]\nplugins = om_mypy.plugin\ncheck_untyped_defs = True\nignore_missing_imports = True\n"
    "allow_redefinition = True\n"
)


def main() -> int:
    """Runs mypy; `om-mypy sale -- --strict` checks one module with an option of mypy."""
    arguments = sys.argv[1:]
    at = arguments.index("--") if "--" in arguments else len(arguments)
    asked, options = [name.rstrip("/") for name in arguments[:at]], arguments[at + 1 :]
    if "-h" in asked or "--help" in asked:
        print(HELP)
        return 0
    if "--version" in asked:
        print(f"om-mypy {__version__}")
        return 0
    if asked[:1] == ["--stubs"]:
        return _write_stubs(asked[1:])
    if strange := [name for name in asked if name.startswith("-")]:
        print(f"om-mypy: options of mypy go after `--`: om-mypy -- {strange[0]}", file=sys.stderr)
        return 2
    root = (CACHE / "om_mypy").absolute()
    is_broken = mmap(-1, 1)  # Both processes see it.
    reader, writer = os.pipe()
    if not (child := os.fork()):
        os.close(reader)
        os.dup2(writer, sys.stdout.fileno())
        os.close(writer)
        return _check(root, asked, options, is_broken)
    os.close(writer)
    try:
        _show(reader, root)
    except BrokenPipeError:  # `om-mypy | head`
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        return 1
    _, status = os.waitpid(child, 0)
    return os.waitstatus_to_exitcode(status) or is_broken[0]


def _show(reader: int, root: Path) -> None:
    """Prints what mypy writes, with the real paths."""
    wrong: list[str] = []  # The data file of every mistake in one.
    with os.fdopen(reader, encoding="utf-8") as output:
        for line in output:
            shown = _summary(_real(line, root), wrong)
            if error := DATA_ERROR.match(shown):
                wrong.append(error["file"])
            print(shown, end="", flush=True)


def _write_stubs(arguments: list[str]) -> int:
    """`om-mypy --stubs typings sale` writes what an editor needs into `typings`."""
    if not arguments or arguments[0].startswith("-"):
        print("om-mypy: --stubs needs a directory", file=sys.stderr)
        return 2
    directory, asked = Path(arguments[0]), arguments[1:]
    try:
        from om_mypy import stubs  # noqa: PLC0415

        config = find()
        core = Core(config.odoo, list(config.addons), asked)
        if unknown := sorted({*asked}.difference(core.module_names())):
            print(f"om-mypy: no module {unknown[0]!r}", file=sys.stderr)
            return 2
        own = [name for name in core.module_names() if core.is_checked(name)]
        stubs.write(core, config.odoo, directory.absolute(), asked or own)
    except (ConfigError, ValueError, OSError) as error:
        print(f"om-mypy: {error}", file=sys.stderr)
        return 2
    return 0


def _check(root: Path, asked: list[str], options: list[str], is_broken: mmap) -> int:
    """Makes the directory and becomes mypy."""
    try:
        config = replace(find(), asked=tuple(asked))
        settings = _config(root, Path(config.directory))

        # The structure is read while Python imports mypy, and fingerprints are found while mypy
        # looks for files.
        def read() -> Core:
            return Core(config.odoo, list(config.addons), asked)

        def look() -> tuple[list[object], Known | None, Core | None]:
            key = key_of(config)
            known = recall(root, key)
            return key, known, None if known else read()

        pool = ThreadPoolExecutor(1)
        looking = pool.submit(look)
        from mypy.__main__ import console_entry  # noqa: PLC0415

        from om_mypy import plugin  # noqa: PLC0415

        key, known, core = looking.result()
        if core:
            pool.submit(core.prepare)
            own, broken, unavailable = laid = core.lay_out(root)
            answers = pool.submit(remember, root, key, core, laid, asked)
        elif known:
            own, broken, unavailable = known.own, known.broken, known.unavailable
            answers = pool.submit(lambda: known)
        plugin.ready = Remembered(root, answers, read, core).as_core()
        plugin.report = partial(_report, root, answers, is_broken)
    except (ConfigError, ValueError, OSError) as error:
        print(f"om-mypy: {error}", file=sys.stderr)
        return 2
    for message in broken:
        print(_shown(message))
        is_broken[0] = 1
    every = {path.name for path in (root / "odoo" / "addons").iterdir()}
    if unknown := [name for name in asked if name not in every]:
        print(f"om-mypy: no module {unknown[0]!r}", file=sys.stderr)
        return 2
    if not (asked or own):
        print(f"om-mypy: no modules in {', '.join(config.addons)}", file=sys.stderr)
        return 2
    for name in asked or own:
        if reason := unavailable.get(name):
            print(f"om-mypy: {name} is checked only in part: {reason}", file=sys.stderr)
    packages = [part for name in asked or own for part in ("-p", f"odoo.addons.{name}")]
    os.environ["MYPYPATH"] = os.pathsep.join(filter(None, [str(root), os.environ.get("MYPYPATH")]))
    os.environ[VARIABLE] = config.dump()
    sys.argv = ["mypy", *OPTIONS, *settings, *options, *packages]
    console_entry()
    return 0


def _config(root: Path, project: Path) -> list[str]:
    """The settings of mypy: the nearest ones of the project, or a plain start with the plugin."""
    here = Path.cwd()
    for directory in (here, *here.parents):
        for name in ("mypy.ini", ".mypy.ini", "pyproject.toml", "setup.cfg"):
            file = directory / name
            text = file.read_text(encoding="utf-8") if file.is_file() else ""
            if "om_mypy.plugin" in text:
                return ["--config-file", str(file)]
            if SECTION.search(text):
                raise ConfigError(f'{file}: add "om_mypy.plugin" to plugins of mypy')
        if directory == project:
            break
    root.mkdir(parents=True, exist_ok=True)
    own = root / "mypy.ini"
    if not own.is_file() or own.read_text(encoding="utf-8") != OWN_CONFIG:
        # In one step: another command may read the file at the same time.
        new = root / f".new-{os.getpid()}.ini"
        new.write_text(OWN_CONFIG, encoding="utf-8")
        new.replace(own)
    return ["--config-file", str(own)]


def _real(line: str, root: Path) -> str:
    """The message with the path of the real file."""
    if line.startswith("{"):  # `--output=json`
        message = json.loads(line)
        message["file"] = _real(f"{message['file']}:", root)[:-1]
        return json.dumps(message) + "\n"
    path, colon, rest = line.partition(":")
    file = Path(path)
    if not colon or not (file.is_absolute() or file.exists()):
        return line
    try:
        inside = file.absolute().relative_to(root / "odoo" / "addons")
    except ValueError:
        return line
    real = (root / "odoo" / "addons" / inside.parts[0]).resolve().joinpath(*inside.parts[1:])
    return _shown(f"{real}{colon}{rest}")


def _report(root: Path, answers: Future[Known], is_broken: mmap, options: Options) -> None:
    """Shows the mistakes in data files, as the settings of mypy want."""
    for module, file, line, code, message in answers.result().mistakes:
        settings = options.clone_for_module(f"odoo.addons.{module}")
        if settings.ignore_errors or code in {one.code for one in settings.disabled_error_codes}:
            continue
        is_broken[0] = 1
        path = _shown(str((root / "odoo" / "addons" / module).resolve() / file))
        if options.output == "json":
            place = {"file": path, "line": line, "column": 0, "end_line": line, "end_column": 0}
            about = {"message": message, "hint": None, "code": code, "severity": "error"}
            print(json.dumps(place | about))
        else:
            print(f"{path}:{line}: error: {message}  [{code}]")
    sys.stdout.flush()


def _summary(line: str, wrong: list[str]) -> str:
    """The last line of mypy with the mistakes in data files."""
    if wrong and (found := FOUND.fullmatch(line)):
        errors, files, checked = int(found[1]), int(found[2]), found[3]
    elif wrong and (found := SUCCESS.fullmatch(line)):
        errors, files, checked = 0, 0, f"checked {found[1]}"
    else:
        return line
    errors, files = errors + len(wrong), files + len(set(wrong))
    several = "s" * (errors != 1), "s" * (files != 1)
    return f"Found {errors} error{several[0]} in {files} file{several[1]} ({checked})\n"


def _shown(message: str) -> str:
    """The message with a path from here when the file is below."""
    return message.removeprefix(f"{Path.cwd()}{os.sep}")


if __name__ == "__main__":
    sys.exit(main())
