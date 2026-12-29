# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _compute_absent(self):
        # Another module may add the method under this one.
        if hasattr(super(), "_compute_absent"):
            # > Any
            reveal_type(super()._compute_absent())
            return {"done": [super()._compute_absent()]}
        return None

    def _names_absent(self):
        parents = super()
        names = super()._names_of_parent if hasattr(super(), "_names_of_parent") else []
        # ! "_names_absent" undefined in superclass  [misc]
        return names + super()._names_absent() + [parents]

    def write(self, vals):
        if hasattr(super(), "write"):
            # > Literal[True]?
            reveal_type(super().write(vals))
        return super().write(vals)
