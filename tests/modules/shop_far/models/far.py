# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Far(models.Model):
    _name = "shop.far"
    _description = "Far"

    name = fields.Char()


class Partner(models.Model):
    _inherit = "res.partner"

    far_note = fields.Char()
    far_code = fields.Char()
    type = fields.Selection(selection_add=[("far", "Far")])

    def far_check(self):
        return bool(self.far_code)
