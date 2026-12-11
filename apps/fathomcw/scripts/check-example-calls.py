#!/usr/bin/env python3
"""Every call-shaped word in the code, tests and docs must be one of the
example calls listed in scripts/example-calls.txt: a fixed, fictional set,
the misreadings of them that the tests feed the decoder, call shapes the
tests need, the NCDXF beacons Fathom recognises, and prefixes. A real
person's call never belongs in this repository; add a fictional one to the
list instead.

Rules for the list itself:
- An example station in the US format (K, N, W or AA-AL prefix) has a
  four-letter suffix (N0CALL, K1AMXT). The FCC never issues those, so no
  station can hold one. Only the calls under "Approved short examples" may
  be shorter.
- A misreading is at most two edits from an example station or a listed
  call shape.

Words are matched case-insensitively, with "_" as a word boundary, so calls
in identifiers and lowercase strings count too.

  scripts/check-example-calls.py          check, exit 1 on a stranger
  scripts/check-example-calls.py --list   print every call-shaped word found
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIST = "scripts/example-calls.txt"

# Prefix (one or two letters, a letter and a digit, or a digit and one or two
# letters), one or two digits, then one to four letters.
CALL = re.compile(
    r"(?<![A-Za-z0-9])((?:[A-Z][A-Z0-9]?|[0-9][A-Z]{1,2})[0-9]{1,2}[A-Z]{1,4})(?![A-Za-z0-9])",
    re.IGNORECASE,
)
SKIP_DIRS = {".git", "node_modules", "target", "dist", "pkg"}
SKIP_FILES = re.compile(
    r"(^|/)(Cargo\.lock|package-lock\.json)$"
    r"|^data/cty"
    r"|^packaging/hamlib/runtime/"
    r"|\.(png|svg|wav|ico|woff2?|icns|jpg|jpeg|gif|zip|gz|bz2|pdf|ttf|otf|wasm)$"
)
# Hex numbers, colours and string escapes ("\\nK1ABC") are not part of a word.
NOT_WORDS = re.compile(r"0x[0-9a-f_]+|#[0-9a-f]{3,8}\b|\\[nrt]", re.IGNORECASE)
US = re.compile(r"^([KNW][A-Z]?|A[A-L])([0-9])([A-Z]+)$")


def files():
    try:
        out = subprocess.run(
            ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True
        ).stdout
        names = [name for name in out.decode().split("\0") if name]
    except (OSError, subprocess.CalledProcessError):
        names = []
        for top, dirs, found in os.walk(ROOT):
            dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
            for name in found:
                names.append(os.path.relpath(os.path.join(top, name), ROOT))
    return [
        name
        for name in names
        if name != LIST and not SKIP_FILES.search(name.replace(os.sep, "/"))
    ]


def found_words():
    words = set()
    for name in files():
        try:
            with open(os.path.join(ROOT, name), encoding="utf-8") as handle:
                text = handle.read()
        except (OSError, UnicodeDecodeError):
            continue
        for match in CALL.finditer(NOT_WORDS.sub(" ", text)):
            word = match.group(1).upper()
            if re.search(r"[A-Z]", word):
                words.add(word)
    return words


def read_list():
    """Sections of the list: the "## name" line above each block of words."""
    sections = {}
    current = None
    with open(os.path.join(ROOT, LIST), encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line.startswith("## "):
                current = line[3:].strip()
                sections.setdefault(current, [])
            elif line and not line.startswith("#"):
                if current is None:
                    sys.exit(f"{LIST}: words before the first '## section' line")
                sections[current].extend(line.split())
    return sections


def distance(a, b):
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        prev, row[0] = row[0], i
        for j, y in enumerate(b, 1):
            prev, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, prev + (x != y))
    return row[-1]


def main():
    found = found_words()
    if sys.argv[1:] == ["--list"]:
        print("\n".join(sorted(found)))
        return 0
    sections = read_list()
    problems = []
    stations = sections.get("Example stations", [])
    approved = sections.get("Approved short examples", [])
    for call in stations:
        us = US.match(call)
        if us and len(us.group(3)) != 4 and call not in approved:
            problems.append(
                f"example station {call} needs a four-letter suffix (like N0CALL), or a place under 'Approved short examples'"
            )
    bases = stations + approved + sections.get("Call shapes the call checker must accept", [])
    for word in sections.get("Misreadings", []):
        if min((distance(word, base) for base in bases), default=99) > 2:
            problems.append(f"misreading {word} is more than two edits from every example station")
    allowed = {word for words in sections.values() for word in words}
    strangers = sorted(found - allowed)
    if strangers:
        problems.append(
            f"call-shaped words that are not in {LIST}:\n"
            + "\n".join(f"    {word}" for word in strangers)
            + "\n  Use a call from the list, or add a fictional one to it."
        )
    if problems:
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        return 1
    print(f"Example calls: all {len(found)} call-shaped words are listed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
