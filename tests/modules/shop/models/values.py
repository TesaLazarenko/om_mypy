# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import Command, models


class Item(models.Model):
    _inherit = "shop.item"

    def _values(self):
        # > shop.item
        reveal_type(self.create({"name": "x"}))
        # > shop.item
        reveal_type(self.create([{"name": "x"}, {"name": "y"}]))
        self.create([{"name": name} for name in ("x", "y")])
        self.write({"day": "2026-01-31", "price": 1, "partner_id": False, "sequence": "12"})
        self.write({"display_name": "x"})
        # ! Odoo model "shop.item" has no field "nmae"; did you mean "name"?  [odoo-field]
        self.create({"nmae": "x"})
        # ! Odoo model "shop.item" has no field "pricee"; did you mean "price"?  [odoo-field]
        self.create([{"pricee": 1} for _ in range(3)])
        # ! Field "price" of Odoo model "shop.item" is float and does not take "str"  [odoo-value]
        self.write({"price": "x"})
        # ! Field "partner_id" of Odoo model "shop.item" is many2one and does not take "Tag"  [odoo-value]
        self.write({"partner_id": self.tag_ids})
        # ! "slod" is not a key of the selection "state" (draft, sold)  [odoo-value]
        self.new({"state": "slod"})
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.copy({"nope": 1})
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.update({"nope": 1})
        self.write(
            {
                "tag_ids": [
                    Command.create({"name": "x"}),
                    (0, 0, {"name": "x"}),
                    Command.link(1),
                    (6, 0, self.tag_ids.ids),
                    # ! Odoo model "shop.tag" has no field "title"  [odoo-field]
                    Command.create({"title": "x"}),
                    # ! Odoo model "shop.tag" has no field "title"  [odoo-field]
                    (0, 0, {"title": "x"}),
                    # ! Odoo model "shop.tag" has no field "title"  [odoo-field]
                    Command.update(1, {"title": "x"}),
                    # ! Odoo model "shop.tag" has no field "title"  [odoo-field]
                    (1, 5, {"title": "x"}),
                ],
                "child_ids": [
                    # ! Field "price" of Odoo model "shop.item" is float and does not take "str"  [odoo-value]
                    Command.create({"price": "x"}),
                ],
            }
        )
        for values in ({"name": "x", "price": 3}, {"name": "y", "price": 4}):
            # mypy knows only that the values are objects.
            self.create({"name": values["name"], "price": values["price"]})
