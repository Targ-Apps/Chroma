#!/usr/bin/env bash
# Smoke-test project creation and strict structural validation without Node, npm, or jq.
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="$CLI_DIR/chroma.sh"
CHROMA_HOME="${CHROMA_HOME:-}"
if [[ -z "$CHROMA_HOME" ]]; then
    printf 'Set CHROMA_HOME to a provisioned Chroma installation before running this suite.\n' >&2
    exit 2
fi
if [[ "$CHROMA_HOME" != /* ]]; then
    printf 'CHROMA_HOME must be an absolute path.\n' >&2
    exit 2
fi

if [[ ! -x "$CHROMA_HOME/bin/engine" ]]; then
    printf 'Missing CLI test prerequisite: executable %s/bin/engine\n' "$CHROMA_HOME" >&2
    exit 2
fi
for required in "$CHROMA_HOME/templates/static" "$CHROMA_HOME/templates/dynamic" \
    "$CHROMA_HOME/templates/standard" "$CHROMA_HOME/engine-src/pkg" \
    "$CHROMA_HOME/plugins/chroma-fs" "$CHROMA_HOME/plugins/chroma-router" \
    "$CHROMA_HOME/plugins/chroma-style"; do
    if [[ ! -d "$required" ]]; then
        printf 'Missing CLI test prerequisite: %s\nRun chroma install first or set CHROMA_HOME to a provisioned installation.\n' "$required" >&2
        exit 2
    fi
done

test_root="$(cd -- "${TMPDIR:-/tmp}" && pwd -P)"
tmp="$(mktemp -d "$test_root/chroma-cli-test.XXXXXX")"
cleanup() {
    local resolved
    resolved="$(cd -- "$tmp" && pwd -P)" || return 1
    case "$resolved" in
        "$test_root"/chroma-cli-test.*) rm -rf -- "$resolved" ;;
        *) printf 'Refusing to remove unexpected test directory: %s\n' "$resolved" >&2; return 1 ;;
    esac
}
trap cleanup EXIT

# Whitelist shell utilities so the test process cannot discover Node, npm, or jq even
# when those tools are installed on the host. The list covers the CLI's shell paths.
mkdir -p "$tmp/bin" "$tmp/projects"
for tool in awk bash basename cat cp curl date dirname find grep head kill mkdir mktemp mv pwd readlink rm sed sleep sort tail tr; do
    tool_path="$(type -P "$tool" || true)"
    if [[ -z "$tool_path" ]]; then
        printf 'Missing required test utility: %s\n' "$tool" >&2
        exit 2
    fi
    ln -s "$tool_path" "$tmp/bin/$tool"
done
# `chroma test` needs Firefox (and only Firefox). Expose it when it is installed; the section below is skipped when it is not.
firefox_path="${CHROMA_FIREFOX:-$(type -P firefox || true)}"
if [[ -n "$firefox_path" ]]; then
    ln -s "$firefox_path" "$tmp/bin/firefox"
    export CHROMA_FIREFOX="$tmp/bin/firefox"
fi
if [[ "${OSTYPE:-}" == msys* ]]; then
    # MSYS and Git for Windows executables need their runtime DLLs on PATH even
    # when the commands themselves are exposed through the isolated bin.
    export PATH="$tmp/bin:/usr/bin:/mingw64/bin"
else
    export PATH="$tmp/bin"
fi
for forbidden in node npm jq; do
    if command -v "$forbidden" >/dev/null 2>&1; then
        printf 'Forbidden command unexpectedly available on test PATH: %s\n' "$forbidden" >&2
        exit 1
    fi
done
export CHROMA_HOME

for template in static dynamic standard; do
    project="$tmp/projects/$template-app"
    (
        cd "$tmp/projects"
        bash "$CLI" new "$template-app" --template "$template"
        [[ -f "$project/chroma.json" ]]
        [[ -f "$project/index.html" ]]
        [[ -f "$project/pkg/chroma.js" || -f "$project/pkg/chroma.d.ts" ]]
        cd "$project"
        bash "$CLI" validate --strict --no-schema
    )
    printf 'PASS new + validate --strict (%s)\n' "$template"
done

# Strict mode must reject a Node/npm dependency declaration in an otherwise valid app.
strict_project="$tmp/projects/static-app"
printf '{"dependencies":{"example":"1.0.0"}}\n' > "$strict_project/package.json"
if (cd "$strict_project" && bash "$CLI" validate --strict --no-schema) >"$tmp/strict.log" 2>&1; then
    cat "$tmp/strict.log" >&2
    printf 'Expected strict validation to reject package.json leftovers.\n' >&2
    exit 1
fi
if ! grep -q -- '--strict:' "$tmp/strict.log"; then
    cat "$tmp/strict.log" >&2
    printf 'Strict validation failed for an unexpected reason.\n' >&2
    exit 1
fi
printf 'PASS validate --strict rejects Node/npm leftovers\n'

# recreate --dry-run reports missing files without changing the project.
recreate_project="$tmp/projects/recreate-app"
mkdir -p "$recreate_project"
bash "$CLI" recreate "$recreate_project" --template static --dry-run >"$tmp/recreate.log" 2>&1
grep -q 'Dry run: nothing is written' "$tmp/recreate.log"
[[ ! -e "$recreate_project/chroma.json" && ! -e "$recreate_project/pkg" ]]
printf 'PASS recreate --dry-run leaves the project untouched\n'

# The build and preview paths use the same installed engine as production CLI users.
build_project="$tmp/projects/static-build-app"
(
    cd "$tmp/projects"
    bash "$CLI" new static-build-app --template static
)
(
    cd "$build_project"
    bash "$CLI" build
    [[ -f dist/index.html ]]
)
printf 'PASS build creates dist/index.html\n'

preview_port=$((20000 + ($$ % 20000)))
(
    cd "$build_project"
    bash "$CLI" preview --port "$preview_port" --dir dist >"$tmp/preview.log" 2>&1 &
    preview_pid=$!
    trap 'kill "$preview_pid" 2>/dev/null || true; wait "$preview_pid" 2>/dev/null || true' EXIT
    ready=false
    for attempt in {1..30}; do
        if curl --noproxy '*' --fail --silent "http://127.0.0.1:$preview_port/" -o "$tmp/preview.html"; then
            ready=true
            break
        fi
        sleep 1
    done
    if [[ "$ready" != true ]]; then
        cat "$tmp/preview.log" >&2
        printf 'Preview did not respond on loopback port %s.\n' "$preview_port" >&2
        exit 1
    fi
    grep -qi '<!doctype html' "$tmp/preview.html"
)
printf 'PASS preview serves the built app over HTTP\n'

bash "$CLI" add --list >"$tmp/add-list.log" 2>&1
grep -q '^dayjs[[:space:]]' "$tmp/add-list.log"
printf 'PASS add --list prints the library catalog\n'

# chroma test: the template's own tests pass; a failing test turns the exit code into 1 and says where; --list works without a browser.
if [[ -n "$firefox_path" ]]; then
    test_project="$tmp/projects/dynamic-app"
    (
        cd "$test_project"
        cp -R "$CHROMA_HOME/engine-src/pkg/." pkg/ 2>/dev/null || true
        bash "$CLI" test --list >"$tmp/test-list.log" 2>&1
        grep -q 'math.test.chr' "$tmp/test-list.log"
        bash "$CLI" test >"$tmp/test-pass.log" 2>&1
        grep -q 'passed' "$tmp/test-pass.log"
        printf 'import { test, expect } from "@chroma/t2t/test";\ntest("broken on purpose", () => expect(1 + 1).toBe(3));\n' > src/broken.test.chr
        if bash "$CLI" test >"$tmp/test-fail.log" 2>&1; then
            cat "$tmp/test-fail.log" >&2
            printf 'Expected chroma test to fail on a broken test.\n' >&2
            exit 1
        fi
        grep -q 'src/broken.test.chr:2' "$tmp/test-fail.log"
        grep -q 'expected: 3' "$tmp/test-fail.log"
        rm -f src/broken.test.chr
    )
    printf 'PASS test runs the template tests, fails with the source location, lists files\n'
else
    printf 'SKIP chroma test (Firefox not found; install it or set CHROMA_FIREFOX)\n'
fi
