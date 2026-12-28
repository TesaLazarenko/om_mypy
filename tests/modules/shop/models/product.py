# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Template(models.Model):
    _name = "shop.template"
    _description = "Template"

    title = fields.Char(required=True)
    weight = fields.Float()

    def weigh(self) -> float:
        return self.weight


class Product(models.Model):
    _name = "shop.product"
    _inherits = {"shop.template": "template_id"}
    _description = "Product"

    template_id = fields.Many2one("shop.template", required=True, ondelete="cascade")

    def _check(self):
        # `_inherits` gives the fields of the template, but not its methods.
        # > str
        reveal_type(self.title)
        # > float
        reveal_type(self.weight)
        # > shop.template
        reveal_type(self.template_id)
        self.title = "new"
        # ! Odoo model "shop.product" has no attribute "weigh"  [attr-defined]
        self.weigh()
        self.create({"title": "x", "weight": 2.5})
