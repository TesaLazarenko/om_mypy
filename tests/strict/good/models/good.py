# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from __future__ import annotations

from collections import defaultdict
from typing import Any

from odoo import _, api, fields, models, tools
from odoo.exceptions import UserError


class Good(models.Model):
    _name = "good.good"
    _description = "Good"
    _order = "name"

    name = fields.Char(required=True)
    partner_id = fields.Many2one("res.partner")
    total = fields.Float(compute="_compute_total", store=True)
    parent_id = fields.Many2one("good.good")
    child_ids = fields.One2many("good.good", "parent_id")

    @api.depends("child_ids.total")
    def _compute_total(self) -> None:
        for one in self:
            one.total = sum(one.child_ids.mapped("total"))

    @api.model_create_multi
    def create(self, vals_list: list[dict[str, Any]]) -> Good:
        records = super().create(vals_list)
        records.partner_id.write({"name": "x"})
        return records

    def write(self, vals: dict[str, Any]) -> bool:
        if not self:
            raise UserError(_("Nothing"))
        return super().write(vals)

    def action_open(self) -> dict[str, Any]:
        self.ensure_one()
        return {"type": "ir.actions.act_window", "res_id": self.id, "name": self.name}

    def totals(self) -> dict[str, float]:
        totals: defaultdict[str, float] = defaultdict(lambda: 0)
        for one in self:
            totals[one.name or ""] += one.total
        return totals

    def copies(self, given: dict[str, Any]) -> Good:
        values = {"name": "x"}
        values["total"] = 1.5
        rows = [values, dict(given, name="y")]
        rows += [{"partner_id": one.partner_id.id} for one in self]
        name: str = values["name"]
        base = given.copy()
        base["name"] = name
        return self.create([*rows, base])

    def named(self) -> str:
        values = {"name": "x"}
        self.create(values)
        return values["name"]

    @api.onchange("partner_id")
    def _onchange_partner(self) -> None:
        self.name = self.partner_id.name or ""

    @api.constrains("name")
    def _check_name(self) -> None:
        if self.search_count([("name", "=", self.name)]) > 1:
            raise UserError(self.env._("Twice") if hasattr(self.env, "_") else _("Twice"))

    @api.ondelete(at_uninstall=False)
    def _unlink_except_named(self) -> None:
        if any(self.mapped("name")):
            raise UserError(_("Named"))

    @api.model
    @tools.ormcache("name")
    def _cached(self, name: str) -> int:
        return self.search([("name", "=", name)], limit=1).id


class Partner(models.Model):
    _inherit = "res.partner"

    good_ids = fields.One2many("good.good", "partner_id")

    def goods(self) -> Good:
        return self.good_ids.filtered(lambda good: good.total > 0).sorted("name")
