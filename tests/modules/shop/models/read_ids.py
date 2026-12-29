# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _read_ids(self):
        self.read(["name"], load=False)
        self.read(["name"], load=None)
        # ! Odoo model "shop.item" has no field "nmae"; did you mean "name"?  [odoo-field]
        self.read(["nmae"], load="")
