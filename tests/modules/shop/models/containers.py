# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from collections import defaultdict

from odoo import models
from odoo.tools import OrderedSet


class Item(models.Model):
    _inherit = "shop.item"

    def _by_partner(self):
        items = defaultdict(lambda: self.env["shop.item"])
        for item in self:
            items[item.partner_id] |= item
        for found in items.values():
            # > shop.item
            reveal_type(found)
            # ! Odoo model "shop.item" has no attribute "nmae"  [attr-defined]
            found.nmae  # noqa: B018
        return items

    def _nested(self):
        names = defaultdict(lambda: defaultdict(list))
        totals = defaultdict(lambda: 0)
        for item in self:
            names[item.partner_id][item.state].append(item.name)
            totals[item.id] += item.price
        return names, totals

    def _learned(self):
        names = defaultdict(list)
        for item in self:
            names[item.id].append(item.sequence)
        # > collections.defaultdict[int, list[int]]
        reveal_type(names)
        return names

    def _ordered(self):
        found = OrderedSet()
        for item in self:
            found.add(item.id)
        return self.browse(found)
