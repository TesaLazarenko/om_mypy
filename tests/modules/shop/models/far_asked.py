# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _asks_for_a_field(self):
        # The module of the field that the file asks for gives the method too.
        if hasattr(self.partner_id, "far_code"):
            self.partner_id.far_check()
            self.mapped("partner_id.far_code")
            # ! Odoo model "res.partner" has no field "far_cdoe"  [odoo-field]
            self.mapped("partner_id.far_cdoe")

    def _far_key(self):
        self.env["res.partner"].search([("type", "=", "far")])
        # ! "fra" is not a key of the selection "type" (contact,  [odoo-domain]
        self.env["res.partner"].search([("type", "=", "fra")])
        # ! "far" is not a key of the selection "type" (contact,  [odoo-value]
        self.partner_id.type = "far"
        # ! "fra" is not a key of the selection "type" (contact,  [odoo-value]
        if self.partner_id.type == "fra":
            return False
        return self.partner_id.type == "far"
