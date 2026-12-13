#!/usr/bin/env bash
# `chroma multiple`: the runtime Chroma-Multiple apps run on is provisioned and launched by the CLI.
# Offline: a fake Godot stands in for the official binary (no download, no cargo).
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="$CLI_DIR/chroma.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/chroma-multiple-test.XXXXXX")"
trap 'rm -rf -- "$tmp"' EXIT
export CHROMA_MULTIPLE_HOME="$tmp/home" CHROMA_HOME="$tmp/chroma-home" CHROMA_NO_COLOR=1
ver="4.6-stable"

fake="$tmp/godot-fake"
cat >"$fake" <<'EOS'
#!/usr/bin/env bash
if [ "${1:-}" = "--version" ]; then echo "4.6.stable.fake"; exit 0; fi
echo "GODOT-ARGS: $*"
echo "GODOT-ENV: ${CATALOG_FORM:-}"
EOS
chmod +x "$fake"
wrong="$tmp/godot-wrong"
printf '#!/usr/bin/env bash\necho 3.5.stable\n' >"$wrong"; chmod +x "$wrong"

# not installed yet
if bash "$CLI" multiple path >"$tmp/out" 2>&1; then echo "path must fail before install" >&2; exit 1; fi
grep -q 'chroma multiple install' "$tmp/out"
printf 'PASS path asks to install the runtime first\n'

# a binary of another version is refused
if bash "$CLI" multiple install --from "$wrong" >"$tmp/out" 2>&1; then echo "wrong version must be refused" >&2; exit 1; fi
grep -q "is not Godot $ver" "$tmp/out"
printf 'PASS install --from refuses another Godot version\n'

# adopt the fake one
if ! bash "$CLI" multiple install --from "$fake" >"$tmp/out" 2>&1; then
    # the fake reports 4.6.stable.fake: the version check accepts "4.6.*"
    cat "$tmp/out" >&2; exit 1
fi
bin="$(bash "$CLI" multiple path | tail -1)"
[ -x "$bin" ] && case "$bin" in "$CHROMA_MULTIPLE_HOME"/godot-"$ver"/*) ;; *) echo "unexpected path $bin" >&2; exit 1 ;; esac
[ "$(bash "$CLI" multiple version | tail -1)" = "4.6.stable.fake" ]
printf 'PASS install --from provisions the runtime and path/version report it\n'

# run: validates the app directory, passes the scene, the Godot args and the environment
app="$tmp/app"; mkdir -p "$app/godot"
if bash "$CLI" multiple run --no-build "$app" >"$tmp/out" 2>&1; then echo "run must need Cargo.toml" >&2; exit 1; fi
grep -q 'no Cargo.toml' "$tmp/out"
printf '[package]\nname = "x"\n' >"$app/Cargo.toml"
if bash "$CLI" multiple run --no-build "$app" >"$tmp/out" 2>&1; then echo "run must need project.godot" >&2; exit 1; fi
grep -q 'godot/project.godot' "$tmp/out"
: >"$app/godot/project.godot"
CATALOG_FORM=phone bash "$CLI" multiple run --no-build "$app" --scene res://catalog.tscn -- --headless >"$tmp/out" 2>&1
grep -q "GODOT-ARGS: --path $app/godot res://catalog.tscn --headless" "$tmp/out"
grep -q 'GODOT-ENV: phone' "$tmp/out"
printf 'PASS run launches the runtime on <app>/godot with the scene, extra args and environment\n'

bash "$CLI" multiple help >"$tmp/out" 2>&1; grep -q 'chroma multiple run' "$tmp/out"
bash "$CLI" help >"$tmp/out" 2>&1; grep -q 'multiple <install|path|version|build|run>' "$tmp/out"
printf 'PASS help documents the command\n'
