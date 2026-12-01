#!/usr/bin/env bash
# Dev loop: debug build (no LTO, incremental) and restart Lumo on that binary.
# Release install is for the end of a session, not for every edit.
set -euo pipefail

cd "$(dirname "$0")/.."
cargo build --offline

# A debug build reads the engine source/trust at runtime; release builds bake them in.
engine_dir="$HOME/.local/share/lumo/browser/engine"
if [ -f "$engine_dir/index.json" ]; then
    archive=$(ls "$engine_dir"/*.tar.zst | head -1)
    sha=$(sha256sum "$archive" | cut -d' ' -f1)
    export OPENCODE_BROWSER_ENGINE_SOURCE="file://$engine_dir/index.json"
    export OPENCODE_BROWSER_ENGINE_TRUST="sha256:$sha"
fi

pkill -x lumo-rune 2>/dev/null || true
nohup target/debug/lumo-rune > /tmp/opencode/lumo-dev.log 2>&1 &
echo "dev build running: target/debug/lumo-rune"
