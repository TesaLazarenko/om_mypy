# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _groups(self):
        # > list[tuple[base:res.partner, int]]
        reveal_type(self._read_group([], ["partner_id"], ["__count"]))
        # > list[tuple[str, float, shop.item]]
        reveal_type(self._read_group([], ["state"], ["price:sum", "id:recordset"]))
        # > list[tuple[shop.tag, Any]]
        reveal_type(self._read_group([], ["tag_ids"], ["code:array_agg"]))
        # > list[tuple[float, bool, int]]
        reveal_type(self._read_group([], [], ["price:avg", "is_done:bool_or", "code:count"]))
        for partner, total in self._read_group([], ["partner_id"], ["price:sum"]):
            partner.name = str(total)
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self._read_group([], ["nope"], [])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self._read_group([], [], ["nope:sum"])
        self._read_group([], ["day:month", "day:week"], ["price:max"], order="day:month DESC")
        # ! _read_group has no function "summ"  [odoo-value]
        self._read_group([], [], ["price:summ"])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self._read_group([], ["state"], ["price:sum"], order="price:sum DESC, nope")
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        self._read_group([("nope", "=", 1)], ["state"])
        # ! Need more than 2 values to unpack (3 expected)  [misc]
        for _state, _count, _more in self._read_group([], ["state"], ["__count"]):
            pass
