#!/usr/bin/env bash
# Rebuild and install Lumo, then leave the desktop launcher pointing at the fresh binary.
# The browser engine is bundled from a file: URL, so no browser or network is needed at runtime.
# Run this after every change: ./scripts/install.sh
set -euo pipefail

cd "$(dirname "$0")/.."
./scripts/engine.sh

engine_dir="$HOME/.local/share/lumo/browser/engine"
archive=$(ls "$engine_dir"/*.tar.zst | head -1)
sha=$(sha256sum "$archive" | cut -d' ' -f1)
export OPENCODE_BROWSER_ENGINE_SOURCE="file://$engine_dir/index.json"
export OPENCODE_BROWSER_ENGINE_TRUST="sha256:$sha"

cargo install --path . --force --target-dir "$PWD/target"

binary="$HOME/.cargo/bin/lumo-rune"
if [ ! -x "$binary" ]; then
    echo "install failed: $binary is missing" >&2
    exit 1
fi

# build.rs rewrote the desktop entry and icon; refresh the desktop database too.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" >/dev/null 2>&1 || true
fi

echo "installed: $binary"
ls -lh --time-style=long-iso "$binary"
