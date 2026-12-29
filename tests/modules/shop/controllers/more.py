# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import http

from .main import Shop


class ShopMore(Shop):
    @http.route()
    def shop(self, **kwargs):
        return super().shop(**kwargs)

    def _more_values(self, count: int) -> dict[str, int]:
        return {"count": count}


class Apart(http.Controller):
    def _apart(self):
        return 1
