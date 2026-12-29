# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _of_a_module_that_is_searched(self):
        if self.env["ir.module.module"].search([("name", "=", "shop_ext")]):
            self.extra
        if self.env.ref("base.module_shop_far").state == "installed":
            self.env["shop.far"].search([])
