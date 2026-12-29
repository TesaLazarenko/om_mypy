#!/bin/sh
# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

# Puts the package odoo of all versions that the tests need into a directory.
set -eu
for version in 17.0 18.0 19.0 20.0; do
  git clone --quiet --depth 1 --branch "$version" --filter=blob:none --sparse \
    https://github.com/odoo/odoo.git "$1/$version"
  git -C "$1/$version" sparse-checkout set odoo
done
