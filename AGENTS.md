# Lumo-rune

## Builds

Use ./scripts/dev.sh for edits. It does an incremental debug build (no LTO) and restarts Lumo on target/debug/lumo-rune: seconds after the first build.

Use ./scripts/install.sh only for the final install. The release profile has lto = "thin" and codegen-units = 1, so a full release build takes 4-7 minutes.
