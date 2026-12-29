# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _imagine(self):
        self.new({"partner_id": {"name": "x"}})
        self.new({"child_ids": [(0, 0, {"partner_id": {"name": "x"}})]})
        # ! Odoo model "res.partner" has no field "nmae"; did you mean "name"?  [odoo-field]
        self.new({"partner_id": {"nmae": "x"}})
        # ! Field "partner_id" of Odoo model "shop.item" is many2one and does not take "dict[Any, Any]"  [odoo-value]
        self.create([{"partner_id": {"name": "x"}}])
