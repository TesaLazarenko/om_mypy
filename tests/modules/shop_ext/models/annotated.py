# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models
from odoo.addons.shop.models.item import Item


class Annotated(models.Model):
    _name = "shop.annotated"
    _description = "Records in annotations"

    item_id = fields.Many2one("shop.item")

    def take(self, item: Item) -> None:
        # > shop:shop.item
        reveal_type(item.browse(1))
        # > int
        reveal_type(item.extra)
        item.extra = 5
        # ! Incompatible types in assignment  [assignment]
        item.extra = "x"
        self.item_id = item
        self.create({"item_id": item})
        found = self.item_id
        found = item
        found = item or found
        many = [self.item_id]
        many.append(item)
        named = {self.id: self.item_id}
        named[1] = item
        self.take(self.item_id)
        self.take(found)
        self.take(self.env["shop.item"])
        # ! Argument 1 to "take" of "Annotated" has incompatible type "Annotated"; expected "Item"  [arg-type]
        self.take(self)
