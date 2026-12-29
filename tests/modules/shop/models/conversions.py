# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from datetime import timedelta

from odoo import Command, fields, models


class Item(models.Model):
    _inherit = "shop.item"

    def _convert(self, given, text: str):
        # 17 18 > Any
        # 19 20 > datetime.date
        reveal_type(fields.Date.to_date("2026-01-31"))
        # 17 18 > Any
        # 19 20 > datetime.date
        reveal_type(fields.Date.to_date(self.moment))
        # 17 18 > Any
        # 19 20 > datetime.date | Any
        reveal_type(fields.Date.from_string(given))
        # 17 18 > Any
        # 19 20 > datetime.datetime | Any
        reveal_type(fields.Datetime.to_datetime(text))
        # 17 18 > Any
        # 19 20 > datetime.date | None
        reveal_type(fields.Date.to_date(self.day))
        # 17 18 > Any
        # 19 20 > datetime.date | None
        reveal_type(fields.Date.to_date(""))
        fields.Datetime.to_datetime(given["date"]) - timedelta(days=1)
        # 19 20 ! Item "None" of "date | None" has no attribute "year"  [union-attr]
        fields.Date.to_date(self.day).year

    def _command(self, values):
        commands = [Command.create({"name": "x"})]
        commands.append((0, 0, values))
        commands.append((4, self.id))
        self.child_ids = commands
        self.write({"child_ids": commands})
