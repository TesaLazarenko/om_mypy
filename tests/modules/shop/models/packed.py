# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models

from ..fields import Packed


class Item(models.Model):
    _inherit = "shop.item"

    packed = Packed(base_type=list, packing="tight")
    # ! Fields have no parameter "base_tpye"; did you mean "base_type"?  [odoo-field]
    unpacked = Packed(base_tpye=list)
