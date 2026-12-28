# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models
from odoo.tests import TransactionCase


class OnlyHere(models.Model):
    _name = "shop.only.here"
    _description = "Only in tests"

    name = fields.Char()


class TestItem(TransactionCase):
    partner = None

    @classmethod
    def setUpClass(cls):
        super().setUpClass()
        cls.item = cls.env["shop.item"].create({"code": "x"})
        cls.partner = cls.env["res.partner"].create({"name": "x"})
        cls.first, cls.second = cls.item, cls.item.partner_id

    def test_item(self):
        # > shop.item
        reveal_type(self.item)
        # > base:res.partner
        reveal_type(self.second)
        # > base:res.users
        reveal_type(self.env.user)
        self.assertEqual(self.item.name, "x")
        # ! Odoo model "shop.item" has no attribute "nope"; did you mean "note"?  [attr-defined]
        self.item.nope
        # ! "TestItem" has no attribute "nope"  [attr-defined]
        self.nope
        self.env["shop.only.here"].create({"name": "x"})
        self.env["shop.only.static"].create({})
