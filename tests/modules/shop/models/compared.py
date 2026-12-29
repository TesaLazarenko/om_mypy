# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Item(models.Model):
    _inherit = "shop.item"

    any_size = fields.Integer(compute="_compute_any_size", search="_search_any_size")

    def _compute_any_size(self):
        self.any_size = 1

    def _search_any_size(self, operator, value):
        return [("sequence", operator, 1 if value == "big" else 0)]

    def _numbers(self):
        self.search([("sequence", "=", 5), ("price", ">", "1.5"), ("sequence", "!=", False)])
        self.search([("sequence", "in", [1, 2]), ("sequence", "=", [1])])
        self.search([("any_size", "=", "big"), ("id", "=", self.name)])
        # ! Field "sequence" of Odoo model "shop.item" is integer, and "abc" is not a number  [odoo-domain]
        self.search([("sequence", "=", "abc")])
        # ! Field "price" of Odoo model "shop.item" is float, and "x" is not a number  [odoo-domain]
        self.search([("parent_id.price", "in", [1, "x"])])
        # ! Field "sequence" of Odoo model "shop.item" is integer and is not compared with "str"  [odoo-domain]
        self.search([("sequence", "=", self.name)])
        # ! Field "sequence" of Odoo model "shop.item" is integer and is not compared with "date"  [odoo-domain]
        self.search([("sequence", "in", [1, self.day])])
        # ! Field "sequence" of Odoo model "shop.item" is integer and is not compared with "str"  [odoo-domain]
        self.search([("sequence", "in", self.mapped("code"))])

    def _dates(self):
        today = fields.Date.today()
        self.search([("day", ">", today), ("moment", "<", today), ("day", "=", False)])
        self.search([("day", ">=", "2026-02-28"), ("moment", "<", "2026-02-28 10:00:00")])
        # 17 18 ! Field "day" of Odoo model "shop.item" is date, and "today -7d" is not a date  [odoo-domain]
        self.search([("day", ">", "today -7d")])
        # ! Field "day" of Odoo model "shop.item" is date, and "2026-02-30" is not a date  [odoo-domain]
        self.search([("day", ">", "2026-02-30")])
        # ! Field "moment" of Odoo model "shop.item" is datetime and is not compared with "int"  [odoo-domain]
        self.search([("moment", ">", 5)])
        # ! Field "day" of Odoo model "shop.item" is date and is not compared with "int"  [odoo-domain]
        self.search([("day", ">", self.sequence)])

    def _records(self):
        self.search([("partner_id", "=", "Bob"), ("partner_id", "in", self.partner_id.ids)])
        self.search([("tag_ids", "in", self.tag_ids[:1].id)])
        self.filtered_domain([("sequence", "in", 5)])
        # ! A domain compares with ids, not with records  [odoo-domain]
        self.search([("partner_id", "=", self.partner_id)])
        # 17 18 ! Operator "in" takes a list or a tuple, not "int"  [odoo-domain]
        self.search([("id", "in", self.id)])
        # 17 18 ! Operator "in" takes a list or a tuple, not "set"  [odoo-domain]
        self.search([("id", "in", set(self.ids))])
        # 17 18 ! Operator "not in" takes a list or a tuple, not "str"  [odoo-domain]
        self.search([("code", "not in", "abc")])

    def _twice(self):
        found = self.search([], limit=1)
        # ! Incompatible types in assignment (expression has type "int", variable has type "Item")  [assignment]
        found = found.id
        self.search([("id", "=", found)])
