# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _of_an_absent_module(self):
        # Nobody but the module that is not here can tell what it has.
        if self.env["ir.module.module"]._get("shop_enterprise").state == "installed":
            self.env["enterprise.thing"].search([])
            self.partner_id.enterprise_grade
            self.partner_id.write({"enterprise_grade": "x"})
        # ! Odoo model "res.partner" has no attribute "emial"; did you mean "email"?  [attr-defined]
        self.partner_id.emial
        # ! Odoo model "res.partner" has no field "emial"; did you mean "email"?  [odoo-field]
        self.partner_id.write({"emial": "x"})
        # ! Unknown Odoo model "shop.itme"; did you mean "shop.item"?  [odoo-model]
        self.env["shop.itme"]
