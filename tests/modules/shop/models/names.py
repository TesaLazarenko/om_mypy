# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import api, fields, models


# ! Unknown Odoo model "shop.nothing"  [odoo-model]
class Orphan(models.Model):
    _inherit = "shop.nothing"


class Names(models.Model):
    _name = "shop.names"
    _description = "Names"
    # ! Odoo model "shop.names" has no field "nope"  [odoo-field]
    _order = "title, nope desc"
    # ! Odoo model "shop.names" has no field "titel"; did you mean "title"?  [odoo-field]
    _rec_name = "titel"
    # ! Odoo model "shop.names" has no field "cod"  [odoo-field]
    _rec_names_search = ["title", "cod"]

    title = fields.Char()
    item_id = fields.Many2one("shop.item")
    # ! Odoo model "shop.names" has no method "_compute_sizes"; did you mean "_compute_size"?  [odoo-method]
    size = fields.Integer(compute="_compute_sizes")
    # ! Odoo model "shop.names" has no method "_inverse_size"  [odoo-method]
    other_size = fields.Integer(compute="_compute_size", inverse="_inverse_size")
    # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
    related_name = fields.Char(related="item_id.nope")
    # ! Unknown Odoo model "shop.nothing"  [odoo-model]
    nothing_id = fields.Many2one("shop.nothing")
    # ! Odoo model "shop.item" has no field "names_id"  [odoo-field]
    item_ids = fields.One2many("shop.item", "names_id")
    # ! Odoo model "shop.names" has no field "money_id"  [odoo-field]
    amount = fields.Monetary(currency_field="money_id")
    kind = fields.Selection(selection="_kinds", groups=".")
    far_id = fields.Many2one(
        "shop.item",
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        domain="[('nope', '=', kind), ('id', 'in', item_ids)]",
    )
    farther_id = fields.Many2one(
        "shop.item",
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        domain=lambda self: [("nope", "=", self.env.uid)],
        # ! Unknown XML id "base.group_usr"; did you mean "base.group_user"?  [odoo-xmlid]
        groups="base.group_system,!base.group_usr",
    )

    # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
    @api.depends("title", "item_id.nope")
    def _compute_size(self):
        self.size = self.other_size = 1

    # ! Odoo model "shop.names" has no field "nope"  [odoo-field]
    @api.constrains("title", "nope")
    def _check_title(self):
        # > shop.names
        reveal_type(self)

    # ! Odoo ignores the dotted name "item_id.name" in api.onchange  [odoo-field]
    @api.onchange("item_id.name")
    def _onchange_item(self):
        pass

    @api.model
    def _kinds(self) -> list[tuple[str, str]]:
        return [("a", "A")]

    def _decorated(self):
        # A decorator keeps the signature.
        # > list[tuple[str, str]]
        reveal_type(self._kinds())
        # ! Too many arguments for "_kinds" of "Names"  [call-arg]
        self._kinds(1)
