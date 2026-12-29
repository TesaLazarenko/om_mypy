# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from collections import defaultdict

from odoo import models
from odoo.tools import OrderedSet


Nested = list["Nested"]


def nested() -> Nested:
    return []


def zeros() -> dict[str, float]:
    return {"amount": 0.0}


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

    def _known(self):
        by_id = defaultdict(lambda: self.env["shop.item"], {item.id: item for item in self})
        # ! Invalid index type "str" for "defaultdict[int, Item]"; expected type "int"  [index]
        by_id["x"] = self
        names = defaultdict(dict[int, str])
        # > collections.defaultdict[Any, dict[int, str]]
        reveal_type(names)
        numbered = defaultdict(lambda: {1: "x"})
        # > collections.defaultdict[Any, dict[int, str]]
        reveal_type(numbered)
        return by_id, names, numbered

    def _empty_values(self):
        last = defaultdict(lambda: False)
        found = defaultdict(lambda: None)
        ends = defaultdict(lambda: [None, None])
        for item in self:
            last[item.partner_id] = item
            found[item.partner_id] = item
            ends[item.partner_id][0] = item.day
        return last, found, ends

    def _of_itself(self):
        found = defaultdict(lambda: nested())
        return found

    def _sums(self):
        totals = defaultdict(float)
        # > collections.defaultdict[Any, float]
        reveal_type(totals)
        counts = defaultdict(int)
        # > collections.defaultdict[Any, Any]
        reveal_type(counts)
        amounts = defaultdict(zeros)
        # > collections.defaultdict[Any, dict[str, float]]
        reveal_type(amounts)
        ordered = defaultdict(OrderedSet)
        nested = defaultdict(dict)
        nested[self.partner_id][self.name] = self
        records = defaultdict(self.browse)
        for item in self:
            totals[item.partner_id] += item.price
            ordered[item.partner_id].add(item.id)
            records[item.partner_id] |= item
        return totals, ordered, nested, records

    def _ordered(self):
        found = OrderedSet()
        for item in self:
            found.add(item.id)
        return self.browse(found)
