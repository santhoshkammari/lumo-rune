<p align="center"><img src="assets/brand/lumo-icon-512.png" width="128" alt="Lumo"></p>

# lumo-rune

A local GitHub on [Rune](https://github.com/anomalyco/rune): git worktrees, branches and local pull requests in a native GPU-rendered window. Everything runs through the `git` CLI; PRs are stored in `.git/lumo/prs.tsv` and never touch a remote.

```sh
cargo run -- /path/to/repo           # open the window
cargo install --path .                # install; adds the Lumo launcher and icon
cargo test
cargo run -- serve                  # API for the iPhone app (port 7744)
```

The iPhone companion lives in `ios/`; see `ios/AGENTS.md` to build, install and release it.

Ported from the ideas in Lumo (a fork of theBGuy/GitDesktop). Next: diff view, commit/stage, AI review.
