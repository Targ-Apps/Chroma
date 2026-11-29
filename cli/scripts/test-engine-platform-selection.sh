#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CLI_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$CLI_DIR/../.." && pwd)"

bash -n "$CLI_DIR/chroma.sh"
bash -n "$WORKSPACE_ROOT/scripts/build-chroma-cli.sh"

grep -Fq 'Linux) engine_platform=linux' "$CLI_DIR/chroma.sh"
grep -Fq 'Darwin) engine_platform=macos' "$CLI_DIR/chroma.sh"
grep -Fq 'x86_64|amd64) engine_arch=x64' "$CLI_DIR/chroma.sh"
grep -Fq 'aarch64|arm64) engine_arch=arm64' "$CLI_DIR/chroma.sh"
grep -Fq 'Unsupported engine platform:' "$CLI_DIR/chroma.sh"
grep -Fq 'engine-windows-$engineArch.exe' "$CLI_DIR/chroma.ps1"
grep -Fq 'This platform is not included in this CLI package.' "$CLI_DIR/chroma.ps1"
grep -Fq 'SHA256SUMS' "$WORKSPACE_ROOT/scripts/build-chroma-cli.sh"

printf 'Engine platform selection checks passed.\n'
