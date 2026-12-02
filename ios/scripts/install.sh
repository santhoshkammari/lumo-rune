#!/usr/bin/env bash
# Build, sign and install the iPhone app on the plugged-in, unlocked phone (xtool, free Apple ID).
# Re-run every 7 days: free-account installs expire.
set -euo pipefail
cd "$(dirname "$0")/../LumoPhone"
log=$(mktemp)
xtool dev 2>&1 | sed 's/\x1b\[[0-9;]*m//g' > "$log" || true
if rg -q "Sources/LumoPhone.*error:" "$log"; then
    rg "Sources/LumoPhone.*error:" "$log" | sort -u
    exit 1
fi
if rg -q "\[Verifying\] 100%" "$log"; then echo "installed on the phone"; else tail -20 "$log"; exit 1; fi
