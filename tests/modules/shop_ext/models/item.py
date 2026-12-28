# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Item(models.Model):
    _inherit = "shop.item"

    extra = fields.Integer()
    state = fields.Selection(selection_add=[("lost", "Lost")], ondelete={"lost": "cascade"})

    def sell(self, price: float) -> bool:
        # > shop.item
        reveal_type(self)
        # > int
        reveal_type(self.extra)
        # > shop:shop.item
        reveal_type(self.child_ids)
        # > int
        reveal_type(self.parent_id.extra)
        # > list[int]
        reveal_type(self.child_ids.mapped("extra"))
        # > int
        reveal_type(self.even_later)
        self.state = "lost"
        # ! "won" is not a key of the selection "state" (draft, sold, lost)  [odoo-value]
        self.state = "won"
        # > bool
        reveal_type(super().sell(price))
        # ! Too many arguments for "sell" of "Item"  [call-arg]
        super().sell(price, 1)
        self.tag_ids.color = 1
        self.env["shop.order"].create({"name": "x", "lines": 1})
        return self.tag_ids.colour()


class Tag(models.Model):
    _inherit = "shop.tag"

    color = fields.Integer()

    def colour(self) -> bool:
        return bool(self.color)
