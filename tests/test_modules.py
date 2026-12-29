# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""mypy answers for every line of `modules` what the comments above the line say.

`# > type` is the type of `reveal_type`, `# ! message  [code]` is an error; the message may be only
the beginning. Numbers before the sign name the versions of Odoo that the comment is for. A model
stands for its class; the module is named when it is not the module of the file.
"""

from __future__ import annotations

import re
from collections.abc import Iterator
from pathlib import Path

import pytest

from conftest import VERSIONS, Project
from om_mypy._native import Core

COMMENT = re.compile(
    r"\s*(#|<!--) (?P<versions>(?:\d\d )*)(?P<sign>[>!]) (?P<text>.*?)(?P<end> -->)?"
)
MESSAGE = re.compile(r"(?P<file>[^:]+):(?P<line>\d+): (?:error|note): (?P<text>.*)")
REVEALED = re.compile(r'Revealed type is "(.*)"')
CLASS = re.compile(r"odoo\.addons\.(\w+)[\w.]*")

Answers = dict[tuple[str, int], list[str]]


def expected(root: Path, version: str) -> Answers:
    """The comments of all files, by the lines that they are about."""
    found: Answers = {
        # Neither a table nor a file that is not there can have comments.
        ("shop/data/shop.tag.csv", 1): [
            '! Odoo model "shop.tag" has no field "colour"  [odoo-field]'
        ],
        ("shop/data/shop.item.csv", 3): [
            '! Unknown XML id "base.main_partnre"; did you mean "base.main_partner"?  [odoo-xmlid]'
        ],
        ("shop/data/gone.xml", 1): [
            "! The manifest lists this file, but there is none  [odoo-data]"
        ],
    }
    for path in sorted([*root.glob("shop*/**/*.py"), *root.glob("shop*/**/*.xml")]):
        for number, answers in commented(path, version):
            found[str(path.relative_to(root)), number] = answers
    return found


def commented(path: Path, version: str) -> Iterator[tuple[int, list[str]]]:
    """The lines of a file that have comments above them, with what these say."""
    waiting: list[str] = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if comment := COMMENT.fullmatch(line):
            versions = comment["versions"].split()
            if not versions or version[:2] in versions:
                waiting.append(f"{comment['sign']} {comment['text']}")
        elif waiting and not line.strip().startswith("#"):
            yield number, waiting
            waiting = []


def given(project: Project, output: str) -> Answers:
    """The answers of mypy, written like the comments."""
    core = Core(str(project.odoo), [str(project.root)], [])
    found: Answers = {}
    for line in output.splitlines():
        message = MESSAGE.fullmatch(line)
        if message is None:
            continue
        own = message["file"].partition("/")[0]

        def model(match: re.Match[str], own: str = own) -> str:
            name = core.model_of(match[0]) or match[0]
            return name if match[1] == own else f"{match[1]}:{name}"

        if revealed := REVEALED.fullmatch(message["text"]):
            text = re.sub(r"odoo\.(orm\.)?models\.BaseModel", "BaseModel", revealed[1])
            answer = f"> {CLASS.sub(model, text)}"
        else:
            answer = f"! {message['text']}"
        found.setdefault((message["file"], int(message["line"])), []).append(answer)
    return found


def matches(wanted: str, answer: str) -> bool:
    """Whether the answer is the wanted one; an error may say more than the comment."""
    if wanted.startswith("!"):
        text, _, code = wanted.partition("  [")
        return answer.startswith(text) and answer.endswith(f"  [{code}")
    return wanted == answer


@pytest.mark.parametrize("version", VERSIONS)
def test_modules(projects: dict[str, tuple[Project, str]], version: str) -> None:
    project, output = projects[version]
    wanted, answers = expected(project.root, version), given(project, output)
    assert len(wanted) > 100, output
    wrong = []
    for place in sorted(wanted.keys() | answers.keys()):
        mine, theirs = sorted(wanted.get(place, [])), sorted(answers.get(place, []))
        if len(mine) != len(theirs) or not all(map(matches, mine, theirs)):
            wrong.append(f"{place[0]}:{place[1]}\n  wanted {mine}\n  given  {theirs}")
    assert not wrong, "\n".join([*wrong, output.splitlines()[-1]])
