# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Tables(models.Model):
    _name = "shop.tables"
    _description = "Tables"

    code = fields.Char()
    size = fields.Integer()
    total = fields.Integer(compute="_compute_total")

    # 19 20 ! Odoo ignores "_sql_constraints" since 19.0: use models.Constraint  [odoo-field]
    _sql_constraints = [
        ("code_size", "UNIQUE(code, size, create_uid)", "One of each"),
        ("size", "CHECK(size > 0 OR (code != 'a cod' AND char_length(code) = 2))", "Positive"),
        # ! Odoo model "shop.tables" has no field "cod"; did you mean "code"?  [odoo-field]
        ("cod", "UNIQUE(cod)", "One of each"),
        # ! Field "total" of "shop.tables" is not stored: it has no column  [odoo-field]
        ("total", "CHECK(total > 0)", "Positive"),
    ]

    # 17 18 ! Module has no attribute "Constraint"  [attr-defined]
    _size = models.Constraint("CHECK(size > 0)", "Positive")
    # ! Odoo model "shop.tables" has no field "sise"; did you mean "size"?  [odoo-field]
    # 17 18 ! Module has no attribute "Index"  [attr-defined]
    _wrong = models.Index("(code, sise DESC) WHERE code IS NOT NULL")

    # 17 18 ! Module has no attribute "Constraint"  [attr-defined]
    # 19 20 ! Odoo cannot load the class: the name "code_unique" of models.Constraint must start with "_"  [odoo-field]
    code_unique = models.Constraint("UNIQUE(code)", "One of each")
    # 17 18 ! Module has no attribute "UniqueIndex"  [attr-defined]
    # 19 20 ! Odoo cannot load the class: the name "by_size" of models.UniqueIndex must start with "_"  [odoo-field]
    by_size = models.UniqueIndex(lambda registry: "(size)")

    def _compute_total(self):
        for table in self:
            table.total = table.size

    def _open(self):
        action = {
            "type": "ir.actions.act_window",
            "res_model": "shop.item",
            # ! No search view has a filter or a field "slod"  [odoo-field]
            "context": {"search_default_sold": 1, "search_default_slod": 1},
        }
        context = {"search_default_sold": 1}
        # ! No search view has a filter or a field "slod"  [odoo-field]
        context["search_default_slod"] = 1
        # ! No search view has a filter or a field "slod"  [odoo-field]
        self.with_context(search_default_sold=1, search_default_slod=1)
        if self.env.context.get("search_default_read"):
            return {}
        return {**action, **context, "search_default_read": 1}
