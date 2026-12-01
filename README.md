<p align="center"><img src="assets/brand/lumo-icon-512.png" width="128" alt="Lumo"></p>

# lumo-rune

A local GitHub on [Rune](https://github.com/anomalyco/rune): git worktrees, branches and local pull requests in a native GPU-rendered window. Everything runs through the `git` CLI; PRs are stored in `.git/lumo/prs.tsv` and never touch a remote.

```sh
cargo run -- /path/to/repo           # open the window from source
./scripts/install.sh                  # rebuild + install; refreshes launcher and icon
cargo test
cargo run -- serve                  # API for the iPhone app (port 7744, same Wi-Fi)
cargo run -- serve --remote         # also prints a public HTTPS URL + token (any network)
```

The launcher always points at `~/.cargo/bin/lumo-rune`; `scripts/install.sh` uses `--force`
so every rebuild replaces that one path and the app you open is the latest build.

The iPhone companion lives in `ios/`; see `ios/AGENTS.md` to build, install and release it.

Ported from the ideas in Lumo (a fork of theBGuy/GitDesktop). Next: diff view, commit/stage.
