# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Lambdas(models.Model):
    _name = "shop.lambdas"
    _description = "Lambdas"

    company_id = fields.Many2one("res.company", default=lambda self: self.env.company)
    code = fields.Char(default=lambda self: self._code())
    # ! Odoo model "shop.lambdas" has no attribute "_cod"; did you mean "_code"?  [attr-defined]
    other = fields.Char(default=lambda self: self._cod())
    # ! Unknown XML id "shop.managers"  [odoo-xmlid]
    is_first = fields.Boolean(default=lambda self: self.env.user.has_group("shop.managers"))
    partner_id = fields.Many2one(
        "res.partner",
        # ! Unknown XML id "base.main_partnr"; did you mean "base.main_partner"?  [odoo-xmlid]
        domain=lambda self: [("id", "!=", self.env.ref("base.main_partnr").id)],
    )
    # ! Odoo model "shop.lambdas" has no attribute "_kind"; did you mean "_kinds"?  [attr-defined]
    kind = fields.Selection(lambda self: self._kind())
    mood = fields.Selection(selection=lambda self: self._kinds())
    size = fields.Integer(default=lambda _: 1)

    def _code(self) -> str:
        return "a"

    def _kinds(self):
        return [("a", "A")]
