#!/usr/bin/env bash
set -euo pipefail

TEST_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
CLI="$TEST_DIR/../chroma.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/chroma-preview.XXXXXX")"
tmp="$(cd -- "$tmp" && pwd -P)"
cleanup() {
    case "$tmp" in
        */chroma-preview.??????) rm -rf -- "$tmp" ;;
        *) printf 'Unexpected temporary path\n' >&2; return 1 ;;
    esac
}
trap cleanup EXIT

mkdir -p "$tmp/home/bin" "$tmp/app"
cat >"$tmp/home/bin/engine" <<'ENGINE'
#!/usr/bin/env bash
printf '%s\0' "$@" >"$CHROMA_PREVIEW_ARGS_FILE"
ENGINE
chmod +x "$tmp/home/bin/engine"
printf '{}\n' >"$tmp/app/chroma.json"

assert_preview_args() {
    local command="$1" expected="$2"
    (cd "$tmp/app" && CHROMA_HOME="$tmp/home" CHROMA_PREVIEW_ARGS_FILE="$tmp/args" bash "$CLI" "$command" --spa --port 4173 --dir dist --host 127.0.0.1)
    local joined="" arg
    while IFS= read -r -d '' arg; do
        joined="${joined:+$joined }$arg"
    done <"$tmp/args"
    [[ "$joined" == "$expected" ]] || {
        printf 'expected engine args [%s], got [%s]\n' "$expected" "$joined" >&2
        exit 1
    }
}

assert_preview_args preview 'preview --spa --port 4173 --dir dist --host 127.0.0.1'
assert_preview_args serve 'preview --spa --port 4173 --dir dist --host 127.0.0.1'
printf 'PASS preview and serve forward --spa and preview options\n'
