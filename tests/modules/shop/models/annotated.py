# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from __future__ import annotations

from typing import TYPE_CHECKING

from odoo import fields, models

if TYPE_CHECKING:
    from .item import Item


class Annotated(models.Model):
    _name = "shop.annotated"
    _description = "Annotated"

    item_id: Item = fields.Many2one("shop.item")
    title: str = fields.Char()
    mood: str = fields.Selection([("good", "Good"), ("bad", "Bad")])
    data: dict[str, int] = fields.Json()

    def _assign(self):
        self.item_id = False
        self.item_id = self.item_id.id
        self.item_id = self.env["shop.item"]
        self.title = False
        self.mood = "good"
        # ! "sad" is not a key of the selection "mood" (good, bad)  [odoo-value]
        self.mood = "sad"
        # ! Incompatible types in assignment (expression has type "Tag", variable has type "Item | int | list[Any] | tuple[Any, ...] | bool | None")  [assignment]
        self.item_id = self.env["shop.tag"]
        # ! Incompatible types in assignment (expression has type "str", variable has type "dict[str, int]")  [assignment]
        self.data = "x"

    def _read(self):
        # > str
        reveal_type(self.title)
        # > dict[str, int]
        reveal_type(self.data)
        return self.item_id.price
