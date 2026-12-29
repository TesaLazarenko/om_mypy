# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Numbered(models.Model):
    _name = "shop.numbered"
    _description = "Numbered"

    partner_id = fields.Many2one("res.partner")
    user_id = fields.Many2one("res.users")
    partner_ids = fields.Many2many("res.partner")

    def _values(self):
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.write({"partner_id": self.user_id.id})
        self.write({"partner_id": self.partner_id.id, "user_id": self.env.user.id})
        self.write({"partner_id": self.user_id.partner_id.id if self.user_id else False})
        # An empty user is not an empty partner.
        # ! Field "partner_id" of Odoo model "shop.numbered" is many2one and does not take "  [odoo-value]
        self.write({"partner_id": self.user_id and self.user_id.partner_id.id})
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.write({"partner_ids": [(6, 0, self.user_id.ids)]})
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.write({"partner_ids": [(4, self.user_id.id)]})
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.write({"partner_ids": [fields.Command.set([one.id for one in self.user_id])]})
        self.write({"partner_ids": [fields.Command.link(self.partner_id.id)]})
        # ! Records of "res.partner" are wanted here, not ids of "shop.numbered"  [odoo-value]
        self.partner_ids = [(4, self.id)]
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.partner_id = self.user_id.id
        self.partner_id = self.user_id.partner_id.id

    def _domains(self):
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-domain]
        self.search([("partner_id", "=", self.user_id.id)])
        # ! Records of "res.users" are wanted here, not ids of "res.partner"  [odoo-domain]
        self.search([("partner_id.user_ids", "in", self.partner_id.ids)])
        # ! Records of "shop.numbered" are wanted here, not ids of "res.partner"  [odoo-domain]
        self.search([("id", "in", self.partner_id.ids)])
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-domain]
        self.search([("partner_id.id", "=", self.user_id.id)])
        self.search([("id", "!=", self.id), ("partner_id", "child_of", self.partner_id.ids)])
        view = self.env["shop.numbered.view"].search([])
        self.search([("id", "in", view.ids)])
        action = self.env["ir.actions.act_window"].search([])
        self.env["ir.actions.actions"].search([("id", "in", action.ids)])


class NumberedView(models.Model):
    _name = "shop.numbered.view"
    _description = "Rows of another table"
    _auto = False


class Mixin(models.AbstractModel):
    _name = "shop.numbered.mixin"
    _description = "Mixin"

    def _own(self):
        self.env["shop.numbered"].search([("partner_id", "=", self.id)])

    def after_letters_of_several_bytes(self) -> None:
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.env["shop.item"].create({"name": "Їжак", "partner_id": self.env.user.id})
        # ! Records of "res.partner" are wanted here, not ids of "res.users"  [odoo-value]
        self.env["shop.item"].create({"name": "€", "partner_id": self.env.user.id})
