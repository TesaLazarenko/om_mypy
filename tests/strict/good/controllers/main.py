# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import http
from odoo.http import request


class Goods(http.Controller):
    @http.route("/goods", type="http", auth="user")
    def goods(self) -> str:
        return str(request.env["good.good"].search_count([]))
