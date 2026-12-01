#!/usr/bin/env bash
# Dev loop: debug build (no LTO, incremental) and restart Lumo on that binary.
# Release install is for the end of a session, not for every edit.
set -euo pipefail

cd "$(dirname "$0")/.."
cargo build --offline

pkill -x lumo-rune 2>/dev/null || true
nohup target/debug/lumo-rune > /tmp/opencode/lumo-dev.log 2>&1 &
echo "dev build running: target/debug/lumo-rune"
