# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields, models


class Closing(models.AbstractModel):
    _name = "shop.closing"
    _description = "Closes documents"

    res_model = fields.Char()

    def close(self):
        for document in self:
            document.stage = "done"
            # ! Odoo model "shop.closing" has no attribute "stgae"  [attr-defined]
            document.stgae = "done"
        self.search([]).stage = "done"
        self.env[self.res_model].browse(1).name = "x"


class Document(models.Model):
    _name = "shop.document"
    _inherit = "shop.closing"
    _description = "Document"

    stage = fields.Char()
    total = fields.Float()

    def write(self, vals):
        if vals.get("totla") or "totla" in vals:
            # ! Odoo model "shop.document" has no attribute "totla"; did you mean "total"?  [attr-defined]
            print(self.totla)
            # ! Odoo model "shop.document" has no field "totla"; did you mean "total"?  [odoo-field]
            self.create({"totla": 2})
        for document in self:
            if "paid" in document and "due" in self.env["shop.document"]:
                document.paid = document.due
            # ! Odoo model "shop.document" has no attribute "totla"; did you mean "total"?  [attr-defined]
            document.totla = 1
            document.total = document.stage and len(document.stage)
            document.total = "1.5"
            # ! Incompatible types in assignment  [assignment]
            document.total = "x"
        return super().write(vals)
