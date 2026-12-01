#!/usr/bin/env bash
# Stage the browser engine this build installs from: one archive and the index that names it.
# The pane reads the index from a file: URL at first run, so a release build needs no network.
#
#   scripts/engine.sh                                   # build at the pinned revision if not staged
#   LUMO_BROWSER_ENGINE_DIST=/path/to/dist scripts/engine.sh   # reuse an already packaged dist/
#   LUMO_BROWSER_ENGINE_SRC=/path/to/checkout scripts/engine.sh
set -euo pipefail

# Both come from Cargo.toml's browser-pane line: the pane client and the sidecar speak one
# protocol, and a mismatch fails at the handshake.
HOME_DIR="${HOME:?}"
repository=$(sed -n 's/^browser-pane = .*git = "\([^"]*\)".*/\1/p' "$(dirname "$0")/../Cargo.toml")
revision=$(sed -n 's/^browser-pane = .*rev = "\([0-9a-f]*\)".*/\1/p' "$(dirname "$0")/../Cargo.toml")
if [ -z "$repository" ] || [ -z "$revision" ]; then
    echo "Cargo.toml's browser-pane line pins no repository and revision" >&2
    exit 1
fi
dest="$HOME_DIR/.local/share/lumo/browser/engine"
src="${LUMO_BROWSER_ENGINE_SRC:-$HOME_DIR/.local/share/lumo/browser/engine-src}"

if [ -f "$dest/index.json" ] && compgen -G "$dest/*.tar.zst" >/dev/null; then
    echo "engine staged: $dest"
    exit 0
fi
mkdir -p "$dest"

if [ -n "${LUMO_BROWSER_ENGINE_DIST:-}" ]; then
    echo "packaging from $LUMO_BROWSER_ENGINE_DIST"
    cp "$LUMO_BROWSER_ENGINE_DIST/index.json" "$LUMO_BROWSER_ENGINE_DIST"/*.tar.zst "$dest/"
else
    if [ ! -d "$src/.git" ]; then
        echo "checking out $repository at $revision into $src"
        git clone --quiet "$repository" "$src"
    fi
    git -C "$src" fetch --quiet origin "$revision" || true
    git -C "$src" checkout --quiet "$revision"
    echo "building the engine at $revision (downloads CEF once, takes a while)"
    "$src/apps/browser-engine/scripts/package-linux.sh" "$dest"
fi

echo "engine staged: $dest"
ls -lh --time-style=long-iso "$dest"
