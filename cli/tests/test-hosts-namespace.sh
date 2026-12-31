#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/home/bin" "$tmp/project"
cat > "$tmp/home/bin/engine" <<'ENGINE'
#!/usr/bin/env bash
printf '%s\n' "$@" > "$CHROMA_CAPTURE"
ENGINE
chmod +x "$tmp/home/bin/engine"

run_dev() {
    (cd "$tmp/project" && CHROMA_HOME="$tmp/home" CHROMA_CAPTURE="$tmp/args" "$repo_root/cli/chroma.sh" dev)
}

cat > "$tmp/project/chroma.json" <<'JSON'
{
  "hosts": {
    "olimpo": {
      "port": 9180,
      "mode": "dynamic",
      "desktop": true,
      "hotReload": false,
      "entry": "host.html"
    }
  },
  "mode": "static",
  "dev": { "port": 4321, "desktop": false },
  "hotReload": true
}
JSON
run_dev
grep -Fxq '4321' "$tmp/args"
grep -Fxq -- '--reload' "$tmp/args"
if grep -Fxq '9180' "$tmp/args" || grep -Fxq -- '--no-reload' "$tmp/args"; then
    echo 'host settings changed Chroma dev options' >&2
    exit 1
fi

cat > "$tmp/project/chroma.json" <<'JSON'
{ "mode": "static", "dev": { "port": 4545, "desktop": false }, "hotReload": false }
JSON
run_dev
grep -Fxq '4545' "$tmp/args"
grep -Fxq -- '--no-reload' "$tmp/args"
echo 'PASS hosts namespace and regular manifest settings'
