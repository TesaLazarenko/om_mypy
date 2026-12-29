# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _without_far(self):
        # ! Odoo model "res.partner" has no attribute "far_note"  [attr-defined]
        self.partner_id.far_note
        # ! XML id "shop_far.far" belongs to the module "shop_far", which is not among the dependencies of "shop"  [odoo-depends]
        self.env.ref("shop_far.far")
