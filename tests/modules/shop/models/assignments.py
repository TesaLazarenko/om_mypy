# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

import uuid
from datetime import timedelta

from odoo import Command, fields, models


class Item(models.Model):
    _inherit = "shop.item"

    def _assign(self):
        self.name = "x"
        self.name = False
        self.name = None
        self.name = uuid.uuid4()
        self.sequence = 2
        # ! Incompatible types in assignment (expression has type "float", variable has type "int | Literal[''] | None")  [assignment]
        self.sequence = 2.5
        self.price = 3
        self.is_done = "yes"
        self.day = "2026-01-31"
        self.day = fields.Date.today() + timedelta(days=1)
        self.day = fields.Datetime.now()
        self.day = self.moment
        self.data = {"any": ["thing"]}
        self.partner_id = self.env.user.partner_id
        self.partner_id = 5
        self.partner_id = False
        self.tag_ids = [Command.clear(), (4, 1)]
        self.tag_ids += self.tag_ids
        self.child_ids |= self
        self.target = "res.partner,1"
        self.target = self.partner_id
        self.state = "sold"
        # ! "slod" is not a key of the selection "state" (draft, sold)  [odoo-value]
        self.state = "slod"
        # ! "open" is not a key of the selection "state" (draft, sold)  [odoo-value]
        if self.state == "open":
            pass
        # ! "open" is not a key of the selection "state" (draft, sold)  [odoo-value]
        if self.state in ("draft", "open"):
            pass
        # ! "sad" is not a key of the selection "mood" (good, bad)  [odoo-value]
        self.filtered(lambda item: item.mood in ("good", "sad"))
        # ! Incompatible types in assignment  [assignment]
        self.price = "x"
        # ! Incompatible types in assignment  [assignment]
        self.partner_id = self.tag_ids
        # ! Incompatible types in assignment  [assignment]
        self.name = self
        # ! Odoo model "shop.item" has no attribute "absent"  [attr-defined]
        self.absent = 1
        for item in self:
            item.price += 1
        self.partner_id.name = "x"
        self["name"] = "x"
