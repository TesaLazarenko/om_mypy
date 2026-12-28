# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _optional(self):
        # A file that asks whether something is there may use it.
        if "shop.far" in self.env:
            self.env["shop.far"].search([("anything", "=", 1)])
        if "extra" in self._fields:
            self.extra
            self.write({"extra": 1})
        if hasattr(self, "extra_method"):
            self.extra_method()
