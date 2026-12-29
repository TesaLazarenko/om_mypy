# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import _, models


class Item(models.Model):
    _inherit = "shop.item"

    def _reads(self):
        # > shop.item
        reveal_type(self)
        # > int
        reveal_type(self.id)
        # > Any
        reveal_type(self.parent_id.id.origin or self.id.ref)
        # ! "int" has no attribute "original"  [attr-defined]
        self.id.original
        if self.id.origin:
            self.search([("id", "!=", self.id.origin)])
        # > list[int]
        reveal_type(self.ids)
        # > str | Literal[False]
        reveal_type(self.name)
        # > str
        reveal_type(self.code)
        # > str
        reveal_type(self.note)
        # > int
        reveal_type(self.sequence)
        # > float
        reveal_type(self.price)
        # > float
        reveal_type(self.total)
        # > str
        reveal_type(self.state)
        # > bool
        reveal_type(self.is_done)
        # > datetime.date | Literal[False]
        reveal_type(self.day)
        # > datetime.datetime
        reveal_type(self.moment)
        # > str | Literal[False]
        reveal_type(self.text)
        # 17 18 19 > bytes | Literal[False]
        # 20 > odoo.tools.binary.BinaryValue
        reveal_type(self.picture)
        # > Any
        reveal_type(self.data)
        # > base:res.partner
        reveal_type(self.partner_id)
        # > shop.item
        reveal_type(self.child_ids)
        # > shop.tag
        reveal_type(self.tag_ids)
        # > BaseModel | Literal[False]
        reveal_type(self.target)
        # > str | Literal[False]
        reveal_type(self.country_code)
        # > str
        reveal_type(self.display_name)
        # > datetime.datetime
        reveal_type(self.create_date)
        # > base:res.users
        reveal_type(self.create_uid)
        # > str
        reveal_type(self.partner_id.country_id.code)
        # ! Odoo model "shop.item" has no attribute "nmae"; did you mean "name"?  [attr-defined]
        self.nmae
        # ! Odoo model "shop.tag" has no attribute "namee"; did you mean "name"?  [attr-defined]
        self.tag_ids.namee
        # The class that adds this field is in a file that Odoo loads later.
        # > str | Literal[False]
        reveal_type(self.added_later)
        # A module that extends this one adds a field that this one cannot see.
        # ! Odoo model "shop.item" has no attribute "extra"  [attr-defined]
        self.extra
        for field in self._fields.values():
            self[field.name]

    def _computed_name(self, name: str) -> None:
        """Nothing is known about a model whose name the code computes."""
        self.env[name]._run_jobs()
        type(self.env[name])._run_jobs(self.env[name])
        type(self.env[name])._jobs_at_once = 1
        self.env.registry[name]._run_jobs
        # > shop.tag
        reveal_type(self.env["shop.tag"])
        # ! "type[Tag]" has no attribute "_run_jobs"  [attr-defined]
        type(self.env["shop.tag"])._run_jobs
        # ! "type[Tag]" has no attribute "_run_jobs"  [attr-defined]
        self.env.registry["shop.tag"]._run_jobs

    def _environment(self):
        # > base:res.users
        reveal_type(self.env.user)
        # > base:res.company
        reveal_type(self.env.company)
        # > base:res.company
        reveal_type(self.env.companies)
        # > shop.tag
        reveal_type(self.env["shop.tag"])
        # > odoo.sql_db.Cursor
        reveal_type(self.env.cr)
        # > int
        reveal_type(self.env.uid)
        # > dict[Any, Any]
        reveal_type(self.env.context)
        # > base:res.company
        reveal_type(self.env.ref("base.main_company"))
        # > shop.item
        reveal_type(self.sudo().with_context(active_test=False).with_company(1))
        self.env.cr.execute("SELECT 1")
        # ! Unknown Odoo model "shop.tga"  [odoo-model]
        self.env["shop.tga"]
        # ! Unknown Odoo model "shop.itm"; did you mean "shop.item"?  [odoo-model]
        self.env["shop.itm"]
        # ! Odoo model "shop.far" belongs to the module "shop_far", which is not among the dependencies of "shop"  [odoo-depends]
        self.env["shop.far"]
        return _("Done")

    def _any_records(self, record: models.BaseModel):
        # > str
        reveal_type(record._name)
        self.env[record._name].browse(record.ids)
