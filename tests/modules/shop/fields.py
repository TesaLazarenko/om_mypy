# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo import fields


class Packed(fields.Json):
    """A field of the module with parameters of its own."""

    packing = "plain"

    def __init__(self, string=fields.Json.string, base_type=dict, **kwargs):
        super().__init__(string=string, packing=base_type.__name__, **kwargs)
