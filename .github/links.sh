#!/bin/sh
# Copyright 2026 Taras Shabaranskyi
# SPDX-License-Identifier: Apache-2.0

# Writes the requirements with which pip takes the package of a release for its machine.
# links.sh <directory with the packages> <address of the files of the release>
set -eu
line() {
  set -- "$2" "$3" "$1"/om_mypy-*"$4".whl
  test $# = 3 && test -f "$3"
  sum=$(sha256sum "$3" | cut -d ' ' -f 1)
  echo "om_mypy @ $1/$(basename "$3")#sha256=$sum ; $2"
}
line "$1" "$2" "sys_platform == 'linux' and platform_machine == 'x86_64'" _x86_64
line "$1" "$2" "sys_platform == 'linux' and platform_machine == 'aarch64'" _aarch64
