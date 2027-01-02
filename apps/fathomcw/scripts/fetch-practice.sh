#!/bin/sh
# Download the code-practice recordings named in bench/practice/manifest.json.
# The audio stays in bench/cache and is not committed. Checksums are the ones
# recorded when this set was frozen.
set -eu
cd "$(dirname "$0")/.."
manifest=bench/practice/manifest.json
cache=bench/cache/practice
mkdir -p "$cache"
python3 - "$manifest" "$cache" <<'PY'
import hashlib, json, pathlib, sys, urllib.request
manifest, cache = sys.argv[1], pathlib.Path(sys.argv[2])
data = json.loads(pathlib.Path(manifest).read_text())
opener = urllib.request.build_opener()
opener.addheaders = [("User-Agent", "Mozilla/5.0")]
for entry in data["files"]:
    for kind in ("audio", "text"):
        name = entry[kind]
        dest = cache / name
        url = entry[kind + "_url"]
        expect = entry[kind + "_sha256"]
        if dest.exists() and hashlib.sha256(dest.read_bytes()).hexdigest() == expect:
            print(f"ok {name}")
            continue
        print(f"get {url}")
        with opener.open(url, timeout=120) as response:
            dest.write_bytes(response.read())
        got = hashlib.sha256(dest.read_bytes()).hexdigest()
        if got != expect:
            sys.exit(f"{name} checksum {got} != {expect}")
        print(f"saved {name}")
PY
