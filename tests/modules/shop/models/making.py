# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Making(models.AbstractModel):
    _name = "shop.making"
    _description = "Creates records with XML ids"

    def _make(self):
        data = {"xml_id": "shop.made_here", "record": self, "noupdate": True}
        files = [("made_module/__manifest__.py", "{}")]
        for level in range(9):
            self.env["ir.model.data"].create({"name": f"level_{level}_item", "module": "shop"})
        self.env["ir.model.data"]._update_xmlids([data])
        return files
