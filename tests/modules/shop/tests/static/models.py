# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class OnlyInStatic(models.Model):
    _name = "shop.only.static"
    _description = "Only in a directory of tests"
