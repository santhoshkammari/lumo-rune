# Lumo for iPhone

A SwiftUI companion to the desktop app. The phone holds no data: it talks over Wi-Fi to
`lumo-rune serve`, which runs on the laptop next to the desktop app and uses the same code
(board, git, local PRs, GitHub, OpenCode sessions, Dash, chat, usage, fuel).

```
lumo-rune/
  src/serve/        HTTP API for the phone (Rust, part of the desktop binary)
    mod.rs          server, auth, routing table, request/response helpers
    board.rs        channels, messages, members
    code.rs         repos, worktrees, changes, diffs, commit, pull/push, local + GitHub PRs, PR talk
    agents.rs       OpenCode sessions: list, transcript, prompt, stop, create
    home.rs         Dash tasks, Lumo chat, skills, usage, fuel
  ios/LumoPhone/    the iPhone app (Swift package built with xtool)
    Package.swift   iOS 26+, one library product = the app
    xtool.yml       bundle id, extra Info.plist
    Info.plist      local-network + plain-HTTP permission
    Sources/LumoPhone/
      LumoPhoneApp.swift  @main, AppModel (saved connections, repo, agents), tab bar, connection editor
      API.swift           Lumo client + every JSON model
      Components.swift    theme, avatars, tiles, composer, ConversationView, Loader
      HomeView.swift      Home: Code, Lumo chat, channels, a DM per agent
      DashView.swift      Dash tab: filter pills, swipe to finish, quick capture bar for tasks and ideas
      CodeView.swift      worktree changes, stage, diff, commit, pull/push
      PRsView.swift       local PRs, GitHub PRs and issues, GitHub-mobile-style detail
      DiffView.swift      patch splitting, files list, coloured diff text
      AgentsView.swift    OpenCode sessions with smart tiles, chat-style transcript
      MoreView.swift      chat, agent editor (OpenCode agent, model, effort), skills, usage, fuel, connections
```

## Run it

1. Laptop: `cargo build && target/debug/lumo-rune serve` (port 7744, `LUMO_PORT` to change).
   The token is created on first run at `~/.config/lumo/serve.token`.
2. Phone: same Wi-Fi, open Lumo, enter `http://<laptop-ip>:7744` and the token.
   Allow "Local Network" when iOS asks.

Every request needs `Authorization: Bearer <token>`. Repo paths are checked against Lumo's
project list, so the phone cannot read arbitrary folders.

## Build and install (from Linux)

Uses xtool (see the `xtool` skill). The phone must be plugged in and unlocked.

```sh
cd ios/LumoPhone
xtool dev build    # compile only, writes xtool/LumoPhone.app
xtool dev          # build, sign, install on the phone; ends at [Verifying] 100%
```

- Swift 6 strict concurrency. Models are `Decodable & Sendable`; closures stored in views are `@MainActor`.
- Liquid Glass needs the iOS 26 SDK: `.glassEffect`, `.buttonStyle(.glass/.glassProminent)`, `GlassEffectContainer`.
- If the type checker gives up ("unable to type-check" / "cannot infer type of closure"),
  split the view into a smaller `struct ...: View`.

## Release

This is a personal sideloaded app, not an App Store build.

- **Free Apple account:** the install expires after 7 days. Re-run `xtool dev` to refresh. Max 3 sideloaded apps.
- **Version:** xtool writes `CFBundleShortVersionString` 1.0.0. To bump it, set `CFBundleShortVersionString` /
  `CFBundleVersion` in `Info.plist`.
- **Checklist before a release commit:**
  1. `cargo build && cargo test` (desktop + serve)
  2. `cd ios/LumoPhone && xtool dev build` with zero errors and zero warnings in `Sources/LumoPhone`
  3. `xtool dev` and smoke-test on the phone: send in a channel, open a PR's files, message an agent session, add a Dash task
  4. Commit with explicit paths (never `xtool/` or `.build/`) and push `main`
- **App Store / TestFlight** needs a paid developer account and a Mac (or CI with Xcode). The package
  already has the right layout, so `xtool` can produce the `.ipa` once a paid team is logged in.

## Adding a feature

1. Add the route to `route()` in `src/serve/mod.rs` and the handler in the matching module.
   Reuse the desktop's functions (`work::`, `git::`, `prs::`, `remote::`, `convo::`) rather than
   rewriting logic, so the phone and desktop never disagree.
2. Test it from the laptop: `curl -H "Authorization: Bearer $(cat ~/.config/lumo/serve.token)" localhost:7744/api/...`
3. Add the model to `API.swift`, then the view. Conversations reuse `ConversationView`
   (`.board`, `.timeline` or `.bubbles` style); one-shot screens reuse `Loader`.

## Design

- Liquid Glass for floating controls only (tab bar, composer, filter chips). Content sits on solid grouped cards.
- GitHub iOS look: system black background, grouped grey cards, small filled `IconTile`s (`Theme.green/purple/teal/yellow/pink/slate`, never blue or orange), filled PR state badges, grey filter capsules. Chats hide the tab bar; the composer has a back button at the thumb. Dash's capture bar lives in `tabViewBottomAccessory` (one line with the minimized tab button) and opens the full `QuickCapture` with the keyboard. The logo is the living loop from `assets/brand/living_loop.py 5` (`mark.png`): one lavender loop on dark graphite; `LumoMark` draws it in SwiftUI and `Resources/AppIcon.png` is the app icon.
- Channels feel like Slack (rounded-square avatars, grouped messages), PRs like GitHub mobile
  (state icons, branch chips, files changed card, comment cards), agents and chat like Messages (bubbles).
