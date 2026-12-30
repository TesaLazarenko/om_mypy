# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models
from odoo.fields import Command


class Order(models.Model):
    _inherit = "shop.order"

    def _different_types(self):
        vals = {"name": "x"}
        vals["amount"] = 1.5
        vals["line_ids"] = [(0, 0, {"price": 1})]
        vals.update({"day": fields.Date.today()})
        vals.update(amount=2)
        self.create(vals)
        rows = [{"name": "x"}]
        rows.append({"amount": 1})
        rows += [{"amount": 1.5}]
        for row in rows:
            row["state"] = "sold"
        self.create(rows)
        lines = []
        lines.append((0, 0, {"price": 1}))
        lines.append((0, 0, {"order_id": self.id}))
        lines.append((4, self.best_id.id))
        self.write({"line_ids": lines})

    def _wrong_types(self):
        vals = {"name": "x"}
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        vals["amount"] = "x"
        vals["name"] = 5
        # ! Field "day" of Odoo model "shop.order" is date and does not take "float"  [odoo-value]
        vals.update({"day": 1.5})
        # ! "zz" is not a key of the selection "state" (draft, sold)  [odoo-value]
        vals["state"] = "zz"
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        vals["nope"] = 1
        self.create(vals)

    def _branches(self, flag: bool):
        if flag:
            vals = {"name": "x"}
        else:
            # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
            vals = {"nope": 1}
        self.create(vals)
        other = {"price": 1}
        if flag:
            other = {"name": "x"}
            self.create(other)
            return
        self.line_ids.write(other)

    def _copies(self, flag: bool):
        base = {"name": "x", "nope": 1}
        self.create({**base, "nope": 2} if flag else {})  # type: ignore[odoo-field]
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        base = dict(name="x", amount="x")
        vals = dict(base, amount=1)
        # ! Odoo model "shop.order" has no field "nope2"  [odoo-field]
        vals["nope2"] = 1
        again = vals.copy()
        self.create(base)
        self.create(again)

    def _rows(self):
        rows = []
        vals = {"name": "x"}
        rows.append(vals)
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        vals["nope"] = 1
        self.create(rows)
        # ! Odoo model "shop.order" has no field "nope2"  [odoo-field]
        known = [{"name": "x", "nope2": 1}]
        for one in known:
            # ! Odoo model "shop.order" has no field "nope3"  [odoo-field]
            one["nope3"] = 1
            self.create(one)

    def _lines(self):
        vals = {"name": "x", "line_ids": []}
        # ! Odoo model "shop.order.line" has no field "nope"  [odoo-field]
        vals["line_ids"].append((0, 0, {"nope": 1}))
        # ! Field "price" of Odoo model "shop.order.line" is float and does not take "str"  [odoo-value]
        vals["line_ids"] += [Command.create({"price": "x"})]
        line = {"price": 1}
        # ! Odoo model "shop.order.line" has no field "nope2"  [odoo-field]
        line["nope2"] = 1
        vals["line_ids"].append(Command.create(line))
        self.create(vals)

    def _made(self, names: list[str]):
        rows = [{"name": name} for name in names]
        rows.append({"amount": 1})
        # ! Odoo model "shop.order" has no field "nope"  [odoo-field]
        rows += [{"nope": name} for name in names]
        self.create(rows)
        lines = [(0, 0, {"price": 1}) for name in names]
        lines += [(0, 0, {"order_id": False})]
        self.write({"line_ids": lines})

    def _itself(self):
        lines = []
        # ! Odoo model "shop.order.line" has no field "again_ids"  [odoo-field]
        lines.append((0, 0, {"again_ids": lines}))
        lines += [*lines, (0, 0, {"price": 1})]
        self.write({"line_ids": lines})

    def _read_back(self):
        vals = {"name": "x", "best_id": 1}
        vals["amount"] = 1.5
        # > str
        reveal_type(vals["name"])
        # > float
        reveal_type(vals["amount"])
        self.create(vals)
        # > Any
        reveal_type(vals["name"])

    def _read_back_more(self, flag: bool, given):
        if flag:
            vals = {"name": "x"}
        else:
            vals = dict(name="y")
        vals.update({"amount": 1.5}, day=fields.Date.today())
        # > str
        reveal_type(vals["name"])
        if vals and flag:
            vals["best_id"] = 1
        # > str
        reveal_type(vals.get("name"))
        # > int | None
        reveal_type(vals.get("best_id"))
        # > int | str
        reveal_type(vals.get("best_id", "no"))
        self.create({**vals, "name": vals["name"].upper()})
        # > float
        reveal_type(vals.pop("amount"))
        # > float | None
        reveal_type(vals.get("amount"))
        if not given:
            given = {"name": "x"}
        # > Any
        reveal_type(given["name"])
        self.create(given)

    def _convert(self, data):
        return data

    def _replaced(self, flag: bool):
        data = {"raw": 1}
        with self.env.cr.savepoint():
            data = self._convert(data)
        self.create(data)
        data = {"raw": 1}
        try:
            data = self._convert(data)
        except ValueError as error:
            raise TypeError from error
        self.create(data)
        domain = [("price", "=", 1)]
        self.line_ids.search(domain)
        if flag:
            domain = [("name", "=", "x")]
        else:
            domain = [("amount", "=", 1)]
        self.search(domain)
        data = {"name": "x"}
        if flag:
            data = {"raw": 1}
            with self.env.cr.savepoint():
                return self._convert(data)
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        data = {"amount": "x"}
        data = self.create(
            data,
        )
        return data

    def _other_rows(self, given):
        rows = [given] if isinstance(given, dict) else given
        for row in rows:
            row["extra"] = 1
            # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
            row["amount"] = "x"
        self.create(rows)
        rows = [{"raw": "x"}]
        for one in rows:
            one = {"name": one["raw"]}  # noqa: PLW2901
            self.create(one)
        again = [{"name": "x"}]
        for each in again:
            each["raw"] = 1
        again = [{"name": "y"}]
        self.create(again)

    def _bases(self):
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        base = {"name": "x", "amount": "x"}
        self.create([{**base, "amount": 1}, base])
        # ! Field "amount" of Odoo model "shop.order" is float and does not take "str"  [odoo-value]
        base = {"name": "x", "amount": "y"}
        self.create({"amount": 1, **base})
        lines = [(0, 0, {"price": 1})]
        lines.append((4, 1))
        vals = {}
        vals.update(line_ids=lines)
        self.create(vals)
