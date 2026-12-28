# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Item(models.Model):
    _inherit = "shop.item"

    added_later = fields.Char()
