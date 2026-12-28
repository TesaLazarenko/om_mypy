# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _of_a_module(self):
        # The file asks whether the module of these fields is there.
        if self.env["ir.module.module"]._get("shop_ext").state == "installed":
            self.extra
            self.write({"extra": 1})
