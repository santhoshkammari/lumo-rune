#!/usr/bin/env bash
# Compile the iPhone app without a phone. Writes ios/LumoPhone/xtool/LumoPhone.app.
# Fails if Swift reports an error or a warning in Sources/LumoPhone.
set -euo pipefail
cd "$(dirname "$0")/../LumoPhone"
log=$(mktemp)
xtool dev build 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | tee "$log" | tail -3
if rg -q "Sources/LumoPhone.*(error|warning):" "$log"; then
    rg "Sources/LumoPhone.*(error|warning):" "$log" | sort -u
    exit 1
fi
echo "built: $PWD/xtool/LumoPhone.app"
