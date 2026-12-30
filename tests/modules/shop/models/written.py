# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from typing import Any

from typing_extensions import Self

from odoo import api, fields, models


class Copying(models.AbstractModel):
    _name = "shop.copying"
    _description = "Copies"

    def again(self) -> Self:
        # > str
        reveal_type(self.display_name)
        return self


class Order(models.Model):
    _name = "shop.order"
    _inherit = "shop.copying"
    _description = "Order"

    name = fields.Char(required=True)
    state = fields.Selection([("draft", "Draft"), ("sold", "Sold")])
    day = fields.Date()
    amount = fields.Float()
    line_ids = fields.One2many("shop.order.line", "order_id")
    best_id = fields.Many2one("shop.order.line", compute="_compute_best")

    def _compute_best(self) -> None:
        self.best_id = self.line_ids[:1]

    @api.model_create_multi
    def create(self, vals_list: list[dict[str, Any]]) -> Self:
        for vals in vals_list:
            vals.pop("lines", None)
            vals["own"] = 1
            # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
            vals["amount"] = "x"
        return super().create(vals_list)

    def copy(self, default: dict[str, Any] | None = None) -> Self:
        copied: Self = super().copy(default)
        # > shop.order
        reveal_type(copied)
        return copied

    def write(self, vals):
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        vals.update({"amount": "x", "own": 1}, name="x")
        # ! "zz" is not a key of the selection "state" (draft, sold)  [odoo-value]
        vals.setdefault("state", "zz")
        return super().write(vals)

    def _no_dicts(self, number: int):
        # ! Argument 1 to "write" has incompatible type "int"; expected "Mapping[str, Any]"  [arg-type]
        self.write(number)
        self.copy()
        self.copy({"name": "x"})
        self.create([{"name": "x"}])

    def go(self) -> Self:
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        self.create({"nope": 1})
        self.create({"lines": 1})
        # ! "zz" is not a key of the selection "state" (draft, sold)  [odoo-value]
        self.write({"state": "zz"})
        # ! Odoo model "shop.order" has no field "nope"  [odoo-domain]
        self.search([("nope", "=", 1)])
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        self.mapped("nope")
        # ! Odoo model "shop.order" has no attribute "nope"  [attr-defined]
        self.filtered(lambda order: order.nope)
        # > shop.order.line
        reveal_type(self.line_ids)
        # > float
        reveal_type(self.again().amount)
        if not self:
            return self.browse()
        return self.filtered("amount")

    def _keys(self):
        # ! "won" is not a key of the selection "state" (draft, sold)  [odoo-value]
        if self.state in ("draft", "won"):
            return True
        # ! "won" is not a key of the selection "state" (draft, sold)  [odoo-value]
        return [order for order in self if order.state not in ["won"]]

    def _keys_of_many(self):
        # ! "won" is not a key of the selection "state" (draft, sold)  [odoo-value]
        if self.env.user and any(order.state not in ("draft", "won") for order in self):
            return True

    def _ignored(self):
        if self.state in ("draft", "won"):  # type: ignore[odoo-value]
            return True

    def _commands(self, days: list[str]):
        # ! Odoo model "shop.order.line" has no field "nope"  [odoo-field]
        self.write({"line_ids": [(0, 0, {"nope": day}) for day in days]})
        # ! Odoo model "shop.order.line" has no field "nope"  [odoo-field]
        self.write({"line_ids": [(5, 0, 0)] + [(0, 0, {"nope": 1})]})
        # ! Odoo model "shop.order.line" has no field "nope"  [odoo-field]
        self.line_ids = [fields.Command.create({"nope": 1})]
        # ! Field "price" of Odoo model "shop.order.line" is float and does not take "str"  [odoo-value]
        self.line_ids = [(0, 0, {"price": "x"})]
        # ! Odoo model "shop.order.line" has no field "nope"  [odoo-field]
        self["line_ids"] = [(1, 5, {"nope": 1})]
        self.line_ids = [(0, 0, {"price": 1.5}), (6, 0, [])]

    def _items(self):
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        self["nope"]
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        self["nope"] = 1
        self["name"] = self["name"] + "x"

    def _variables(self, vals):
        # ! Odoo model "shop.order" has no field "nope"  [odoo-domain]
        domain = [("nope", "=", 1)]
        # ! Odoo model "shop.order" has no field "nope2"  [odoo-domain]
        domain += [("nope2", "=", 1)]
        self.search(domain)
        for day in vals:
            domain += [*domain, ("day", "=", day)]
        self.search(domain)
        again = [("name", "=", "x")]
        again = [
            *again,
            # ! Odoo model "shop.order" has no field "nope"  [odoo-domain]
            ("nope", "=", 1),
        ]
        self.search(again)
        # ! Odoo model "shop.order" has no field "other"  [odoo-domain]
        self.search([("name", "=", "x")] + [("other", "=", 1)])
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        values = {"name": "x", "nope": 1}
        # ! Odoo model "shop.order" has no field "nope3"  [odoo-field]
        values["nope3"] = 2
        self.create(values)
        values["later"] = 1
        for one in vals:
            one["nope"] = 1
        if vals:
            one = {"name": "x"}
            self.create(one)
        popped = {"name": "x", "nope": 1}
        popped.pop("nope")
        # ! Odoo model "shop.order" has no field "nope4"  [odoo-field]
        popped.update(nope4=1)
        self.create(popped)
        many = []
        # ! Odoo model "shop.order" has no field "nope5"  [odoo-field]
        many.append({"nope5": 1})
        self.create(many)
        vals["nope"] = 1
        self.create(vals)

    def _searched(self):
        # ! Field "best_id" of Odoo model "shop.order" cannot be searched: it is not stored and has no search method  [odoo-domain]
        self.search([("best_id.price", "=", 1)])
        self.search([("line_ids.price", "=", 1)])


class OrderLine(models.Model):
    _name = "shop.order.line"
    _description = "Line"

    order_id = fields.Many2one("shop.order")
    price = fields.Float()
