#!/usr/bin/env bash
# Modules: `chroma <name>` runs the external program chroma-<name>. Offline; a script stands in for the module.
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="$CLI_DIR/chroma.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/chroma-modules-test.XXXXXX")"
trap 'rm -rf -- "$tmp"' EXIT
export CHROMA_HOME="$tmp/chroma-home" CARGO_HOME="$tmp/cargo" CHROMA_NO_COLOR=1 PATH="$tmp/bin:/usr/bin:/bin"
fail() { echo "FAIL $1" >&2; cat "$tmp/out" >&2; exit 1; }
module() { mkdir -p "$(dirname "$1")"; printf '#!/bin/sh\necho "%s:$#:$*"\nexit 7\n' "$2" >"$1"; chmod +x "$1"; }

if bash "$CLI" multiple path >"$tmp/out" 2>&1; then fail "a missing module must fail"; fi
grep -q "'multiple' module is not installed" "$tmp/out" || fail "it must say how to install the module"
if bash "$CLI" nope >"$tmp/out" 2>&1; then fail "an unknown command must fail"; fi
grep -q 'Unknown command: nope' "$tmp/out" || fail "unknown command message"
printf 'PASS a missing module and an unknown command are explained\n'

module "$tmp/cargo/bin/chroma-multiple" cargo
code=0; bash "$CLI" multiple run "my app" -- -x >"$tmp/out" 2>&1 || code=$?
[ "$code" = 7 ] || fail "the exit code of the module must be kept (got $code)"
[ "$(cat "$tmp/out")" = 'cargo:4:run my app -- -x' ] || fail "arguments must arrive untouched and nothing else be printed"
printf 'PASS a module in the Cargo bin directory gets its arguments, and its exit code is kept\n'

module "$tmp/bin/chroma-multiple" path
bash "$CLI" multiple >"$tmp/out" 2>&1 || true
[ "$(cat "$tmp/out")" = 'path:0:' ] || fail "PATH goes before the Cargo bin directory"
module "$tmp/bin/chroma-fs" shadow
bash "$CLI" fs nope >"$tmp/out" 2>&1 || true
! grep -q shadow "$tmp/out" || fail "a module must not replace a built-in command"
if bash "$CLI" ../bin/chroma-multiple >"$tmp/out" 2>&1 || grep -q '^path:' "$tmp/out"; then fail "a path is not a module name"; fi
printf 'PASS PATH goes first, built-in commands win and paths are refused\n'

bash "$CLI" help >"$tmp/out" 2>&1; grep -q '<module>' "$tmp/out" || fail "help must document modules"
printf 'PASS help documents modules\n'
