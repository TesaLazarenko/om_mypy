# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import models


class Referring(models.Model):
    _name = "shop.referring"
    _description = "Referring"

    def _records(self, name: str):
        # > shop.item
        reveal_type(self.env.ref("shop.first"))
        # > shop.item
        reveal_type(self.env.ref("shop.second"))
        # > base:res.company
        reveal_type(self.env.ref("base.main_company"))
        # > base:res.partner
        reveal_type(self.env.ref("base.user_admin_res_partner"))
        # > base:ir.actions.server
        reveal_type(self.env.ref("base.autovacuum_job_ir_actions_server"))
        # > shop.item
        reveal_type(self.env.ref("shop.first", raise_if_not_found=False))
        # > base:res.groups | None
        reveal_type(self.env.ref("shop_far.group", raise_if_not_found=False))
        # > Any
        reveal_type(self.env.ref(name))
        self.env.ref("base.model_res_partner")
        self.env.ref("elsewhere.nothing", raise_if_not_found=False)
        self.env.ref(f"shop.{name}")
        self.env.ref("shop.made_here")
        self.env.ref("shop.made_in_static")
        self.env.ref("shop.level_7_item")
        self.env.ref("made_module.thing")

    def _mistakes(self):
        # ! Unknown XML id "shop.secnd"; did you mean "shop.second"?  [odoo-xmlid]
        self.env.ref("shop.secnd", raise_if_not_found=False)
        # ! Unknown XML id "base.main_partnr"; did you mean "base.main_partner"?  [odoo-xmlid]
        self.env.ref("base.main_partnr", False)
        # ! Unknown XML id "shop.frist"; did you mean "shop.first"?  [odoo-xmlid]
        self.env.ref("shop.frist")
        # ! Unknown XML id "nowhere.zebra"  [odoo-xmlid]
        self.env.ref("nowhere.zebra")
        # ! XML id "shop.first" is a record of "shop.item", not of "res.groups"  [odoo-xmlid]
        self.env.user.has_group("shop.first")
        self.env.user.has_group("base.group_user")
        self.env.user.has_group("shop_far.group")
        # ! XML id "shop.page" is a record of "ir.ui.view", not of "ir.actions."  [odoo-xmlid]
        self.env["ir.actions.act_window"]._for_xml_id("shop.page")
        self.env["ir.actions.act_window"]._for_xml_id("shop.open")

    def _returned(self, name: str):
        if name:
            # ! Unknown XML id "shop.frist"; did you mean "shop.first"?  [odoo-xmlid]
            return self.env.ref("shop.frist")
        # ! Unknown XML id "shop.frist"; did you mean "shop.first"?  [odoo-xmlid]
        return str(self.env.ref("shop.frist"))

    def _in_code_that_makes_records(self, name: str):
        self.env["ir.model.data"].search([("name", "=", f"shop.{name}_{name}")])
        # ! Unknown XML id "shop.managres"  [odoo-xmlid]
        return self.env.user.has_group("shop.managres")

    def _mixed(self):
        mixed = {"item": self.env.ref("shop.first"), "count": 1, "names": {"a": self, "b": 1}}
        # > shop.item
        reveal_type(mixed["item"])
        # ! Odoo model "shop.item" has no attribute "nothing"  [attr-defined]
        mixed["item"].nothing
        # > int
        reveal_type(mixed["count"])
        mixed["names"]["c"] = 2
        # > shop.item
        reveal_type(mixed.get("item"))
        # > Any
        reveal_type(mixed["names"])
        for name, value in mixed.items():
            # > str
            reveal_type(name)
            # > Any
            reveal_type(value)
        for value in mixed.values():
            value.anything()
        given = {"item": self.env.ref("shop.first"), "count": 1}
        str(given)
        # > Any
        reveal_type(given["item"])
        for one in [self.env.ref("shop.first"), 1, "x"]:
            one.anything()
