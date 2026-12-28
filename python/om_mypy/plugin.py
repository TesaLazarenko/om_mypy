# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

"""The entry point of mypy: `plugins = ["om_mypy.plugin"]`."""

from mypy.plugin import Plugin


class OdooPlugin(Plugin):
    """Passes the questions of mypy to the core. It answers nothing yet."""


def plugin(version: str) -> type[Plugin]:
    """Called by mypy with its own version."""
    return OdooPlugin
