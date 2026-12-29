# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _with_far(self):
        # The module of a model that is there is there too.
        if "shop.far" in self.env:
            self.partner_id.far_note
            self.partner_id.write({"far_note": "x"})
            self.env.ref("shop_far.far")
        # ! Odoo model "res.partner" has no attribute "far_nose"  [attr-defined]
        self.partner_id.far_nose
        # ! Unknown XML id "shop.frist"; did you mean "shop.first"?  [odoo-xmlid]
        self.env.ref("shop.frist")
