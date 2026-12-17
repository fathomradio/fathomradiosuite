#!/bin/sh
# SPDX-License-Identifier: MIT

# Fail when source, docs, or tests use a callsign that is not on the
# fictional example list. The check is scripts/check-example-calls.py.

set -eu

cd "$(dirname "$0")/.."
exec python3 scripts/check-example-calls.py
