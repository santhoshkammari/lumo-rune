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
      LumoPhoneApp.swift  @main, AppModel (saved connections, repo, agents), NavigationSplitView (system sidebar + system TabView), VoiceButton (mic), connection editor
      API.swift           Lumo client + every JSON model
      Components.swift    theme, avatars, tiles, composer, ConversationView, Loader
      Slack.swift         Slack theme (aubergine header, colours) + components (tiles, chips, section headers, rows, message row) + Route
      SlackLogic.swift    Foundation-only logic: Home sections/sort/filter, mentions, day labels, activity, search (tested in ios/LumoLogic)
      SlackHome.swift     Home tab: header, banner, tiles, Unreads/Channels/DMs/Agents sections, add-channel menu, new message
      ChannelScreen.swift SlackThread (shared conversation view) + ChannelScreen (channel/DM) + LumoChatScreen (/api/chat) + composer + details
      SlackTabs.swift     DMs, Activity and Search views
      SidebarView.swift    the sidebar: workspaces, repo, Preferences, Help
      DashView.swift      Dash tab: filter pills, swipe to finish, quick capture bar for tasks and ideas
      CodeView.swift      worktree changes, stage, diff, commit, pull/push
      PRsView.swift       local PRs, GitHub PRs and issues, GitHub-mobile-style detail
      DiffView.swift      patch splitting, files list, coloured diff text
      AgentsView.swift    OpenCode sessions with smart tiles, chat-style transcript
      MoreView.swift      screens pushed from the sidebar: chat, agent editor (OpenCode agent, model, effort), skills, usage, fuel, connections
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
ios/scripts/build.sh     # compile only (xtool dev build), fails on any error/warning in Sources/LumoPhone
ios/scripts/install.sh   # build, sign, install on the phone (xtool dev, ends at [Verifying] 100%)
ios/scripts/ipa.sh       # package xtool/LumoPhone.app as an .ipa (attach it to a GitHub release)
```

Run them in the background: a build takes 1-3 minutes.

- Swift 6 strict concurrency. Models are `Decodable & Sendable`; closures stored in views are `@MainActor`.
- Liquid Glass needs the iOS 26 SDK: `.glassEffect`, `.buttonStyle(.glass/.glassProminent)`, `GlassEffectContainer`. Read `ios/references/liquid-glass.md` before touching any chrome — it is the source of truth.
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
3. Add the model to `API.swift`, then the view. Pure logic goes in `SlackLogic.swift` with a test in
   `ios/LumoLogic` (`cd ios/LumoLogic && swift test`, runs on Linux). `python ios/scripts/smoke_api.py`
   checks every GET the app makes against the Swift models. Conversations reuse `ConversationView`
   (`.board`, `.timeline` or `.bubbles` style); one-shot screens reuse `Loader`.

## Design

- Slack iOS layout: a system `NavigationSplitView` root — the sidebar (workspaces, repo, Preferences, Help) in the leading column, the system TabView (three tabs Home / Activity / Dash) as the detail column. The sidebar is system-managed: no custom drawer, no DragGesture on RootView or a screen, no system-hidden toggles; the system sidebar toggle (top-left) and back chevron own the slide-in/out, and swipe-back works everywhere. The mic is a voice action, not a screen: it lives as a glass `VoiceButton` in the Activity toolbar, in Dash's toolbar and inside Home's floating header capsule, and the listening overlay is drawn at app root. The sidebar's root hosts workspaces, the repo, Preferences and Help only (no Jump-to list, no search row); `SearchView` stays in the tree with no entry point. The sidebar's screens live in Preferences (sidebar gear or Home avatar). The mic is a direct voice agent: tap to record (tap again to finish) or hold and release; the words go at once as a message to Kiwi's DM, using the composer's on-device Dictation. ✕ cancels without sending.
- Colours come from `AppTheme` (Slack.swift), picked in Preferences; every `Slack.*` colour reads it and the root re-renders on change. Never hard-code white/black text.
- Each agent gets a unique animal (`Mascot.assign`, from `AppModel.agents`); past the cast it keeps its letter avatar.
- Home: a glass capsule with + (Create/Browse Channels), the sort/filter menu and your avatar float over the header; a dismissable banner; outlined tiles (Sessions, To-dos, PRs, Code, Usage, Skills); collapsible sections with a chevron (Unreads, Channels, Direct Messages, Agents & Apps) ending in "+ Start a new message". The workspace switcher lives in the sidebar (the sidebar header is the workspace logo, online status and name).
- Channels: system back button + glass capsule "# name / N members • 2 tabs", Welcome header with Add description / Add people tiles, "Nov 28th" day separators, rounded-square avatars, grouped messages. The composer is a capsule (+, placeholder, mic) that grows into a box with + / Aa / emoji / @ / slash and a green send button; the system tab bar stays visible under focus. Typing @ or / opens a glass suggestion list.
- Liquid Glass belongs to the control/navigation layer only (the system tab bar, buttons, floating controls) — never content, cards or list rows; it must float over real content, not a reserved empty strip. Follow `ios/references/liquid-glass.md` for every chrome change. The logo is the living loop from `assets/brand/living_loop.py 5`; `LumoMark` draws it and `Resources/AppIcon.png` is the app icon.
- Every conversation (channel, DM, Lumo chat) is a `SlackThread`: sends show at once (faded) and scroll to the bottom, "X is working" shows while an agent owes a reply (`Slackish.awaitedReply`), no animation keyed on the draft.
- Swipe-back must work everywhere: never `navigationBarBackButtonHidden()`, never a DragGesture on a whole screen or on RootView (the sidebar is a system NavigationSplitView column; the system sidebar toggle owns it, and the tab bar is the only other navigation layer).
- Polls only assign state when the value changed; Home counts refresh once a minute.
- Pushed screens keep their own look: PRs like GitHub mobile, sessions like Messages; Fuel, AI usage, Skills and Agents use Slack cards on `slackCanvas`. They must not wrap themselves in a NavigationStack; every tab owns one and pushes `Route`s via `.slackRoutes()`.
