<p align="center"><img src="assets/brand/lumo-icon-512.png" width="128" alt="Lumo"></p>

# lumo-rune

A local GitHub and agent workspace. It runs as a native desktop app (built on [Rune](https://github.com/anomalyco/rune)), with a Slack-style iPhone app that drives it.
- **Git:** worktrees, branches, local and GitHub PRs.
- **Agents:** channels, DMs, OpenCode sessions.
- **Tasks:** Dash.

## What runs where

| Piece | Where | Needed for |
|-------|-------|------------|
| `lumo-rune` | laptop | the desktop app |
| `lumo-rune serve --remote` | laptop | the iPhone app (API on port 7744 + public HTTPS URL) |
| `git`, `gh` (logged in) | laptop | worktrees, pushes, GitHub PRs and issues |
| OpenCode | laptop | agent sessions |
| Lumo iPhone app | phone | everything from the phone |

## Desktop

```sh
./scripts/install.sh            # build + install ~/.cargo/bin/lumo-rune, refresh the launcher
lumo-rune /path/to/repo         # open the window
cargo test
```

## Server for the phone

```sh
lumo-rune serve --remote        # prints the URL and token; same Wi-Fi only: lumo-rune serve
```

In the app, add a workspace with that URL and token. The token lives in `~/.config/lumo/serve.token`. The repos it exposes come from `~/.config/lumo/repos.txt`, the same list as the desktop app; you can add repos from the phone.

## iPhone app

Built on Linux with [xtool](https://github.com/xtool-org/xtool). It needs the iOS 26 SDK and a free Apple ID. To install, the phone must be plugged in and unlocked.

```sh
ios/scripts/build.sh            # compile only (fails on any error/warning)
ios/scripts/install.sh          # build, sign, install on the phone
ios/scripts/ipa.sh              # package the last build as LumoPhone.ipa
```

Free-account installs expire after 7 days; re-run `install.sh`. A prebuilt `.ipa` is attached to the latest GitHub release. Code layout, conventions and the release checklist are in [`ios/AGENTS.md`](ios/AGENTS.md).
