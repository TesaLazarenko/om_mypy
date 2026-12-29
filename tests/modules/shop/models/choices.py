# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Choices(models.Model):
    _name = "shop.choices"
    _description = "Choices"

    item_id = fields.Many2one("shop.item", ondelete="cascade")
    # ! "cascad" is not a value of "ondelete" (cascade, restrict, set null)  [odoo-value]
    other_id = fields.Many2one("shop.item", ondelete="cascad")
    # ! "set null" is not a value of "ondelete" (cascade, restrict)  [odoo-value]
    item_ids = fields.Many2many("shop.item", ondelete="set null")
    # 17 ! Fields have no parameter "aggregator"  [odoo-field]
    price = fields.Float(aggregator="avg")
    # ! "average" is not a value of "aggregator" (array_agg,  [odoo-value]
    # 17 ! Fields have no parameter "aggregator"  [odoo-field]
    cost = fields.Float(aggregator="average")
    state = fields.Selection([("new", "New"), ("old", "Old")], default="new")
    # ! "odl" is not a key of the selection "mood" (new, old)  [odoo-value]
    mood = fields.Selection([("new", "New"), ("old", "Old")], default="odl")

    note = fields.Char(index=True, copy=False, help="A note")
    # ! Fields have no parameter "requierd"; did you mean "required"?  [odoo-field]
    text = fields.Char(requierd=True)

    def _given(self):
        return self.env.context.get("default_read_by_code")

    def _open(self):
        return {
            "type": "ir.actions.act_window",
            # ! Unknown Odoo model "shop.itme"; did you mean "shop.item"?  [odoo-model]
            "res_model": "shop.itme",
        }

    def _open_known(self):
        return {"type": "ir.actions.act_window", "res_model": "shop.item", "name": "shop.itme"}
