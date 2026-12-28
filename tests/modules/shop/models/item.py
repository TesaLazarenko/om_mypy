# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import api, fields, models


class Mixin(models.AbstractModel):
    _name = "shop.mixin"
    _description = "Mixin"

    note = fields.Text(required=True)
    is_done = fields.Boolean()

    def mark(self) -> bool:
        # > shop.mixin
        reveal_type(self)
        self.is_done = True
        return self.is_done


class Tag(models.Model):
    _name = "shop.tag"
    _description = "Tag"

    name = fields.Char(required=True)


class Item(models.Model):
    _name = "shop.item"
    _inherit = "shop.mixin"
    _description = "Item"
    _order = "sequence, name desc"
    _rec_name = "name"

    name = fields.Char()
    code = fields.Char(required=True)
    sequence = fields.Integer()
    price = fields.Float()
    currency_id = fields.Many2one("res.currency")
    total = fields.Monetary(compute="_compute_total", store=True)
    state = fields.Selection([("draft", "Draft"), ("sold", "Sold")], required=True)
    mood = fields.Selection([("good", "Good"), ("bad", "Bad")])
    day = fields.Date()
    moment = fields.Datetime(required=True)
    text = fields.Html()
    picture = fields.Binary()
    data = fields.Json()
    partner_id = fields.Many2one("res.partner")
    parent_id = fields.Many2one("shop.item")
    child_ids = fields.One2many("shop.item", "parent_id")
    tag_ids = fields.Many2many("shop.tag")
    target = fields.Reference([("res.partner", "Partner"), ("shop.tag", "Tag")])
    country_code = fields.Char(related="partner_id.country_id.code")

    @api.depends("price", "child_ids.price")
    def _compute_total(self):
        for item in self:
            item.total = item.price + sum(item.child_ids.mapped("price"))

    def sell(self, price: float) -> bool:
        self.write({"price": price, "state": "sold"})
        return self.mark()
