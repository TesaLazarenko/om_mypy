# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models
from odoo.tools import frozendict

SIZES = frozendict({"small": 1, "large": 2})


class Item(models.Model):
    _inherit = "shop.item"

    def _sizes(self):
        # 17 > Any
        # 18 19 20 > int
        reveal_type(SIZES["small"])
        # 17 > Any | None
        # 18 19 20 > int | None
        reveal_type(SIZES.get("small"))
        # 17 > dict[Any, Any]
        # 18 19 20 > dict[str, int]
        reveal_type({**SIZES, "huge": 3})
        # 17 > dict[Any, Any]
        # 18 19 20 > dict[str, int]
        reveal_type(dict(SIZES))
        # 20 ! Unsupported target for indexed assignment ("frozendict[str, int]")  [index]
        SIZES["small"] = 0
        return {frozendict(one=1): len(SIZES)}
