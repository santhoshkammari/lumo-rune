# Lumo-rune

## Builds

Use `./scripts/dev.sh` for edits. It does an incremental debug build (no LTO) and restarts Lumo on
`target/debug/lumo-rune`: seconds after the first build. The running app must always match `main`.

Use `./scripts/install.sh` only for the final install, then again after every accepted change. The
release profile has `lto = "thin"` and `codegen-units = 1`, so a full release build takes 4-7 minutes.
The desktop entry runs whichever `lumo-rune` binary was launched last (it re-points itself on start); a stale binary there is the usual reason the UI
keeps showing old data.

Run the debug build from a terminal with:

```bash
cd lumo-rune   # the repo root
pkill -x lumo-rune 2>/dev/null
./target/debug/lumo-rune
```

## Self-contained app

Own our data and behaviour in Rust. Do not shell out to machine-local scripts or binaries when we
can implement the feature ourselves:

- `src/dash.rs` reads and writes `dash.csv` directly — no `dash` CLI spawn.
- `src/fuel.rs` reads `~/.cache/ai-usage/cache.json`; the refresh script is optional and
  best-effort (only when the cache is older than 5 minutes, on a background job, never blocking
  the UI). Missing script or failed call leaves the last cached values on screen.
- `src/projects.rs` uses Rune's native folder dialog — no `zenity`. That dialog is opt-in: `rune` must be declared with `features = ["native-file-dialog"]` in `Cargo.toml`, or `Tx::open_folder` returns an error and "+ Add folder" silently does nothing on Linux. Keep the feature on.
- `git`, `gh`, `cp` and `xdg-open` are ordinary system tools and are fine to call.

Paths are env-overridable and never hardcoded: `LUMO_WORKSPACE` (default
`$HOME/Master/Projects/workspace`) and `LUMO_OPENCODE` (default
`$HOME/.opencode/bin/opencode`), exposed as `work::workspace()` and `work::opencode_bin()`.
Keep new code on that pattern.

## Chat conventions

- Tag agents with `@handle` in channel chats and PR comment boxes. The composer button, hints,
  suggestions and dispatched messages all use `@`.
- A tag wakes an agent only when a human sends it. An agent reaching another agent must use
  `lumo_ask` or `lumo_post_channel`; an `@name` in its own text is prose and starts no turn.
- `/` is only the `/clear` command and for reading older stored messages — never insert it for a
  new mention.
- There is no AI review feature. Do not bring it back.
- Browser work stays off `main`; it lives on `wip/browser-feature`.

## Workflow

- Keep the latest accepted changes on `main`, in small commits with explicit `git add <paths>`
  (never `-A`). Do not push unless asked.
- Leave untracked user files alone, e.g. `scripts/repair_hidden_agents.sql`.
- Verify with `cargo test --offline` and `cargo check --offline` before committing.
- No AI attribution in commits, PRs or code.
