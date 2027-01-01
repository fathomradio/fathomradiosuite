#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Fail if source, docs, or tests use a callsign that is not fictional.

The allowed callsigns and the example grid live in example-calls.txt
next to this file. A callsign is a prefix, one area digit, and a suffix
of two to four letters. The prefix is one or two letters, or a digit
plus one or two letters. A one-letter suffix is not flagged, because
that shape collides with short technical tokens. K1ABC is the only
allowed call whose suffix is shorter than four letters.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ALLOWLIST_PATH = ROOT / "scripts" / "example-calls.txt"
GRID = "FN31"
SHORT_CALL = "K1ABC"
REQUIRED_CALLS = ("N0CALL", "K1ABC", "K1AMXT", "DL1AMXT")

# Prefix, then the area digit, then a suffix of 2-4 letters.
# The prefix is one or two letters, or a digit plus one or two letters.
CALL_BODY = (
    r"(?:[A-Z]{1,2}[0-9]|[0-9][A-Z][0-9]|[0-9][A-Z]{2}[0-9])[A-Z]{2,4}"
)
CALL_SCAN = re.compile(
    rf"(?<![A-Za-z0-9])({CALL_BODY})(?![A-Za-z0-9])",
    re.IGNORECASE,
)
CALL_FULL = re.compile(rf"{CALL_BODY}\Z", re.IGNORECASE)
GRID_FULL = re.compile(r"[A-R]{2}[0-9]{2}\Z")

# CI checks the shared crates out in .foundation.
SKIP_DIRS = {".git", ".foundation", "target"}
SKIP_FILES = {"Cargo.lock"}
SUFFIXES = {".rs", ".md", ".toml", ".txt", ".sh", ".py"}


def suffix(call: str) -> str:
    """Return the letters after the last digit."""
    last_digit = max(index for index, char in enumerate(call) if char.isdigit())
    return call[last_digit + 1 :]


def fail(message: str) -> None:
    print(message, file=sys.stderr)
    raise SystemExit(1)


def load_allowlist(path: Path) -> set[str]:
    if not path.is_file():
        fail(f"missing allowlist: {path}")
    calls: set[str] = set()
    saw_grid = False
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        for token in line.split():
            upper = token.upper()
            if upper == GRID:
                saw_grid = True
                continue
            if GRID_FULL.fullmatch(upper):
                fail(f"{path.name}:{lineno}: {upper} is not the example grid {GRID}")
            if not CALL_FULL.fullmatch(upper):
                fail(f"{path.name}:{lineno}: {token!r} is not a callsign or {GRID}")
            if len(suffix(upper)) < 4 and upper != SHORT_CALL:
                fail(
                    f"{path.name}:{lineno}: {upper} is a short call; "
                    f"{SHORT_CALL} is the only one allowed"
                )
            calls.add(upper)
    missing = [call for call in REQUIRED_CALLS if call not in calls]
    if missing or not saw_grid:
        detail = ", ".join(missing)
        if not saw_grid:
            detail = f"{detail}, {GRID}".strip(", ")
        fail(f"{path.name}: missing required example(s): {detail}")
    return calls


def iter_source_files(root: Path):
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root)
        if any(part in SKIP_DIRS for part in relative.parts):
            continue
        if path.name in SKIP_FILES or path.suffix not in SUFFIXES:
            continue
        yield path


def main() -> int:
    calls = load_allowlist(ALLOWLIST_PATH)
    violations: list[str] = []
    seen: set[tuple[str, int, str]] = set()
    for path in iter_source_files(ROOT):
        relative = path.relative_to(ROOT)
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            violations.append(f"{relative}: not valid UTF-8")
            continue
        for lineno, line in enumerate(text.splitlines(), 1):
            for match in CALL_SCAN.finditer(line):
                token = match.group(1).upper()
                key = (str(relative), lineno, token)
                if token not in calls and key not in seen:
                    seen.add(key)
                    violations.append(f"{relative}:{lineno}: {token}")
    if violations:
        print("callsign not in scripts/example-calls.txt:", file=sys.stderr)
        for item in violations:
            print(f"  {item}", file=sys.stderr)
        return 1
    print(f"example call check: ok ({len(calls)} calls)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
