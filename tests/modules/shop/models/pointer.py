# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Pointer(models.Model):
    _name = "shop.pointer"
    _description = "Pointer"

    res_model = fields.Char()
    res_id = fields.Many2oneReference(model_field="res_model")

    def _point(self, item):
        # Odoo takes the id of a record itself.
        self.res_id = item.id
        self.res_id = self.env["shop.item"].browse(1)
        self.write({"res_id": self.env["shop.item"].browse(1)})
        self.create([{"res_model": "shop.item", "res_id": self.env["shop.item"].browse(1)}])
        # ! Field "res_id" of Odoo model "shop.pointer" is many2one_reference and does not take "list[Any]"  [odoo-value]
        self.write({"res_id": [1]})
        # > int
        reveal_type(self.res_id)
