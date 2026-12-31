#!/usr/bin/env bash
# Verify dynamic and standard template configs use browser dev when Desktop is absent.
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
test_root="$(mktemp -d "${TMPDIR:-/tmp}/chroma-dev-desktop.XXXXXX")"
test_root="$(cd -- "$test_root" && pwd -P)"
cleanup() {
    case "$test_root" in
        */chroma-dev-desktop.*) rm -rf -- "$test_root" ;;
        *) printf 'Refusing to remove unexpected test directory: %s\n' "$test_root" >&2; return 1 ;;
    esac
}
trap cleanup EXIT

package="$test_root/package"
home="$test_root/home"
projects="$test_root/projects"
tools="$test_root/tools"
desktop_tools="$test_root/desktop-tools"
runtime_path="$tools:/usr/bin:/mingw64/bin"
mkdir -p "$package" "$home/bin" "$projects" "$tools" "$desktop_tools"
cp "$CLI_DIR/chroma.sh" "$package/chroma.sh"
for tool in bash cat chmod cp date dirname env grep head kill mkdir mktemp mv pwd readlink rm sed sleep; do
    tool_path="$(type -P "$tool" || true)"
    [ -n "$tool_path" ] || { printf 'Missing test utility: %s\n' "$tool" >&2; exit 2; }
    ln -s "$tool_path" "$tools/$tool"
done
ln -s "$tools/bash" "$desktop_tools/bash"
for tool in cat date dirname grep head kill pwd sed sleep; do
    ln -s "$tools/$tool" "$desktop_tools/$tool"
done

cat > "$home/bin/engine" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$@" > "$CHROMA_TEST_ARGS"
if [ "${CHROMA_TEST_HOLD:-0}" = 1 ]; then exec sleep 30; fi
EOF
chmod +x "$home/bin/engine"
cat > "$desktop_tools/chroma-desktop" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$@" > "$CHROMA_TEST_DESKTOP_ARGS"
EOF
chmod +x "$desktop_tools/chroma-desktop"

for template in dynamic standard; do
    project="$projects/$template"
    cp -R "$CLI_DIR/examples/$template" "$project"
    args_file="$test_root/$template.args"
    output_file="$test_root/$template.log"
    if ! (cd "$project" && env CHROMA_HOME="$home" CHROMA_TEST_ARGS="$args_file" \
        PATH="$runtime_path" bash "$package/chroma.sh" dev > "$output_file" 2>&1); then
        cat "$output_file" >&2
        exit 1
    fi
    grep -Fqx 'dev' "$args_file"
    grep -Fq -- '--dir' "$args_file"
    grep -Fq 'Chroma Desktop not found. Serving in the browser.' "$output_file"
    printf 'PASS %s template starts browser dev without Desktop\n' "$template"
done

project="$projects/dynamic"
args_file="$test_root/desktop-engine.args"
desktop_args="$test_root/desktop.args"
output_file="$test_root/desktop.log"
(cd "$project" && env CHROMA_HOME="$home" CHROMA_TEST_ARGS="$args_file" \
    CHROMA_TEST_DESKTOP_ARGS="$desktop_args" CHROMA_TEST_HOLD=1 \
    PATH="$desktop_tools:$runtime_path" bash "$package/chroma.sh" dev > "$output_file" 2>&1)
grep -Fqx -- '--develop' "$desktop_args"
grep -Fqx -- 'http://127.0.0.1:5173/index.html?chroma_no_reload=1' "$desktop_args"
grep -Fq -- '--no-reload' "$args_file"
if grep -Fq 'Serving in the browser' "$output_file"; then
    printf 'Desktop was available but browser fallback was selected.\n' >&2
    exit 1
fi
printf 'PASS installed Desktop still opens develop mode\n'

printf 'PASS dev desktop fallback tests\n'
