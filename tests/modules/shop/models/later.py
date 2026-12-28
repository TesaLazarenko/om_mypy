# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


# ! Odoo does not load the class "Forgotten": the module does not import its file  [odoo-model]
class Forgotten(models.Model):
    _inherit = "shop.item"
