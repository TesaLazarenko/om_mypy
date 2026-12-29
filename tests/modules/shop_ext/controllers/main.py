# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

from odoo.addons.shop.controllers.main import Shop


class ShopExtended(Shop):
    """Odoo joins it with `ShopMore`, which extends the same controller."""

    def _more_values(self, count: int) -> dict[str, int]:
        # > dict[str, int]
        reveal_type(super()._more_values(count))
        # ! Argument 1 to "_more_values" of "ShopMore" has incompatible type "str"; expected "int"  [arg-type]
        super()._more_values("x")
        # ! "_apart" undefined in superclass  [misc]
        super()._apart()
        return super()._more_values(count)

    def _page(self):
        # ! "ShopExtended" has no attribute "_no_values"  [attr-defined]
        return self.shop() + self._no_values()
