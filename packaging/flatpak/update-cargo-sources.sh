#!/usr/bin/env bash
# Regenerate cargo-sources.json for offline Flatpak builds from Cargo.lock.
# Needs python3 (with aiohttp, PyYAML and tomlkit), cargo, curl, and tar.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT"
OUT="$ROOT/packaging/flatpak/cargo-sources.json"
GEN_REV=9d86d336a39b9af38b86f114b6ce5820fe260f91
GEN_URL="https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$GEN_REV/cargo/flatpak-cargo-generator.py"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

curl -fsSL "$GEN_URL" -o "$TMP/flatpak-cargo-generator.py"
python3 "$TMP/flatpak-cargo-generator.py" Cargo.lock -o "$TMP/outer.json"

# cubeb-sys builds a bundled Rust crate (cubeb-pulse-rs) from its own manifest, which is
# absent from the root Cargo.lock and so must be vendored alongside the outer crates.
read -r VERSION SUM < <(python3 - <<'EOF'
import re
text = open("Cargo.lock").read()
for block in text.split("[[package]]")[1:]:
    if re.search(r'^name = "cubeb-sys"$', block, re.M):
        version = re.search(r'^version = "(.*)"', block, re.M).group(1)
        checksum = re.search(r'^checksum = "(.*)"', block, re.M).group(1)
        print(version, checksum)
        break
EOF
)
curl -fsSL "https://static.crates.io/crates/cubeb-sys/cubeb-sys-$VERSION.crate" -o "$TMP/cubeb-sys.crate"
echo "$SUM  $TMP/cubeb-sys.crate" | sha256sum -c -
mkdir "$TMP/src"
tar -xzf "$TMP/cubeb-sys.crate" -C "$TMP/src"
# cubeb-sys's build script renames Cargo.toml.in to Cargo.toml before building it.
find "$TMP/src" -name Cargo.toml.in -exec sh -c 'mv "$1" "${1%.in}"' _ {} \;
INNER="$TMP/src/cubeb-sys-$VERSION/libcubeb/src/cubeb-pulse-rs"
(cd "$INNER" && cargo generate-lockfile)
python3 "$TMP/flatpak-cargo-generator.py" "$INNER/Cargo.lock" -o "$TMP/inner.json"

python3 - "$TMP/outer.json" "$TMP/inner.json" "$OUT" <<'EOF'
import json
import sys

with open(sys.argv[1]) as f:
    merged = json.load(f)
seen = {(s.get("dest"), s.get("dest-filename")) for s in merged}
with open(sys.argv[2]) as f:
    for source in json.load(f):
        key = (source.get("dest"), source.get("dest-filename"))
        if key not in seen:
            merged.append(source)
            seen.add(key)
with open(sys.argv[3], "w") as f:
    json.dump(merged, f, indent=4)
    f.write("\n")
EOF
echo "Wrote $OUT"
