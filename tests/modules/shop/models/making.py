# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Making(models.AbstractModel):
    _name = "shop.making"
    _description = "Creates records with XML ids"

    def _make(self):
        data = {"xml_id": "shop.made_here", "record": self, "noupdate": True}
        self.env["ir.model.data"]._update_xmlids([data])
