#!/usr/bin/env bash
# Exercise installer guards and staging in a throwaway package and home directory.
set -euo pipefail

CLI_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
REAL_CP="$(command -v cp)"
test_root="$(mktemp -d "${TMPDIR:-/tmp}/chroma-install-safety.XXXXXX")"
test_root="$(cd -- "$test_root" && pwd -P)"
cleanup() {
    case "$test_root" in
        */chroma-install-safety.*) rm -rf -- "$test_root" ;;
        *) printf 'Refusing to remove unexpected test directory: %s\n' "$test_root" >&2; return 1 ;;
    esac
}
trap cleanup EXIT

package="$test_root/package"
home="$test_root/home"
mkdir -p "$package/pkg" "$package/engine-server" "$package/examples/static" \
    "$package/examples/dynamic" "$package/examples/standard" "$home/bin" "$test_root/fail-bin" "$test_root/linux-bin"
cat > "$test_root/linux-bin/uname" <<'EOF'
#!/usr/bin/env bash
case "$1" in
    -s) printf 'Linux\n' ;;
    -m) printf 'x86_64\n' ;;
    *) exec /usr/bin/uname "$@" ;;
esac
EOF
chmod +x "$test_root/linux-bin/uname"
# All cases (including expected failures) must exercise the packaged platform.
export PATH="$test_root/linux-bin:$PATH"
cp "$CLI_DIR/chroma.sh" "$package/chroma.sh"
printf '0.0.0-test\n' > "$package/VERSION"
printf 'export default {};\n' > "$package/pkg/chroma.js"
printf 'wasm test\n' > "$package/pkg/chroma_bg.wasm"
printf '{"mode":"static"}\n' > "$package/examples/static/chroma.json"
printf '#!/bin/sh\nprintf "new-engine\\n"\n' > "$package/engine-server/engine-linux-x64"
chmod +x "$package/engine-server/engine-linux-x64"
write_checksums() {
    (cd "$package" && {
        if command -v sha256sum >/dev/null 2>&1; then
            sha256sum engine-server/engine-linux-x64 pkg/chroma_bg.wasm
        else
            shasum -a 256 engine-server/engine-linux-x64 pkg/chroma_bg.wasm
        fi
    } > SHA256SUMS)
}
write_checksums

prepare_previous() {
    mkdir -p "$home/bin"
    printf 'old-install\n' > "$home/.chroma-install"
    printf '0.0.0-old\n' > "$home/VERSION"
    printf '#!/bin/sh\nprintf "old-engine\\n"\n' > "$home/bin/engine"
    chmod +x "$home/bin/engine"
    cp "$package/chroma.sh" "$home/bin/chroma"
    chmod +x "$home/bin/chroma"
    printf 'user-data\n' > "$home/user-data.txt"
}
assert_previous() {
    [[ -f "$home/.chroma-install" && -f "$home/user-data.txt" ]] || {
        printf 'Previous installation was changed or lost.\n' >&2
        exit 1
    }
    [[ "$("$home/bin/engine")" == old-engine ]] || {
        printf 'Previous engine no longer works.\n' >&2
        exit 1
    }
    [[ "$(CHROMA_HOME="$home" "$home/bin/chroma" --version)" == 'Chroma v0.0.0-old' ]] || {
        printf 'The previous chroma --version command no longer works.\n' >&2
        exit 1
    }
}
run_install() {
    (cd "$package" && HOME="$test_root" CHROMA_HOME="$1" SHELL=/bin/bash \
        PATH="${INSTALL_TEST_PATH:-$PATH}" bash ./chroma.sh install > "$test_root/install.log" 2>&1)
}

prepare_previous
if run_install "$test_root"; then
    printf 'CHROMA_HOME=$HOME unexpectedly succeeded.\n' >&2
    exit 1
fi
grep -Fq 'Refusing to use the home directory' "$test_root/install.log"
assert_previous
printf 'PASS refuses CHROMA_HOME=$HOME\n'

mv "$package/engine-server/engine-linux-x64" "$test_root/engine-saved"
if run_install "$home"; then
    printf 'Package without a platform engine unexpectedly installed.\n' >&2
    exit 1
fi
grep -Fq 'Prebuilt engine for linux/x64 not found' "$test_root/install.log"
assert_previous
mv "$test_root/engine-saved" "$package/engine-server/engine-linux-x64"
printf 'PASS missing platform engine preserves the existing install\n'

write_checksums
awk 'NR == 1 { $1 = (substr($1, 1, 1) == "0" ? "1" : "0") substr($1, 2) } { print }' \
    "$package/SHA256SUMS" > "$package/SHA256SUMS.bad"
mv "$package/SHA256SUMS.bad" "$package/SHA256SUMS"
if run_install "$home"; then
    printf 'Package with a mismatched checksum unexpectedly installed.\n' >&2
    exit 1
fi
grep -Fq 'SHA-256 mismatch for engine-server/engine-linux-x64' "$test_root/install.log"
assert_previous
write_checksums
printf 'PASS invalid package checksum preserves the existing install\n'

mkdir -p "$package/modules"
printf 'unverified\n' > "$package/modules/chroma-multiple-linux-x64"
if run_install "$home"; then
    printf 'Optional native module without a checksum unexpectedly installed.\n' >&2
    exit 1
fi
grep -Fq 'SHA-256 entry missing for modules/chroma-multiple-linux-x64' "$test_root/install.log"
assert_previous
mv "$package/modules/chroma-multiple-linux-x64" "$test_root/unsigned-module"
printf 'PASS unverified module preserves the previous engine\n'

cat > "$test_root/fail-bin/cp" <<'EOF'
#!/usr/bin/env bash
for arg in "$@"; do
    case "$arg" in
        "$CHROMA_HOME/templates"|"$CHROMA_HOME/templates/") echo 'Interrupted template copy' >&2; exit 77 ;;
    esac
done
exec "$REAL_CP" "$@"
EOF
chmod +x "$test_root/fail-bin/cp"
if (cd "$package" && HOME="$test_root" CHROMA_HOME="$home" SHELL=/bin/bash \
    REAL_CP="$REAL_CP" PATH="$test_root/fail-bin:$PATH" \
    bash ./chroma.sh install > "$test_root/install.log" 2>&1); then
    printf 'Interrupted install unexpectedly succeeded.\n' >&2
    exit 1
fi
grep -Fq 'Interrupted template copy' "$test_root/install.log"
assert_previous
if find "$test_root" -type d -name '.chroma-install.*' -print -quit | grep -q .; then
    printf 'Failed install left a staging directory behind.\n' >&2
    exit 1
fi
printf 'PASS mid-install failure rolls back staged files\n'

mkdir -p "$test_root/fail-mv-bin"
REAL_MV="$(command -v mv)"
cat > "$test_root/fail-mv-bin/mv" <<'EOF'
#!/usr/bin/env bash
case "$*" in
    *"$CHROMA_INSTALL_TARGET")
        case "$*" in *'.chroma-install.'*) exit 78 ;; esac
        ;;
esac
exec "$REAL_MV" "$@"
EOF
chmod +x "$test_root/fail-mv-bin/mv"
if (cd "$package" && HOME="$test_root" CHROMA_HOME="$home" CHROMA_INSTALL_TARGET="$home" \
    REAL_MV="$REAL_MV" SHELL=/bin/bash PATH="$test_root/fail-mv-bin:$PATH" \
    bash ./chroma.sh install > "$test_root/install.log" 2>&1); then
    printf 'Activation failure unexpectedly succeeded.\n' >&2
    exit 1
fi
grep -Fq 'Could not activate the new installation' "$test_root/install.log"
assert_previous
if find "$test_root" -type d -name '.chroma-install.*' -print -quit | grep -q .; then
    printf 'Activation failure left a staging directory behind.\n' >&2
    exit 1
fi
printf 'PASS activation failure restores the installation moved aside\n'

custom_home="$test_root/custom 'chroma/"
custom_home_expected="${custom_home%/}"
printf 'export CHROMA_HOME="$HOME/.chroma"\nexport PATH="$CHROMA_HOME/bin:$PATH"\n' > "$test_root/.bashrc"
without_multiple="$test_root/without optional module"
if ! (INSTALL_TEST_PATH="$test_root/linux-bin:$PATH" run_install "$without_multiple"); then
    cat "$test_root/install.log" >&2
    exit 1
fi
[[ -x "$without_multiple/bin/chroma" && ! -e "$without_multiple/modules/chroma-multiple" ]] || {
    printf 'An absent optional chroma multiple module affected installation.\n' >&2
    exit 1
}
printf 'PASS install succeeds without optional chroma multiple\n'
if ! (INSTALL_TEST_PATH="$test_root/linux-bin:$PATH" run_install "$custom_home"); then
    cat "$test_root/install.log" >&2
    exit 1
fi
[[ -x "$custom_home/bin/chroma" && -x "$custom_home/bin/engine" ]] || {
    printf 'Custom CHROMA_HOME was not installed.\n' >&2
    exit 1
}
grep -Fqx "export CHROMA_HOME='$(printf '%s' "$custom_home_expected" | sed "s/'/'\\\\''/g")'" "$test_root/.bashrc" || {
    printf 'Shell profile does not preserve the selected CHROMA_HOME:\n' >&2
    cat "$test_root/.bashrc" >&2
    exit 1
}
env HOME="$test_root" EXPECTED="$custom_home_expected" bash -ec 'source "$HOME/.bashrc"; test "$CHROMA_HOME" = "$EXPECTED"; test "$(chroma --version)" = "Chroma v0.0.0-test"'
other_home="$test_root/other chroma"
printf '0.0.0-other\n' > "$package/VERSION"
if ! (INSTALL_TEST_PATH="$test_root/linux-bin:$PATH" run_install "$other_home"); then cat "$test_root/install.log" >&2; exit 1; fi
printf '0.0.0-test\n' > "$package/VERSION"
if ! (INSTALL_TEST_PATH="$other_home/bin:$custom_home_expected/bin:$PATH" run_install "$custom_home"); then cat "$test_root/install.log" >&2; exit 1; fi
env HOME="$test_root" EXPECTED="$custom_home_expected" bash -ec 'source "$HOME/.bashrc"; test "$CHROMA_HOME" = "$EXPECTED"; test "$(command -v chroma)" = "$EXPECTED/bin/chroma"; test "$(chroma --version)" = "Chroma v0.0.0-test"'
printf 'PASS custom CHROMA_HOME persists in a new shell\n'

printf 'PASS safe install guard tests\n'
