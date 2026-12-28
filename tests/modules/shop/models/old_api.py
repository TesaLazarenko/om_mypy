# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

import typing

from odoo import api, fields, models


class OldApi(models.Model):
    _name = "shop.old.api"
    _description = "Old API"

    name = fields.Char()

    @api.model_create_multi
    def create(self, vals_list):
        # > shop.old.api
        reveal_type(self)
        records = super().create(vals_list)
        # > shop.old.api
        reveal_type(records)
        return records

    def write(self, vals):
        # > Literal[True]?
        reveal_type(super().write(vals))
        return super().write(vals)

    def search_it(self):
        # > shop.old.api
        reveal_type(self.create({"name": "x"}))
        # > shop.old.api
        reveal_type(self.search([], limit=1))
        # > shop.old.api
        reveal_type(self.copy())
        # > shop.old.api
        reveal_type(self.exists().ensure_one())
        # > Literal[True]
        reveal_type(self.unlink())
        done = self.write({})
        done = False
        return done

    def unlink(self) -> "typing.Literal[True]":
        done = super().unlink()
        # > Literal[True]
        reveal_type(done)
        return done

    def archive_all(self) -> "typing.Literal[True]":
        done = self.write({})
        # > Literal[True]
        reveal_type(done)
        return done

    def drop_all(self) -> bool:
        done = super().unlink()
        done = False
        return done


class OldApiKept(models.Model):
    """A model that leaves `write` to Odoo."""

    _name = "shop.old.kept"
    _description = "Old API Kept"

    def keep(self) -> "typing.Literal[True]":
        done = self.write({})
        # > Literal[True]
        reveal_type(done)
        return done

    def keep_or_act(self) -> "typing.Literal[True] | dict[str, str]":
        done = self.write({})
        if self:
            return {}
        return done

    def forget(self):
        done = self.write({})
        done = False
        return done
