"""Print the licence texts of every crate that a program is built from.

usage: licenses.py TARGET CRATE...
"""

import json
import pathlib
import subprocess
import sys

target, wanted = sys.argv[1], sys.argv[2:]
meta = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
        check=True,
        capture_output=True,
    ).stdout
)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

todo = [p["id"] for p in meta["packages"] if p["name"] in wanted and p["source"] is None]
if len(todo) != len(wanted):
    sys.exit("a crate is not in the workspace")
seen = set(todo)
while todo:
    for dep in nodes[todo.pop()]["deps"]:
        linked = any(kind["kind"] is None for kind in dep["dep_kinds"])
        if linked and dep["pkg"] not in seen:
            seen.add(dep["pkg"])
            todo.append(dep["pkg"])

tree = ["cargo", "tree", "--locked", "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}"]
for name in wanted:
    tree += ["-p", name]
inside = {" ".join(line.split()[:2]) for line in subprocess.run(tree, check=True, capture_output=True, text=True).stdout.splitlines()}

print("The programs in this package contain these libraries, under their own licences.")
bare = []
shown = {}
for package in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    if package["source"] is None or f"{package['name']} v{package['version']}" not in inside:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    texts = sorted(
        f
        for f in folder.iterdir()
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))
    )
    print(f"\n{'=' * 72}\n{package['name']} {package['version']}: {package['license']}")
    if package["authors"]:
        print("Authors: " + ", ".join(a.split(" <")[0] for a in package["authors"]))
    if package["repository"]:
        print(package["repository"])
    if not texts:
        bare.append(f"{package['name']} ({package['license']})")
    for text in texts:
        words = text.read_text(errors="replace").strip()
        first = shown.setdefault(" ".join(words.split()), f"{text.name} of {package['name']}")
        own = first == f"{text.name} of {package['name']}"
        print(f"\n--- {text.name}\n{words}" if own else f"\n--- {text.name}: the same text as {first}")
if bare:
    print("without a licence file: " + ", ".join(bare), file=sys.stderr)
