# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo.tests.common import TransactionCase, users
from odoo.tools import mute_logger


class TestGood(TransactionCase):
    @users("admin")
    def test_create(self) -> None:
        self.assertTrue(self.env["good.good"].create({"name": "x"}))

    @mute_logger("odoo.sql_db")
    def test_write(self) -> None:
        self.env["good.good"].search([], limit=1).write({"name": "y"})
