# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _redefined(self):
        found = self.partner_id
        # ! Odoo model "res.partner" has no attribute "price"  [attr-defined]
        found.price
        found = self.env["shop.item"].search([])
        found.price
        # ! Odoo model "shop.item" has no attribute "prcie"; did you mean "price"?  [attr-defined]
        found.prcie
        return found
