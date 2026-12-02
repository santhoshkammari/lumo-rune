#!/usr/bin/env bash
# Package the last build (ios/scripts/build.sh) as an .ipa for sideloading.
# Usage: ios/scripts/ipa.sh [out.ipa]   (default: ios/LumoPhone/xtool/LumoPhone.ipa)
set -euo pipefail
here="$(cd "$(dirname "$0")/../LumoPhone" && pwd)"
app="$here/xtool/LumoPhone.app"
out="$(realpath -m "${1:-$here/xtool/LumoPhone.ipa}")"
[ -d "$app" ] || { echo "no build at $app; run ios/scripts/build.sh first" >&2; exit 1; }
work=$(mktemp -d)
mkdir "$work/Payload" && cp -R "$app" "$work/Payload/"
(cd "$work" && zip -qry "$out" Payload)
rm -rf "$work"
echo "ipa: $out"
