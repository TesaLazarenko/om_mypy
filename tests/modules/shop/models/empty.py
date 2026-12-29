# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Item(models.Model):
    _inherit = "shop.item"

    def _filled_later(self):
        # `False` stands for a missing record here, so the variable is no flag.
        partner = False
        if self.partner_id:
            partner = self.partner_id
        if partner:
            partner.write({"name": "x"})
        found = total = False
        for found in self:
            total = 5
        return partner and partner.name, found and found.name, total + 1

    def _emptied_later(self):
        partner = self.partner_id
        if not partner.name:
            partner = False
        # > base:res.partner
        reveal_type(partner)
        return partner

    def _filled_or_empty(self):
        partner = self.partner_id if self.sequence else False
        if partner:
            # > base:res.partner
            reveal_type(partner)
            # ! Odoo model "res.partner" has no attribute "nmae"  [attr-defined]
            partner.nmae  # noqa: B018
        nested = self if self.name else self if self.price else False
        nested = False
        is_done = True if self.name else False  # noqa: SIM210
        is_done = not is_done
        return nested, is_done

    def _two_at_once(self):
        partner, count = False, 0
        for item in self:
            partner = item.partner_id
        # ! Incompatible types in assignment (expression has type "str", variable has type "int")  [assignment]
        count = "x"
        return partner and partner.name, count

    def _or_nothing(self):
        partner = self.partner_id or False
        if partner:
            # > base:res.partner
            reveal_type(partner)
        found = self.partner_id
        found = found.parent_id or False
        return found

    def _dicts(self):
        partners = dict.fromkeys(self.ids, False)
        names = {"first": False, "last": False}
        lines = {item.id: False for item in self}
        flags = {"first": False}
        for item in self:
            partners[item.id] = item.partner_id
            names["first"] = item.name
            lines[item.id] = item
            flags["first"] = not item.name
        # > dict[str, bool]
        reveal_type(flags)
        return partners, names, lines

    def _declared(self):
        count: int = 0
        # ! Incompatible types in assignment (expression has type "str", variable has type "int")  [assignment]
        count = "x"
        is_done: bool = False
        # ! Incompatible types in assignment  [assignment]
        is_done = self.partner_id
        return count, is_done

    def _flags(self):
        is_done = False
        if self.sequence > 1:
            is_done = not self.name or self.sequence == 5
        # > bool
        reveal_type(is_done)
        # ! "bool" has no attribute "name"  [attr-defined]
        return is_done.name

    def _other_types(self):
        name = "x"
        # ! Incompatible types in assignment (expression has type "int", variable has type "str")  [assignment]
        name = 5
        return name
