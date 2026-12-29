# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _with_far(self):
        # So is the module of a record.
        if self.env.ref("shop_far.group", raise_if_not_found=False):
            self.partner_id.far_note
            self.env.ref("shop_far.far")
            self.env["shop.far"].search([])
        # ! Unknown XML id "shop.gone"  [odoo-xmlid]
        if self.env.ref("shop.gone", False):
            # ! Unknown XML id "shop.frist"; did you mean "shop.first"?  [odoo-xmlid]
            self.env.ref("shop.frist")
