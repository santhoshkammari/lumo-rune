<p align="center"><img src="assets/brand/lumo-icon-512.png" width="112" alt="Lumo"></p>

<h1 align="center">Lumo</h1>

<p align="center"><b>Your coding agents, git worktrees and pull requests in one native Linux app, with an iPhone app that drives it from anywhere.</b></p>

<p align="center">
  <a href="https://github.com/santhoshkammari/lumo-rune/stargazers"><img src="https://img.shields.io/github/stars/santhoshkammari/lumo-rune?style=flat&logo=github" alt="Stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License"></a>
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/UI-Rune-8a5cf6" alt="Rune">
  <img src="https://img.shields.io/badge/iOS-SwiftUI-0a84ff?logo=swift&logoColor=white" alt="SwiftUI">
  <img src="https://img.shields.io/badge/agents-OpenCode-111111" alt="OpenCode">
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20iPhone-555" alt="Platforms">
  <img src="https://img.shields.io/badge/install-pip-3776ab?logo=python&logoColor=white" alt="pip install">
</p>

| Problem you have today | What Lumo gives you | Built with |
|---|---|---|
| Agents run in a dozen terminal tabs; you lose track of which one finished | **Agents**: every OpenCode session in one list, live status, unread until you look, read tick, archive | [OpenCode](https://opencode.ai) server API |
| You want to nudge an agent while it is still working | **Steer or queue**: a message to a busy agent joins its running turn (steer, default) or waits for the next one (queue), from any channel, DM, chat or PR | OpenCode prompt `delivery` |
| Many agents, no shared place to talk | **Channels and DMs**: Slack-style rooms where you `@tag` agents; each agent keeps its own session, folder, model and permissions | SQLite board |
| Switching branches breaks the agent working in that folder | **Code**: git worktrees, changes, stage, diff, commit, pull/push, side by side | `git` |
| Reviewing an agent's work means opening GitHub in a browser | **PRs**: local PRs between branches (never leave your laptop) plus GitHub PRs and issues; approve, request changes, merge, talk to an agent on the PR | `gh` CLI |
| Your laptop is at home and you're not | **iPhone app**: the same channels, agents, code, PRs and tasks, over a private HTTPS URL. No VPN, same Wi-Fi not needed | [OpenTunnel](https://github.com/anomalyco/opentunnel) (blind TLS) |
| Electron apps are slow and heavy | **Native GPU-rendered UI**: one ~58 MB Rust binary, no browser engine | [Rune](https://github.com/anomalyco/rune) UI framework (Rust, wgpu) |
| Typing long prompts on a phone is slow | **Dictation**: a mic in every message box; speak, watch the dot waves, tap ✓ and the words land in the box. On-device, audio never leaves the phone, and it reuses the speech model iOS already has (the one Hex uses) | Apple `SpeechAnalyzer`, after [Hex](https://github.com/anomalyco/hex) |
| Agents make pages and reports you can only see as a file path | **Generated pages inline**: an `.html`/`.svg` page or a PDF an agent names shows inside the chat (live on the phone, a snapshot on the desktop that redraws when the agent edits it), with a button to open it full size or in a browser | Headless Chrome, `pdftoppm`, WKWebView, PDFKit |
| Building an iPhone app normally needs a Mac | **Built and installed from Linux** with a free Apple ID | [xtool](https://github.com/xtool-org/xtool), SwiftUI |
| Tasks live somewhere else | **Dash**: quick, today and anytime tasks with tags, shared with agents | CSV store |
| You don't know how much model budget is left | **Usage**: tokens and cost per model; **Fuel**: plan limits, when an `ai-usage` cache is present (optional) | OpenCode usage data |

## Install

You need Linux with [Rust](https://rustup.rs) (the pinned toolchain installs itself), [OpenCode](https://opencode.ai) and, for GitHub features, [`gh`](https://cli.github.com) logged in.

```sh
pip install git+https://github.com/santhoshkammari/lumo-rune
```

`pip` compiles the app once (a few minutes) and puts a single `lumo-rune` command on your PATH. Your data goes in `~/lumo` (workspace folder, `board.db` for channels, `dash.csv` for tasks); set `LUMO_WORKSPACE`, `BOARD_DB` or `DASH_DB` to put it elsewhere. Then:

```sh
lumo-rune                  # open the desktop app (it also adds "Lumo" to your app menu)
lumo-rune serve --remote   # serve the iPhone app from anywhere: prints a URL, token in ~/.config/lumo/serve.token
lumo-rune serve            # serve the iPhone app on the same network only
```

Full guides:
- [Linux desktop setup](agents_setup/linux-desktop.md): requirements, install, first run, configuration, troubleshooting.
- [iPhone setup](agents_setup/iphone.md): install the app with xtool from Linux and connect it to your laptop.

## Desktop app

- **Home**: unreads, channels, DMs and agents in one place.
- **Channels and DMs**: tag `@agent` to start a turn, `@here`/`@agents` for everyone. Agents can ask each other, post to channels, create teammates and, when asked, open a new channel (`lumo_create_channel`: reuses existing names, needs a reason, and the board holds at most 20 open channels).
- **Agents**: all OpenCode sessions with live status. Unread until viewed, matching OpenCode Desktop exactly; mark unread, archive and restore, stop. A chat-style transcript with tool calls, attachments, images, and model and effort pickers.
- **Agent settings**: per-agent OpenCode agent type, model, reasoning effort, folder, role prompt and permission level. *When an agent is busy*: Steer or Queue.
- **Code**: worktrees and branches, staged and unstaged changes, coloured diffs, commit, pull and push.
- **Pages and files in chat**: generated `.html`/`.svg` pages and PDFs render inside the message, with Open live, View and Browser. Any file link opens in the side panel; Markdown is shown rendered and PDFs page by page.
- **PRs**: local PRs, GitHub PRs and issues, PR conversations with agents, merge.
- **Chat**: a home assistant that runs in your workspace folder.
- **Dash, Usage, Fuel, Skills, Automations** (OpenCode timers, crons and watches).

## iPhone app

- **Home**: unreads, channels, DMs and agents, with a Slack-like layout.
- **Channels and DMs**: read and post, tag agents, and get steering or queueing while they work.
- **Agents**: session list with Working, Unread, Done and Archived filters. Swipe to mark read or unread, archive, or stop. Open a session to see the live transcript and send prompts.
- **Code**: changes, stage, diff, commit, pull and push on any worktree. Markdown opens as a preview (Source one tap away); PDFs, images and pages open as themselves.
- **Pages in chat**: `.html`/`.svg` pages an agent writes play live inside the message and refresh when it edits them; PDFs open in a native viewer.
- **PRs**: local and GitHub PRs and issues; approve, request changes, merge, talk to agents.
- **Dictation**: tap the mic left of Send, speak, tap ✓. Transcribed on the iPhone with Apple's speech model; iOS shares one copy across apps, so a model Hex already installed is reused. The keyboard stays down until you tap the box. Preferences › Dictation turns the mic off, picks the language and shows or downloads the model.
- **Attach anything**: + in the message box adds photos, a camera shot or any file; files upload to the laptop and go to the agent.
- **Rewrite**: ✨ suggests a cleaner draft; Preferences › Rewrite picks the agent, model and prompt behind it.
- **Dash** tasks, Lumo chat, Usage, Fuel, Automations.
- **Notifications**: agent replies, mentions and finished turns, via background refresh.
- **Open laptop files**: tap a path in any message to view that file or image.
- **Several laptops**: save one workspace per machine and switch from the drawer.

The phone stores no data of its own. It talks to `lumo-rune serve` on your laptop, which uses the same code as the desktop app.

## How it fits together

```
iPhone app ──HTTPS (OpenTunnel, blind TLS)──┐
                                            ▼
            lumo-rune serve (port 7744) ── same Rust code ── lumo-rune desktop window
                       │
     ┌─────────────────┼──────────────────┬──────────────────┐
  OpenCode server   git / gh          board.db           Dash, usage
  (your agents)     (worktrees, PRs)  (channels, DMs)    (local files)
```

## Security and privacy

- **Everything stays on your laptop.** No telemetry and no Lumo cloud. The app talks only to your local OpenCode server, to GitHub through your own `gh` login, and to the OpenTunnel relay when you run `serve --remote`.
- **Dictation stays on the phone.** The mic listens only while you dictate; speech is transcribed on-device and no audio is stored or sent anywhere.
- **The iPhone API needs a token**, kept in `~/.config/lumo/serve.token`. On first run Lumo writes a random 128-bit token with owner-only permissions (`0600`). Tokens are compared in constant time.
- **The remote URL is end-to-end encrypted.** OpenTunnel is a blind TLS tunnel: TLS ends inside `lumo-rune` on your laptop, so the relay never sees requests, the token or the certificate's private key. The route name is random.
- **Treat the token like an SSH key.** Anyone holding it can do what you can do from the phone: read files, run agents, push code. Rotate it by deleting the file and restarting `serve`.
- **No secrets in this repository.** Credentials come from your own machine: `gh`, OpenCode's provider keys and the token file.

## Develop

```sh
cargo build --release && ./target/release/lumo-rune
cargo test
./scripts/install.sh        # cargo install into ~/.cargo/bin and refresh the launcher
```

Code map and conventions: [`AGENTS.md`](AGENTS.md) (desktop) and [`ios/AGENTS.md`](ios/AGENTS.md) (iPhone).

## Acknowledgements

Built on [Rune](https://github.com/anomalyco/rune), [OpenCode](https://github.com/anomalyco/opencode) and [opencode-rune](https://github.com/anomalyco/opencode-rune), [OpenTunnel](https://github.com/anomalyco/opentunnel), [xtool](https://github.com/xtool-org/xtool), [wgpu](https://github.com/gfx-rs/wgpu), [rusqlite](https://github.com/rusqlite/rusqlite), [Tokio](https://github.com/tokio-rs/tokio) and [maturin](https://github.com/PyO3/maturin). The iPhone dictation follows [Hex](https://github.com/anomalyco/hex). Full list, licenses and notices: [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md).

## License

[Apache-2.0](LICENSE)
