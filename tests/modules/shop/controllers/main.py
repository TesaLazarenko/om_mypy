# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import http
from odoo.http import request


class Shop(http.Controller):
    @http.route("/shop", type="http", auth="public", website=True, sitemap=False)
    def shop(self, **kwargs):
        # > base:res.users
        reveal_type(request.env.user)
        # > shop.item
        reveal_type(request.env["shop.item"].sudo())
        # > dict[Any, Any]
        reveal_type(request.params)
        # Modules put attributes of their own on the request.
        request.cart = request.session.get("cart")
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        items = request.env["shop.item"].search([("nope", "=", 1)])
        return str(items.ids) + str(request.cart)

    @http.route("/shop/own", type="http", auth="public")
    def own(self, **kwargs):
        # 17 18 ! "Shop" has no attribute "env"  [attr-defined]
        # 19 20 ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        items = self.env["shop.item"].search([("nope", "=", 1)])
        # 17 18 > Any
        # 19 20 > shop.item
        reveal_type(items)
        return str(items.ids)

    def sitemap_items(env, rule, qs):
        # > shop.item
        reveal_type(env["shop.item"])
        # ! Odoo model "shop.item" has no field "nope"; did you mean "note"?  [odoo-domain]
        for item in env["shop.item"].search([("nope", "=", 1)]):
            yield {"loc": f"/shop/{item.id}"}

    @http.route("/shop/items", type="http", auth="public", website=True, sitemap=sitemap_items)
    def items(self, **kwargs):
        return ""
