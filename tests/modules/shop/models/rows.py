# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _rows(self):
        rows = self.read(["name", "sequence", "day", "partner_id", "tag_ids", "target", "picture"])
        # > list[dict[str, Any]]
        reveal_type(rows)
        for row in rows:
            # > int
            reveal_type(row["id"])
            # > str | Literal[False]
            reveal_type(row["name"])
            # > datetime.date | Literal[False]
            reveal_type(row["day"])
            # > tuple[int, str] | Any
            reveal_type(row["partner_id"])
            # > list[int]
            reveal_type(row["tag_ids"])
            # > str | Literal[False]
            reveal_type(row["target"])
            # > Any
            reveal_type(row["picture"])
            # > int
            reveal_type(row.get("sequence"))
            # ! "price" is not among the fields read: id, name, sequence, day, partner_id, tag_ids, target, picture  [odoo-field]
            row["price"]
            # ! "dict[str, Any]" has no attribute "name"  [attr-defined]
            row.name
            row.get("price")
        # > int
        reveal_type(max(rows, key=lambda one: one["sequence"])["sequence"])

    def _searched(self):
        # > int
        reveal_type(self.search_read([], ["sequence"])[0]["sequence"])
        # > int | Any
        reveal_type(self.search_read([], ["partner_id"], load=False)[0]["partner_id"])
        # > int | Any
        reveal_type(self.read(["partner_id"], load="")[0]["partner_id"])
        # > Any
        reveal_type(self.read()[0]["price"])
        names = ["price"]
        # > Any
        reveal_type(self.read(names)[0]["price"])

    def _changed(self, more: dict[str, int]) -> list[dict[str, int]]:
        rows = self.read(["code"])
        for row in rows:
            row["extra"] = 1
            # > Any
            reveal_type(row["extra"])
        [other] = self.read(["code"])
        other.update(more)
        # > Any
        reveal_type(other["note"])
        return rows
