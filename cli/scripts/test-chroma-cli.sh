#!/usr/bin/env bash
# Run the Chroma CLI smoke suite. CHROMA_HOME must be provisioned by CI/local setup.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
exec bash "$SCRIPT_DIR/../tests/test-chroma-cli.sh" "$@"
