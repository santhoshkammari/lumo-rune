# Acknowledgements

Lumo stands on the work of these projects. Thank you to every author and contributor.

## Desktop app (Rust)

| Project | What Lumo uses it for | License |
|---|---|---|
| [Rune](https://github.com/anomalyco/rune) (via the [santhoshkammari/rune](https://github.com/santhoshkammari/rune) fork) | Native GPU-rendered UI framework: windows, layout, widgets, markdown (`rune`, `rune-kit`, `rune-knobs`) | MIT |
| [opencode-rune](https://github.com/anomalyco/opencode-rune) | OpenCode client and session crates (`opencode-kit`, `session-view`, `opencode-search`) | MIT |
| [OpenCode](https://github.com/anomalyco/opencode) | The coding agent server every Lumo agent runs on; Lumo matches OpenCode Desktop's read state and steer/queue behaviour | MIT |
| [OpenTunnel](https://github.com/anomalyco/opentunnel) | Blind-TLS tunnel behind `lumo-rune serve --remote` | MIT |
| [wgpu](https://github.com/gfx-rs/wgpu) | GPU rendering under Rune | MIT / Apache-2.0 |
| [rusqlite](https://github.com/rusqlite/rusqlite) and [SQLite](https://sqlite.org) | The channels and DMs board | MIT; SQLite is public domain |
| [serde_json](https://github.com/serde-rs/json) | JSON everywhere | MIT / Apache-2.0 |
| [image](https://github.com/image-rs/image) | Attachments and image previews | MIT / Apache-2.0 |
| [ureq](https://github.com/algesten/ureq) and [rustls](https://github.com/rustls/rustls) | HTTP and TLS | MIT / Apache-2.0 |
| [Tokio](https://github.com/tokio-rs/tokio) | Async runtime for the serve tunnel | MIT |
| [maturin](https://github.com/PyO3/maturin) | Builds the Rust binary for `pip install` | MIT / Apache-2.0 |
| [git](https://git-scm.com) and [GitHub CLI](https://github.com/cli/cli) | Worktrees, commits, pushes, GitHub PRs and issues | GPL-2.0 / MIT (run as external tools, not linked) |

The full list of Rust crates and their licenses is in `Cargo.lock`; `cargo about` or `cargo license` prints it.

## iPhone app (Swift)

| Project | What Lumo uses it for | License |
|---|---|---|
| [xtool](https://github.com/xtool-org/xtool) | Builds, signs and installs the iPhone app from Linux, no Mac needed | MIT |
| [Hex](https://github.com/anomalyco/hex) | The dictation design: mic, dot waves, ✕/✓ bar, the live `SpeechAnalyzer` pipeline and the auto-level that `ios/LumoPhone/Sources/LumoPhone/Dictation.swift` adapts | MIT |
| Apple SwiftUI, Speech (`SpeechAnalyzer`), AVFAudio | UI and on-device transcription | Apple SDK |

### Hex license notice

Parts of `Dictation.swift` (the auto-level and the analyzer feeding) are adapted from Hex:

```
MIT License

Copyright (c) 2026 Christopher Langton

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Trademarks

Slack, GitHub, iPhone and Apple are trademarks of their owners. Lumo's "Slack-style" layout is a description, not an affiliation.
