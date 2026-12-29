# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Twice(models.Model):
    _name = "shop.twice"
    _description = "Twice"

    first = fields.Char()


# ! Name "Twice" already defined on line 7  [no-redef]
class Twice(models.Model):  # noqa: F811
    _inherit = "shop.twice"

    second = fields.Char()


class Reader(models.Model):
    _inherit = "shop.item"

    def _read_twice(self):
        # > str | Literal[False]
        reveal_type(self.env["shop.twice"].first)
        # > str | Literal[False]
        reveal_type(self.env["shop.twice"].second)
