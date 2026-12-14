#!/usr/bin/env bash
# Builds a throw-away CHROMA_HOME from this checkout for tests and CI, without running `chroma install`:
#
#   scripts/provision-test-home.sh <engine-binary> <destination>
#   CHROMA_HOME=<destination> bash tests/test-chroma-cli.sh
#
# The engine is whatever binary you pass (a debug build is fine); templates, plugins, legacy-lib registry and the wasm engine
# (pkg/) come from the repository, so the suite exercises the code of the commit under test.
set -euo pipefail

ENGINE="${1:?usage: provision-test-home.sh <engine-binary> <destination>}"
DEST="${2:?usage: provision-test-home.sh <engine-binary> <destination>}"
CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMA_DIR="$(cd -- "$CLI_DIR/.." && pwd)"
[ -x "$ENGINE" ] || { echo "engine binary not executable: $ENGINE" >&2; exit 2; }
[ -d "$CHROMA_DIR/pkg" ] || { echo "Chroma/pkg (the wasm engine) is missing" >&2; exit 2; }

rm -rf "$DEST"
mkdir -p "$DEST/bin" "$DEST/templates" "$DEST/plugins" "$DEST/engine-src" "$DEST/schemas"
cp "$ENGINE" "$DEST/bin/engine"
cp "$CHROMA_DIR/VERSION" "$DEST/VERSION"
cp -R "$CLI_DIR/legacy-libs" "$DEST/legacy-libs"
cp -R "$CHROMA_DIR/pkg" "$DEST/engine-src/pkg"
EXCLUDES=(--exclude pkg --exclude __visual__ --exclude .chroma --exclude test/ --exclude scripts/ --exclude CONTRIBUTING.md)
for t in static dynamic standard; do rsync -a "${EXCLUDES[@]}" "$CLI_DIR/examples/$t/" "$DEST/templates/$t/"; done
[ -d "$CHROMA_DIR/../targ-apps-docs/public/schemas" ] && cp -R "$CHROMA_DIR/../targ-apps-docs/public/schemas/." "$DEST/schemas/"
for p in chroma-fs chroma-router chroma-style chroma-t2t; do rsync -a "${EXCLUDES[@]}" --exclude /chroma-fs.json --exclude /CHANGELOG.md "$CLI_DIR/plugins/$p/" "$DEST/plugins/$p/"; done
[ -f "$CLI_DIR/examples/README.md" ] && cp "$CLI_DIR/examples/README.md" "$DEST/templates/README.md" || true
echo "CHROMA_HOME ready at $DEST (engine $("$DEST/bin/engine" help >/dev/null 2>&1 && echo ok))"
