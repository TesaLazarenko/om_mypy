# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _records(self):
        # > list[str | Literal[False]]
        reveal_type(self.mapped("name"))
        # > base:res.partner
        reveal_type(self.mapped("partner_id"))
        # > shop.tag
        reveal_type(self.mapped("child_ids.tag_ids"))
        # > list[str]
        reveal_type(self.mapped("tag_ids.name"))
        # > list[float]
        reveal_type(self.mapped(lambda item: item.price))
        # > shop.tag
        reveal_type(self.mapped(lambda item: item.tag_ids))
        # > shop.item
        reveal_type(self.filtered(lambda item: item.price > 1))
        # > shop.item
        reveal_type(self.filtered("partner_id.active"))
        # > shop.item
        reveal_type(self.sorted("name"))
        # > shop.item
        reveal_type(self.sorted(lambda item: item.price, reverse=True))
        # > dict[base:res.partner, shop.item]
        reveal_type(self.grouped("partner_id"))
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.mapped("nope")
        # ! Odoo model "shop.tag" has no field "nope"  [odoo-field]
        self.mapped("tag_ids.nope")
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.filtered("nope")
        # ! Odoo model "shop.item" has no attribute "nope"; did you mean "note"?  [attr-defined]
        self.filtered(lambda item: item.nope)
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.search_read([], ["name", "nope"])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-field]
        self.read(["nope"])
        self.browse(1).browse([1, 2]).browse(None).browse(False)
        # > shop.item
        reveal_type(self[:1] | self[0] - self + self & self)
        for index, item in enumerate(self):
            # > shop.item
            reveal_type(item)
            # > int
            reveal_type(index)
        # > int
        reveal_type(len(self))
        # > list[shop.item]
        reveal_type([one for one in self])
        # > list[shop.item]
        reveal_type(sorted(self, key=lambda item: item.price))
        # > shop.item
        reveal_type(max(self, key=lambda item: item.price))
        first, second = self
        # > shop.item
        reveal_type(second)
        # ! Argument 1 to "sell" of "Item" has incompatible type "str"; expected "float"  [arg-type]
        self.sell("x")
        # ! Missing positional argument "price" in call to "sell" of "Item"  [call-arg]
        self.sell()
        return first.sell(2)

    def mark(self) -> bool:
        # The mixin has the method, in whatever class of the model it is written.
        # > bool
        reveal_type(super().mark())
        # ! "marks" undefined in superclass  [misc]
        super().marks()
        return super().mark()
