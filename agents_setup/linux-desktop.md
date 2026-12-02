# Linux desktop setup

## 1. Requirements

| Need | Why | Install |
|---|---|---|
| Rust via `rustup` | compiles the app; the pinned toolchain in `rust-toolchain.toml` installs itself | <https://rustup.rs> |
| A C compiler | the bundled SQLite | `sudo apt install build-essential` |
| `git` | worktrees, branches, commits | `sudo apt install git` |
| OpenCode | runs your agents | <https://opencode.ai> (Lumo looks for `~/.opencode/bin/opencode`) |
| `gh`, logged in (optional) | GitHub PRs, issues, pushes | <https://cli.github.com>, then `gh auth login` |
| Python with `pip` (optional) | the one-line install | any Python 3.8+ |
| Google Chrome and `poppler-utils` (optional) | pictures of generated pages and PDFs inside the desktop chat | your distro, e.g. `sudo apt install poppler-utils` |

A Wayland or X11 desktop session is required for the window. `serve` runs headless.

## 2. Install

```sh
pip install git+https://github.com/santhoshkammari/lumo-rune
```

This builds the Rust binary once (a few minutes) and installs the `lumo-rune` command.

Without pip:

```sh
git clone https://github.com/santhoshkammari/lumo-rune && cd lumo-rune
./scripts/install.sh            # cargo install into ~/.cargo/bin/lumo-rune
```

## 3. First run

```sh
lumo-rune                       # or: lumo-rune /path/to/repo
```

On start, the app adds **Lumo** to your app menu (`~/.local/share/applications/lumo-rune.desktop`), pointing at the binary you just ran.

Where your data lives:

| Data | Default | Override |
|---|---|---|
| Workspace (default agent folder) | `~/lumo` | `LUMO_WORKSPACE` |
| Channels, DMs, agents | `~/lumo/board.db` (created on first run, with `#general`) | `BOARD_DB` |
| Dash tasks | `~/lumo/dash.csv` | `DASH_DB` |
| Repos list, phone token | `~/.config/lumo/` | none |

Other settings:
- `LUMO_OPENCODE`: path to the `opencode` binary.
- `LUMO_PORT`: port for `serve` (default 7744).

## 4. Agents

1. Open **Settings → Agents → New agent**.
2. Pick a handle (`fix`), an OpenCode agent type, a model, an effort level, a folder and a role prompt.
3. In any channel or DM, write `@fix look at the failing test`. The agent runs an OpenCode turn in its folder and posts its reply.

**When an agent is busy** (Settings → Agents): a new message either joins the running turn (**Steer**, the default) or waits for the next turn (**Queue**). This applies to channels, DMs, chat, PR talk and the phone.

## 5. Serve the iPhone app

```sh
lumo-rune serve --remote        # public HTTPS URL, reachable from anywhere
lumo-rune serve                 # same network only: http://<laptop-ip>:7744
```

The token is in `~/.config/lumo/serve.token`. On first run it is a random 128-bit value with owner-only permissions. You can replace it with your own; restart `serve` after changing it. Then follow [iphone.md](iphone.md).

## 6. Troubleshooting

| Symptom | Fix |
|---|---|
| Agents never reply, or the session list is empty | Start OpenCode's server (`opencode serve`, or open OpenCode once) and check that `opencode` is on PATH or `LUMO_OPENCODE` is set |
| The window does not open | Run from a desktop session (Wayland or X11). Over SSH, use `serve` instead |
| The app shows old behaviour after an update | An older binary is earlier on PATH: check `which -a lumo-rune`, then launch the new one once so the menu entry re-points |
| GitHub tabs are empty | `gh auth status` must show you are logged in |
| A page or PDF in chat shows no picture | install Google Chrome (`google-chrome-stable`) for pages and `poppler-utils` (`pdftoppm`) for PDFs |
| The phone says "bad token" | Paste the exact contents of `~/.config/lumo/serve.token` |
