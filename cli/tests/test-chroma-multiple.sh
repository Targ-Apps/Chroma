#!/usr/bin/env bash
# `chroma multiple`: the CLI runs its own program from $CHROMA_HOME/modules, and only from there. Needs cargo; no Godot.
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="$CLI_DIR/chroma.sh"
CRATE="$CLI_DIR/modules/multiple"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/chroma-multiple-test.XXXXXX")"
trap 'rm -rf -- "$tmp"' EXIT
export CHROMA_NO_COLOR=1 CHROMA_MULTIPLE_HOME="$tmp/runtime"
fail() { echo "FAIL $1" >&2; cat "$tmp/out" >&2; exit 1; }

cargo build --quiet --locked --manifest-path "$CRATE/Cargo.toml" --target-dir "$CRATE/target"
export CHROMA_HOME="$tmp/chroma-home"
unset CHROMA_CLI

# A program with the same name on PATH is never used.
mkdir -p "$tmp/bin"; printf '#!/bin/sh\necho shadow\n' >"$tmp/bin/chroma-multiple"; chmod +x "$tmp/bin/chroma-multiple"
export PATH="$tmp/bin:$PATH"
if bash "$CLI" multiple help >"$tmp/out" 2>&1; then fail "it must fail when it is not installed"; fi
grep -q "chroma install" "$tmp/out" || fail "it must say how to install it"
! grep -q shadow "$tmp/out" || fail "programs on PATH must not be used"
printf 'PASS only the program installed with the CLI is used\n'

mkdir -p "$CHROMA_HOME/modules"; cp "$CRATE/target/debug/chroma-multiple" "$CHROMA_HOME/modules/"
if "$CHROMA_HOME/modules/chroma-multiple" help >"$tmp/out" 2>&1; then fail "it must refuse to run without the CLI"; fi
grep -q 'run: chroma multiple' "$tmp/out" || fail "it must point to chroma multiple"
printf 'PASS the program refuses to run outside the CLI\n'

(cd "$tmp" && bash "$CLI" multiple new my-app >"$tmp/out" 2>&1) || fail "chroma multiple new"
[ -f "$tmp/my-app/src/lib.rs" ] && [ -f "$tmp/my-app/godot/project.godot" ] || fail "the app must be complete"
code=0; bash "$CLI" multiple run "$tmp/my-app" --no-build >"$tmp/out" 2>&1 || code=$?
[ "$code" = 1 ] && grep -q 'chroma multiple install' "$tmp/out" || fail "run must ask for the runtime"
printf 'PASS chroma multiple creates an app and keeps the exit code\n'

grep -q 'capabilities = \["internet"\]' "$tmp/my-app/Cargo.toml" || fail "a new app must declare its Android capabilities"
if JAVA_HOME=/nope ANDROID_HOME=/nope bash "$CLI" multiple android >"$tmp/out" 2>&1; then fail "android must fail when tools are missing"; fi
grep -q 'JAVA_HOME is /nope' "$tmp/out" && grep -q 'platforms;android-' "$tmp/out" || fail "android must say what is missing"
printf 'PASS chroma multiple android says which tools are missing\n'

if bash "$CLI" nope >"$tmp/out" 2>&1; then fail "an unknown command must fail"; fi
grep -q 'Unknown command: nope' "$tmp/out" || fail "unknown command message"
bash "$CLI" help >"$tmp/out" 2>&1; grep -q 'multiple <install.*android' "$tmp/out" || fail "help must document it"
printf 'PASS help documents it and unknown commands are refused\n'
