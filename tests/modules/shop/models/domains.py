# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Domains(models.Model):
    _name = "shop.domains"
    _description = "Domains"

    hidden = fields.Char(compute="_compute_hidden")
    item_id = fields.Many2one("shop.item", domain=[("state", "=", "sold")])
    # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
    other_id = fields.Many2one("shop.item", domain=[("nope", "=", 1)])

    def _compute_hidden(self):
        self.hidden = "x"

    def _search_them(self):
        items = self.env["shop.item"]
        # > shop.item
        reveal_type(items.search([("name", "=", "x"), "|", ("price", ">", 1), ("id", "in", [1])]))
        # > int
        reveal_type(items.search_count([("partner_id.country_id.code", "=", "UA")]))
        items.search([("day.month_number", "=", 1)])
        domain = [("name", "=", "x")]
        domain += [("price", "=", 1)]
        domain.append(("state", "in", ["draft"]))
        if self:
            other_domain = []
        else:
            other_domain = ["|", ("name", "=", "x"), ("price", "=", 1)]
        other_domain += [("name", "=", "x")] + [("id", "=", 1)]
        items.search(domain, order="name desc, sequence", limit=1)
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        items.search([("nope", "=", 1)])
        # ! Odoo model "res.country" has no field "cod"; did you mean "code"?  [odoo-domain]
        items.search([("partner_id.country_id.cod", "=", "UA")])
        # ! Unknown operator "equals" in a domain  [odoo-domain]
        items.search([("name", "equals", "x")])
        # ! Unknown operator "ilikee" in a domain; did you mean "ilike"?  [odoo-domain]
        items.search_count([("name", "ilikee", "x")])
        # ! A term of a domain has 3 items, not 2  [odoo-domain]
        items.search([("name", "=")])
        # ! "open" is not a key of the selection "state" (draft, sold)  [odoo-domain]
        items.search([("state", "in", ["draft", "open"])])
        # ! Field "name" of Odoo model "shop.item" is char and leads to no records  [odoo-domain]
        items.search([("name.x", "=", 1)])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        items.search([], order="nope desc")
        # ! Field "hidden" of Odoo model "shop.domains" cannot be searched: it is not stored and has no search method  [odoo-domain]
        self.search([("hidden", "=", "x")])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        items.filtered_domain([("nope", "=", 1)])
        # ! Odoo model "shop.tag" has no field "nope"  [odoo-domain]
        items.search([("tag_ids", "any", [("nope", "=", 1)])])
        self.filtered_domain([("hidden", "=", "x")])
