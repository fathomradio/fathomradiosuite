#!/usr/bin/env bash
# Checks that every call-shaped word in the repository is a listed
# fictional example. See scripts/check-example-calls.py.
exec python3 "$(dirname "$0")/check-example-calls.py" "$@"
