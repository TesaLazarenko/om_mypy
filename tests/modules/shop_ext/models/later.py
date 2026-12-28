# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Item(models.Model):
    _inherit = "shop.item"

    even_later = fields.Integer()


class Mixin(models.AbstractModel):
    _inherit = "shop.mixin"

    mixed = fields.Char(required=True)


class Tag(models.Model):
    _name = "shop.tag"
    _inherit = ["shop.tag", "shop.mixin"]

    def _mixed(self):
        # > str
        reveal_type(self.mixed)
        # > str
        reveal_type(self.env["shop.item"].mixed)
        # > str
        reveal_type(self.note)
