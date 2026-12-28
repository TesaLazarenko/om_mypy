# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from typing import NamedTuple

from odoo import fields, models


class Row(NamedTuple):
    item: "Declared"
    amount: fields.Float


class Declared(models.Model):
    _name = "shop.declared"
    _description = "Declared"
    _table_query = None

    item_id = fields.Many2one("shop.item")

    def _annotated(self, item: "Declared", others: list["Declared"]) -> "Declared":
        # > shop.declared
        reveal_type(item)
        # > shop.declared
        reveal_type(others[0])
        # Any module can add a field to the class in the annotation.
        # > str | Literal[False]
        reveal_type(item.item_id.added_later)
        return item


class Computed(models.Model):
    _inherit = "shop.declared"

    @property
    def _table_query(self):
        return "SELECT 1"

    @property
    def _order(self):
        return "id"
