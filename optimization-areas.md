# lumo-rune — Optimization & correctness map

Fresh audit of current `main` (`17a7f10`), replacing the stale November snapshot. Five parallel
read-only passes over disjoint areas; **67 findings**. No source file was changed by this audit.
The old document's `ai.rs`/`curl`/`zenity`/dash-CLI items are gone with those features.

## What actually matters now

**P0 — fix before anything else**

1. **Every message is Markdown-built on every paint** — `src/rich.rs:229-244`. Only the linkified
   *string* is cached, not the built `El`. A 500-message channel re-parses 500 bodies per frame.
   Fix: bounded LRU of built `El` keyed by (body, theme), cleared on theme change.
2. **Child output is never drained until the child exits** — `src/remote.rs:55-56,67-83`. A `gh`
   command writing more than one pipe buffer (~64 KB) blocks forever; `try_wait()` never succeeds
   and the process is killed at `NET_TIMEOUT` — a 45 s false timeout with lost PR/diff data.
   Fix: drain both pipes on reader threads, then join.

**P1 — high impact**

- Dash lock timeout falls through to an **unlocked write** — `src/dash.rs:234-253`. Silent lost updates.
- `sessions.json` written unlocked by concurrent turns — `src/convo.rs:151,173-177`; `src/main.rs:791-802`.
  Tagging two agents at once drops one session id.
- `GET /api/github` runs a full `remote::sync` on every phone request — `src/serve/code.rs:257-259`.
- 16-connection semaphore acquired *inside* the spawned thread, so the accept loop is unbounded —
  `src/serve/mod.rs:121,131-132`.
- Agent permission files ignore `XDG_CONFIG_HOME` — `src/access.rs:70-76`; restrictions silently
  fail to apply (security-relevant).
- Board DB and conversation JSON I/O on the event thread — `src/space.rs:407,550,865-871`;
  `src/main.rs:687,769,782,820,892`.
- PR store writes non-atomically and drops malformed rows — `src/prs.rs:81-85,48-61,92-101`.
- `git.rs` subprocesses have no deadline — `src/git.rs:17-24`, unlike `remote.rs`.
- Dash filtered search indexes an unfiltered cache — `src/space_view.rs:371-377` (wrong results).
- Stale diff applied after a refresh — `src/main.rs:513-522,907-919`.
- Full view recompute runs on idle poll frames — `src/main.rs:982-985`.

## Findings by area

### UI / render — 8

1. **P0** `src/rich.rs:229-244` — Markdown `El` rebuilt per message per paint; cache only the string. Fix: memoize built `El` by (body, theme), store `Rc<El>`.
2. **P1** `src/view.rs:99` vs `812,956,972-973,1150-1151` — diff counts cached then rescanned in four views. Fix: cache per-file counts for both `s.diff` and `s.pr_files` at load.
3. **P1** `src/space_view.rs:371-377` vs `src/view.rs:113-114` — filtered task list enumerates after filtering but indexes the cache built from the full list. Fix: enumerate before filter or key by task id.
4. **P1** `src/palette.rs:254-269` — palette rows and ~50 strings cloned per frame while open. Fix: cache mounted rows like `ctx::BUILT`.
5. **P2** `src/palette.rs:109,121-126` — message hits from a longer query remain after shortening to 1 char. Fix: clear `msg_hits` when query length < 2.
6. **P2** `src/ctx.rs:324-326` — menu cache revision omits fields the menu renders (model/effort, `archive`, PR open, unread membership, session busy). Fix: include them or bump one global UI revision.
7. **P2** `src/view.rs:105-121` — `recompute` rebuilds all search keys and relative times every poll. Fix: rebuild on data/clock-minute change only.
8. **P3** `src/view.rs:1291` — open-PR count rescanned per frame despite `s.cache.pr_counts.0`. Fix: read the cache.

### State / jobs — 13

1. **P1** `src/convo.rs:151,173-177`; `src/main.rs:791-802` — concurrent `sessions.json` rewrites lose session ids. Fix: lock + merge per key + atomic rename.
2. **P1** `src/space.rs:407,550,572,865-871` — board DB calls on the frame thread. Fix: `Latest` jobs / cached newest id.
3. **P1** `src/main.rs:687,769,782,820,892`; `src/convo.rs:32-40,90-99` — conversation load/add/rename inline in key handlers. Fix: background jobs with optimistic update.
4. **P2** `src/main.rs:513-522,907-919` — stale diff result applied after refresh. Fix: version jobs by selection.
5. **P2** `src/space.rs:295-298,905-910`; `src/main.rs:983-985` — 1 s heartbeat wakes and redraws forever. Fix: gate on live channels/agents/visible clock.
6. **P2** `src/session.rs:59-75` — `state.json` reparsed and rewritten on every pane/tab key. Fix: keep parsed `Value` in memory.
7. **P2** `src/space.rs:517-525` — channel export blocks the frame thread. Fix: `Latest` job + "Exporting…".
8. **P2** `src/space.rs:801-809,405-409` — N board reloads when N agents finish. Fix: set flag in loop, reload once.
9. **P2** `src/space.rs:567-597`; `src/main.rs:791-802` — unbounded agent-turn threads. Fix: bounded pool + queued state.
10. **P2** `src/main.rs:118-119,273,295,312` — kit built from default theme and never rebuilt after `Theme::load()`. Fix: rebuild on theme change.
11. **P2** `src/main.rs:982-985` — full `view::recompute` on every poll, even with no change. Fix: skip or return dirty bit.
12. **P3** `src/space.rs:610-614` — tag-only task draft discarded before empty-title check. Fix: validate before clearing.
13. **P3** `src/convo.rs:51-55,61-65` — lock takeover by age alone; `Drop` unconditionally deletes path. Fix: PID in lock, liveness check.

### Data / tools — 13

1. **P1** `src/dash.rs:234-253` — lock timeout falls through to unlocked `f()`. Fix: return `Err` on timeout.
2. **P1** `src/dash.rs:228-233` — `.lock` file cannot exclude a writer that locks the CSV itself. Fix: share one lock path.
3. **P2** `src/work.rs:227-235` — read receipt writes on the shared cached connection under its mutex (`busy_timeout` 5 s). Fix: short-lived connection.
4. **P2** `src/work.rs:740-774` — `fuel()` does five full history scans with repeated `json_extract`. Fix: one CTE + cache by (hours, db mtime).
5. **P2** `src/fuel.rs:86-92` — stale-cache refresh calls `run_with_timeout` inline (30 s); safe today only because `load` is already on a `Latest` job. Fix: return cached values immediately, refresh on a background job.
6. **P2** `src/work.rs:152-164` — two schema probes on every connection open. Fix: `OnceLock` keyed by db path.
7. **P2** `src/work.rs:325-333` — `search_messages` opens a fresh connection per call. Fix: route through `read_conn()`.
8. **P3** `src/work.rs:1018-1027` — `date` spawn for UTC offset, frozen forever (wrong after DST/travel). Fix: derive natively, recompute daily.
9. **P3** `src/providers.rs:82-86` — `Prefs::save()` is two non-atomic writes. Fix: one transaction.
10. **P3** `src/tools.rs:538-565` — `update_agent` iterates a `HashMap`; stale `Member` snapshot can overwrite edits. Fix: deterministic transaction, `hidden` last.
11. **P3** `src/tools.rs:592-598` — failing `flush()` leaves a truncated export that looks valid. Fix: include flush in cleanup.
12. **P3** `src/work.rs:619-621` — `run_agent` calls `reload_opencode()` synchronously. Fix: spawn like `save_agent` does.
13. **P3** `src/dash.rs:159-165` — bad header silently empties all task views. Fix: return `Result`.

### Network / git / agents — 19

1. **P1** `src/remote.rs:55-56,67-83` — piped child output not drained until exit; large `gh` output blocks and times out falsely.
2. **P1** `src/access.rs:70-76` — permission files ignore `XDG_CONFIG_HOME`.
3. **P1** `src/prs.rs:81-85,48-61,92-101` — non-atomic PR writes, silent line drops, ID reuse.
4. **P2** `src/remote.rs:483-487,588-595` — failures cached as valid empty diff/comments for 45 s.
5. **P2** `src/remote.rs:462-464` — legitimately empty PR/issue lists never persisted.
6. **P2** `src/remote.rs:137-147,417-429` — slug resolution adds up to 30 s serial work before the parallel group.
7. **P2** `src/remote.rs:360-371` — `sync()` cannot bypass its 45 s cache; explicit refresh does nothing.
8. **P2** `src/remote.rs:112-135,417-429` — worktree slug cache stamps the wrong config file.
9. **P2** `src/remote.rs:22-25` — four global caches grow unbounded. Fix: LRU/size cap, clear on repo switch.
10. **P2** `src/git.rs:17-24` — `git()` has no deadline. Fix: shared bounded runner.
11. **P2** `src/git.rs:88-90` — failed per-worktree status painted as clean. Fix: explicit `Unknown` state.
12. **P2** `src/access.rs:79-93` — permission files written non-atomically (fail-open on torn write).
13. **P2** `src/access.rs:97-104` — `reload_opencode` thread has no timeout and swallows errors.
14. **P2** `src/agents.rs:765-770` — session-file diff polled every 5 s in every space.
15. **P2** `src/agents.rs:98-103,136-148` — pending probes capped at 8 × two 15 s GETs (up to 240 s).
16. **P2** `src/agents.rs:125-127,1135,1157,1173` — reply forgets the whole session's pending cache, even on failure.
17. **P2** `src/agents.rs:816-818` — children re-fetched every 4 s even when menu is closed.
18. **P3** `src/git.rs:160-164` — branch names with `/` break worktree creation.
19. **P3** `src/projects.rs:111-129` — blocking, unbounded `cp -a` on the calling thread.

### Server / build — 14

1. **P1** `src/serve/code.rs:257-259` — `/api/github` runs full sync per request; add 30-60 s TTL.
2. **P1** `src/serve/mod.rs:121,131-132` — accept-loop thread spawn before semaphore acquire.
3. **P2** `src/serve/mod.rs:188-215` — unbounded request line and header count.
4. **P2** `src/serve/code.rs:11-18,37` — repo list re-read/re-stat'd per request.
5. **P2** `src/chat.rs:99-109` — `wire()` matches `@label` at any substring (`foo@build.com`).
6. **P2** `src/chat.rs:101-115` — overlapping labels (`ki`, `kiwi`) resolve to the shorter one.
7. **P2** `build.rs:8-33` — writes into `$HOME` on every build, including `cargo check`. Fix: skip if unchanged.
8. **P3** `src/serve/agents.rs:50,105` — hardcoded history limits, no pagination.
9. **P3** `src/serve/home.rs:71-74` — `new_chat()` swallows rename failure.
10. **P3** `src/serve/mod.rs:2-3,119-120` — doc says token printed at startup; only the path is printed.
11. **P3** `src/serve/mod.rs:264-272` — non-enumerated statuses get wrong reason phrase (502 → 500).
12. **P3** `src/chat.rs:260-270` — attachment identity `name|mime|len` drops distinct files.
13. **P3** `src/chat.rs:255-256` — `choice_hits` lowercases every label on every keystroke.
14. **P3** `rust-toolchain.toml:4` — unused wasm target pinned.

## Implicit basics — the things you'd ask for without spelling them out

These are the baseline guarantees a reasonable owner expects; each is a recurring gap above.

1. **Shared primitives, not per-module copies.** One bounded subprocess runner (deadlines, piped
   output drained, kill on cancel), one cached read path for hot SQLite reads, one atomic-write
   helper (temp + rename + lock). Today `remote.rs` and `git.rs` disagree; board reads/settings/
   search open their own connections; `repos.txt` is atomic but `prs.tsv` and `sessions.json` are not.
2. **Bounds everywhere.** Cap threads per turn, cache entries, request lines/headers, and pending
   probes. Coalesce to one board reload per frame. Pause 5 s/1 s polling when the panel or channel
   is not visible. No 1 s heartbeat when nothing is live.
3. **Versioned, fail-closed correctness.** Job results carry the selection they belong to and are
   dropped when stale; search results from query Q never render for Q'; locks fail closed rather
   than falling through to an unlocked write; a cached overlay's revision includes every field it
   renders; errors surface instead of becoming empty/default data; failures are never cached as
   valid empty results.
4. **Feedback for slow work.** Export, rename, conversation load, agent start, fuel refresh and
   explicit sync need progress/status. The app already has `note` and `Latest::is_pending()`; use them.
5. **Server baseline.** Health route and graceful shutdown, constant-time token comparison plus
   rate limiting/rotation, timeouts on server-spawned turns, and bounded fan-out for `@all`.
6. **Derived-data revision signal.** One dirty flag so `recompute` runs only when data or the
   clock minute changes, plus cache-hit counters beside the existing perf probe.
7. **Config correctness.** `XDG_CONFIG_HOME` for agent permissions, shared git config for worktree
   slug stamps, path-safe branch names.

## Already fixed — don't act on the old document

- AI review, `curl`, `zenity`, dash CLI spawns, `work::usage()` Python calls: features removed or
  replaced (`dash.rs`, `fuel.rs`, native folder dialog).
- Old §A (git storm in `refresh()`), §B1-B5, B7-B9, B11-B13, B15-B20, §C1-C4, §D5-D10, §E1-E7,
  §E9-E10, §F1: verified fixed or false positives. Residuals are listed above where they exist.
- `optimization-areas.md` v1 claimed `Cargo.toml` had no release profile; it now has
  `lto = "thin"`, `codegen-units = 1`, `panic = "abort"`, `strip = true` (`Cargo.toml:57-61`).

## Suggested order

1. Drain child pipes (`remote.rs`) — it is a functional bug, not just speed.
2. Fail-closed Dash lock and atomic session/PR writes — silent data loss.
3. Cache built message elements and skip idle recompute — the largest frame-time win.
4. TTL `/api/github`, bound the accept loop, share the process runner and read connection.
5. Visibility gates, cache caps, versioned job results, error surfacing.
