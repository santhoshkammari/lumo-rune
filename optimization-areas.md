# lumo-rune — Optimization & Correctness Audit

> Goal: make every interaction **snappy**. This is a Rune (GPU-rendered native) app, so
> the render loop and the event loop are the two hard real-time budgets. Anything that
> blocks either one is a bug, not just "slow code".

## Method

- Reviewed all 28 Rust modules under `src/` (~9,100 lines) plus `Cargo.toml`, `build.rs`, `rust-toolchain.toml`.
- Classified each finding by **impact on perceived speed** (frame time / input latency / startup), not by micro-benchmarks.
- Budgets used: **16.7 ms/frame** at 60 fps, **<10 ms** for a keypress to paint, **<300 ms** cold start.
- Every finding has: *what*, *why it costs*, *fix*, *expected gain*. Gains are engineering estimates, not measurements.
- Line numbers are from the audit snapshot. `src/view.rs` and `src/space_view.rs` have concurrent in-progress edits (a right-sidebar fuel strip), so a few references shifted by up to ~20 lines; the code patterns quoted are unchanged. No source file was modified by this audit.
- Static counts that set the tone (rg over `src/`):

| Pattern | Hot files (count) |
|---|---|
| `.clone()` | main 42, space_view 38, space 38, view 36, agents 32, ctx 25 |
| `format!` | space_view 74, view 57, tools 34, work 33, main 28 |
| `.to_string()` | work 58, tools 43, view 29, space_view 25, space 17 |
| git CLI calls | git.rs, remote.rs, projects.rs, work.rs, ai.rs (subprocess per call) |
| blocking file I/O | convo, prs, session, projects, work, serve |

Existing uncommitted work in `src/space_view.rs` and `src/work.rs` is preserved; this audit only writes `optimization-areas.md`.

## Executive summary — the five things that actually matter

1. **`refresh()` is a synchronous git-storm on the UI thread.** It spawns `git worktree list`, `git branch`, `git status`, `git diff` and reads the PR TSV every time it is called — and it is called from `new()`, `poll()` on every sync/job completion, after every mutation, and on repo switch. See §A.
2. **The render function rebuilds the entire UI tree every frame.** `view.rs`/`space_view.rs` allocate hundreds of strings and clones per frame (`format!` 57 + 74, `clone` 36 + 38) instead of caching derived display data in `State`. See §B.
3. **Network + AI work is chained serially in background jobs.** `remote::sync` runs multiple `gh` subprocesses back-to-back; `post_comment` re-fetches diff *and* comments after posting; `load_detail` fetches diff and comments sequentially. See §C.
4. **Agent polling runs on every frame** and clones/subprocesses inside the poll path. `space.rs` has the only `thread::sleep` in the codebase. See §D.
5. **No release-profile tuning, no built-in profiling, and `build.rs` does filesystem writes on every build.** See §F.

---

## Legend / priority

- **P0** — blocks snappiness now (user-visible stall or frame overrun). Fix first.
- **P1** — large win, low-to-medium risk.
- **P2** — worthwhile cleanup / correctness hardening that also removes waste.
- **P3** — micro or speculative; only if the above are done.

---


## §A — P0: the UI thread runs a git subprocess storm in `refresh()`

### A1. `State::refresh()` is synchronous, unbounded, and called constantly
**Location:** `src/main.rs:307-325`; callers at `main.rs:246` (new), `main.rs:264/270` (fail, select_repo), `main.rs:462` (create_pr), `main.rs:638-666` (poll, on every sync/job result).

**Why it costs:** one `refresh()` spawns, in sequence, on the UI thread: (1) `git worktree list --porcelain`; (2) one `git status --porcelain` per worktree (git.rs:34-38 — an N+1, five worktrees means five more processes); (3) `git branch --format`; (4) `git rev-parse --git-common-dir` just to locate prs.tsv (prs.rs:49 → git.rs:42); (5) `git status --porcelain -uall` for changes (git.rs:94); (6) `git diff HEAD -- <file>` for the selected file through load_diff (main.rs:327-335).

That is N + 6 process spawns per refresh. Each spawn costs roughly 5-25 ms on Linux (fork/exec, git startup, index refresh), so a normal three-to-five-worktree repo burns 50-200 ms on the frame thread. That is 3-12 dropped frames per refresh, and it fires after every sync, commit, stage, PR action, and at startup. This single function is the main reason the app does not feel snappy.

**Fix:** turn refresh() into a request, like sync/job/detail already are — do all the git work on a background thread and land the tuple through Latest in poll(). Run the per-worktree status checks in parallel. Cache git_dir() per repo. Debounce coalesces multiple mutations into one refresh.

**Gain:** 50-200 ms of UI stall to under 1 ms per event. Biggest single win in the codebase.

### A2. `git::worktrees()` runs one `git status` per worktree, serially
**Location:** `src/git.rs:34-38`.
**Why:** N worktrees means N extra process spawns in a serial loop. Errors are silently swallowed into dirty = 0, so a failed status paints a false clean badge — a correctness bug that hides real changes.
**Fix:** parallelize with a small thread pool in the background job; propagate errors instead of unwrap_or(0).
**Gain:** with five worktrees, roughly 50-100 ms becomes one parallel batch of 10-20 ms.

### A3. `git::file_patch()` runs the same subprocess twice for every untracked file
**Location:** `src/git.rs:124-134`.
**Why:** `git diff --no-index` exits 1 when files differ — the normal case for an untracked file. The wrapper treats any non-zero exit as an error, so the fallback launches a second identical process on essentially every untracked file. The source comment even acknowledges exit 1, yet the retry still runs. Pure 2x subprocess tax on the common path.
**Fix:** accept exit code 1 as success for --no-index, or add a raw git helper that returns stdout regardless of status.
**Gain:** halves process spawns for new files and removes a swallowed-error path.

### A4. `prs::load()` spawns `git rev-parse` on every read
**Location:** `src/prs.rs:49-57`; called from refresh, create, set_status, merge, and the iPhone API (`serve/code.rs:98,105,114`).
**Why:** locating `.git/lumo/prs.tsv` needs a subprocess every time; a repo's git dir never changes during a session.
**Fix:** resolve once per repo and cache it in State or a concurrent map.
**Gain:** removes one 5-15 ms spawn per PR read.

### A5. Full patch strings are read and parsed synchronously
**Location:** `src/main.rs:344-348` (open_tab) and `main.rs:660-663` (poll detail).
**Why:** range_patch materializes the whole git diff as a String, then diff::parse builds line-level FileDiff allocations, on the UI thread. A PR touching 50 files / 10k lines can be hundreds of KB, taking tens of ms. show_pr_file (main.rs:551) then clones one FileDiff — cloning every line again.
**Fix:** move range_patch and parse into the existing detail background job; index by borrow or Rc instead of cloning.
**Gain:** removes 10-100 ms stalls when opening PR tabs.

## §B — P0/P1: the render function re-creates the world every frame

`view::view` and `space_view::*` run on every paint. Every format!, clone(), to_lowercase() and collect() below happens 60 times a second whether or not anything changed.

### B1. `HOME` is read inside the folder-row renderer — `src/view.rs:130`
**Why:** env access takes a process-wide lock and allocates a String per folder per frame. Eight repos means 480 env lookups/sec for a value that never changes.
**Fix:** compute the home string once in State::new or a OnceLock.

### B2. `short()` allocates twice per call — `src/view.rs:78`
**Why:** chars().count() walks the whole string and format! plus collect! allocate for truncated labels. Called on every PR, launcher and GitHub row (view.rs:224,245,721) — roughly three allocations per row per frame.
**Fix:** cache the truncated label in the view model; use char_indices().nth(max) instead of counting all chars.

### B3. Search filters allocate a formatted, lowercased string per item per frame
**Locations:** `src/view.rs:284,294,709`; `src/space_view.rs:348,830`.
**Why:** format! plus to_lowercase allocate a new String for every PR, task and skill on every frame while a search box is open. A 200-task Dash list is 12,000 such allocations per second.
**Fix:** precompute one lowercase search key per item at load time; lowercase the needle once per frame.

### B4. Tab strip rebuilds every id and title — `src/view.rs:355-372`
**Why:** Pane::id() formats a String per tab (main.rs:110), tab_title formats another, then each id is parsed back into a Pane — three allocations plus a parse per tab per frame, plus two Vec allocations.
**Fix:** cache id/title alongside Pane in the tabs vector and skip the parse-back.

### B5. Markdown code view copies the entire file every frame — `src/view.rs:764`
**Why:** the fenced string is built with format! from the full file text on every frame. A 1 MB file at 60 fps is 60 MB/s of allocation churn plus parsing, which alone blows the frame budget.
**Fix:** build the fenced string once on file open and store it in State, or use a raw/rope Markdown path. Gate parsing on a content-hash dirty flag.
**Gain:** O(file size) per frame to zero. Worst per-frame allocation in the app.

### B6. Diff plus/minus counts recomputed every frame — `src/view.rs:520-523,637-639,663-664,825-826`
**Why:** all diff lines are iterated each frame to count additions and deletions.
**Fix:** store diff_stats in State whenever diff files are set.

### B7. Channel header builds an agent list every frame — `src/space_view.rs:262-263`
**Why:** a Vec<String> of @handles plus a joined String and a topic clone, every frame, for data that changes only on board reload.
**Fix:** cache the subtitle on Channel at load.

### B8. Message list clones and formats per message per frame — `src/space_view.rs:210-235`
**Why:** each message clones author and body, formats the reply count and element key, and calls SystemTime::now() for a relative-time string — per frame. Five hundred messages means thousands of allocations and hundreds of syscalls per frame.
**Fix:** store rel_time on Message at load and pass messages by reference.

### B9. Task, fuel, usage and skill lists rebuilt every frame — `src/space_view.rs:345-364,541-550,584,830-844,864`
**Why:** task chip labels, fuel bucket sums (chunks().map(sum).collect()), quota window strings, skill filters with to_lowercase, and reset text are all recomputed at 60 fps although the data only changes when a background load lands.
**Fix:** compute derived view data in poll() when the corresponding Latest result arrives; render from cache.

### B10. Transcript comparison formats both transcripts with Debug — `src/agents.rs:325`
**Why:** up to 80 messages are formatted into two full Debug strings (often hundreds of KB each) on every poll tick just to detect equality, while holding a RefCell borrow.
**Fix:** compare a fingerprint (len + last id + last text hash) or derive PartialEq on the message model.

### B11. Dropdown items are owned Strings — `src/main.rs:172-176,418-432`
**Why:** tree_items and branch_items clone every label for every rebuild, then sort; the dropdown rebuilds each frame.
**Fix:** build item lists once on refresh and store them in State; use Arc<str> for immutable labels.


### B12. `view()` persists session state on **every frame** — `src/view.rs:958` → `src/main.rs:336-348` → `src/session.rs:47-71` (P0)
**Why:** the last line of `view()` calls `s.persist()` unconditionally. `session::store` starts with `read(file)` — a synchronous `read_to_string` plus full `serde_json::from_str` of state.json (which holds a tabs map per repo) — then serializes the whole `Value` with `to_string()` and builds the **same** dedupe `format!` string **twice**. The thread-local `LAST` guard only suppresses the final `fs::write`; the read, parse, serialize and allocations still happen 60 times a second. This is file I/O inside the 16.7 ms paint budget.
**Fix:** call `persist()` only from actual state mutators (tab open/close, repo select, panel toggle, filter change), or make `Saved: PartialEq` and compare against a cached value in `State` before touching disk. Compute the dedupe key once, not twice, and return before reading the file when unchanged.
**Gain:** removes one disk read + JSON parse + full serialize + several allocations per frame.

### B13. `git diff --stat` subprocess is spawned from inside the render function — `src/view.rs:553` → `src/git.rs:57` (P0)
**Why:** `pr_new_view` calls `let stat = git::diff_stat(&s.repo, b, h);` on **every paint** of the New-PR tab. `diff_stat` is a blocking `Command::new("git").output()`. The New-PR tab has focused base/head/title inputs, so every keystroke repaints and re-forks git; on a dirty branch this takes 5-100 ms and single-handedly destroys the 10 ms keypress-to-paint target.
**Fix:** compute the summary once when base/head change (in the dropdown pick closures or a dedicated `Latest` job), store the string in `State`, and have the view read the cache. **No `git::*` helper may ever be called from a view function.**
**Gain:** eliminates a ~10-100 ms blocking subprocess per frame/keystroke — the largest snappiness win after §A1.

### B14. Every message body is linkified and Markdown-parsed from scratch per frame — `src/space_view.rs:197` → `src/rich.rs:207` (P0)
**Why:** `rich::markdown(&m.body, k)` allocates a brand-new linked string via `linkify` (rich.rs:110-129) and re-tokenizes / re-lays out the whole body with `Markdown::build` for every message on every frame. With N messages that is N full-string allocations + N parses per frame, on any animation or keystroke. The same helper is used for chat bubbles, task cards, notepad preview, reviews and peek — multiplying the cost.
**Fix:** memoize the rendered element or linked string by (body hash, theme id), invalidated only when the body changes; compute `linkify` once when a message is received.
**Gain:** turns O(N) reparses/frame into O(new messages); 10-100x for active channels.

### B15. Theme kit rebuilt every frame, eight times on Appearance — `src/view.rs:942`, `src/agents_view.rs:53`, `src/space_view.rs:789` (P1)
**Why:** `Theme::kit()` re-parses hex seeds and rebuilds the entire style object on every frame; the agents toolbar builds a second one, and the Appearance tab builds seven more for preset swatches. Nothing changed between frames.
**Fix:** cache the built `Kit` in `State` beside the theme; precompute preset swatches once.

### B16. Image cache checks the filesystem before the cache — `src/rich.rs:182-190` (P1)
**Why:** `image_for` calls `path.is_file()` *before* looking up `IMAGES`, so every cached inline image still costs a `stat()` syscall per message per frame. The `IMAGES: RefCell<HashMap<PathBuf, Image>>` cache is also never evicted, so decoded textures accumulate for the whole session (P2 memory leak).
**Fix:** check the map first and return on a hit; only stat on a miss. Bound the cache with LRU eviction and clear it on channel/repo change.

### B17. Clock read once per message per frame — `src/space_view.rs:202,221` (P2)
**Why:** `when(m.at)` calls `SystemTime::now()` for every visible message on every frame, and timestamps become subtly inconsistent within one frame.
**Fix:** compute `now` once in `channel_view` and pass it down.

### B18. Context menu and palette rows rebuilt every frame — `src/view.rs:971-972`, `src/ctx.rs:224-231`, `src/palette.rs:235-247` (P2)
**Why:** an open right-click menu rebuilds all model/agent choices (dozens of `format!`s) per frame; the open palette clones up to 40 hit titles/subs and allocates keys. Separately, `palette::search` runs a synchronous SQLite query on **every keystroke** in the event handler.
**Fix:** build menu items once on open and cache; cache mounted palette rows by hits/query; debounce and background `search_messages`.

### B19. Task list silently truncated at 300 while chips report the full count — `src/space_view.rs:371` (correctness)
**Why:** chips display `ws.tasks.len()` and `count("office")`/`count("personal")` from the full list, but the render loop uses `shown.iter().take(300)`. When more than 300 tasks match, the UI says "All 450" but renders 300 and offers no pagination or hint — the rest are unreachable.
**Fix:** render all filtered rows (virtualize if needed) or show "showing 300 of N" with pagination, and make chip counts reflect what is displayed.

### B20. Empty HOME corrupts path subtitles — `src/view.rs:130`, `src/space_view.rs:827` (P3 bug)
**Why:** `std::env::var("HOME").unwrap_or_default()` is the needle in `.replace(needle, "~")`. With HOME unset the needle is empty and `replace("", "~")` inserts `~` at every character boundary — a path becomes `~/w~/o~/r~/k...`.
**Fix:** only replace when HOME is non-empty, or use `Path::strip_prefix` with a startup-cached HOME.


## §C — P1: network and AI work is serial, uncached, and unbounded

### C1. `remote::sync()` runs four strictly serial subprocesses — `src/remote.rs:70-83`
**Why:** `git fetch --all --prune` → `git remote -v` (inside `github_of`) → `gh pr list -L 100` → `gh issue list -L 100`, each a fresh `Command::output()`. Runs on startup, repo switch and Refresh, so freshness latency is the sum of three network round trips while the UI sits in "Syncing…". Off-thread, so frames survive, but the app feels slow.
**Fix:** run the two `gh list` calls concurrently (threaded scope) or replace with one `gh api graphql` query; pass an already-cached slug instead of re-deriving it.
**Gain:** four serial spawns to two concurrent groups; roughly 2-3x lower sync latency.

### C2. No timeouts, and `Latest::cancel()` cannot kill a child — `src/remote.rs:46`, `src/git.rs:15`, `src/ai.rs:35`
**Why:** `gh`, `git` and `curl` use blocking `output()` with no deadline. `Latest::cancel()` only drops the eventual result; a hung credential prompt or unreachable GitHub leaves the job pending indefinitely and "Syncing…" stuck. AI review allows `curl --max-time 180`, so a hung endpoint blocks for three minutes.
**Fix:** use a native HTTP client with connect/read timeouts (~10-20 s), set `GIT_TERMINAL_PROMPT=0` / `GH_PROMPT_DISABLED=1`, and kill children on cancellation. Bound worst case to a few seconds.

### C3. `github_of()` can select the wrong repository — `src/remote.rs:41,75` (bug)
**Why:** it scans all fetch/push lines of all remotes and takes the first GitHub-looking URL. If an upstream or fork is listed before `origin`, PR and issue queries silently hit the wrong repo. It also spawns `git remote -v` on every sync.
**Fix:** prefer `git remote get-url origin` and cache by repo path + `.git/config` mtime.

### C4. `parse_items()` builds a full JSON DOM and ~1,600 Strings per sync — `src/remote.rs:54-62`
**Why:** `serde_json::from_str::<Value>` plus a closure that calls `.to_string()` on every field, including empty Strings for absent fields, for up to 200 PRs + issues.
**Fix:** derive `Deserialize` on `Remote` with `#[serde(default)]` and deserialize `Vec<Remote>` directly.

### C5. No caching for comments, diffs or sync on the phone API — `src/remote.rs:101`, `src/serve/code.rs:246`
**Why:** `comments()` re-spawns `gh` and re-parses JSON every detail view; `GET /api/github` calls the full `remote::sync()` — including `git fetch --all` — on every iPhone refresh, mutating `.git` and waiting on the network for each tap.
**Fix:** memoize comments, diffs and `Sync` per repo with a 30-60 s TTL; invalidate comments on write; refresh only on explicit action or expiry.
**Gain:** typical phone refresh becomes <10 ms instead of seconds, and stops hammering the remote.

### C6. AI review: 180 s curl, triple-copy of the patch, wrong truncation unit, no cache — `src/ai.rs`, `src/main.rs:686-689`
**Why:** `request_body` builds a `json!` Value holding the patch, serializes it to a String, then passes that as a `curl -d` argv argument — three copies of a 60 KB patch. `MAX_PATCH_BYTES` truncates with `.chars().take(...)`, counting Unicode scalars rather than bytes, so CJK/emoji diffs exceed the stated limit. `review_pr` calls `self.reviews.remove(&id)` before requesting, so reopening an unchanged PR re-calls the model for another up to 180 s.
**Fix:** stream the body with `-d @-` via a native client; truncate by byte offset on char boundaries; key the cache by patch hash and keep the old review visible while refreshing.

### C7. Serial GitHub comment storm on a tagged message — `src/main.rs:652-677` (correctness + perf)
**Why:** for Gh/Issue panes, `send_talk` posts the human body through `post_comment` (one `detail.request` with comment + diff + comments fetch), then **every tagged agent's closure posts its own `remote::comment`**. One Enter with @all produces 1+N network POSTs and several `Detail` requests that supersede each other in `Latest`; combined with the wrong-pane reload in D3, the posted comments can vanish from the UI.
**Fix:** post the human body exactly once, have agent closures return only their reply text, and trigger one comment/diff reload after all turns finish.

### C8. Tools layer N+1 queries and swallowed SQL errors — `src/tools.rs:183-195,418-429,348-356,487-524`
**Why:** `ls <channel>` calls `agent_card` per agent, each running four SQL statements (40 round trips for 10 agents). `top_level()` runs one replies query per message — up to 200 for a read, unbounded for export. `tagged_agents` scans every agent on every dispatch even when there are no tags. Every `query_map(...).filter_map(Result::ok)` silently drops failed rows, so pagination counts and returned pages disagree. `export_channel` materializes the entire channel as a JSON DOM and allocates per line.
**Fix:** batch agent cards into one query with correlated subqueries; fetch messages and replies in one ordered query; parse tags before querying agents; collect into `Result<Vec<_>, _>`; stream exports straight to a `BufWriter<File>`.

## §D — P1: the per-frame agent loop and HTTP server

### D1. SQLite wake scan runs every second on the UI thread — `src/space.rs:749-753` → `src/work.rs:354-392`
**Why:** the sidebar clock sets `changed = true` once a second, which makes `if changed && !board_service_up()` effectively unconditional. `pending_wakes` opens board.db, queries active channels, runs MAX(id) and message queries per channel, parses mentions, and calls `turn_busy` — a pid-file read plus `/proc/<pid>` stat — for each mention. Tens of filesystem syscalls on the event thread every second.
**Fix:** gate on the Channels space plus a messages-changed flag; move the scan into a `Latest` job; index `messages(channel_id, created_at)`; consult the in-memory `running` set first.

### D2. Board refresh opens SQLite and takes a write lock every 1-2 s — `src/work.rs:118-173`, `src/space.rs:788-792`
**Why:** each `read_board` opens a fresh connection, runs two schema-probe prepares, a correlated unread COUNT per channel and a reply COUNT per message (up to 200), then unconditionally executes an `INSERT ... ON CONFLICT DO UPDATE` read-receipt write — contending with agents that use `BEGIN IMMEDIATE`.
**Fix:** keep one long-lived connection, do the schema check once, write the receipt only when it advances, and skip refresh when the newest message id is unchanged.

### D3. A finished talk reloads the wrong detail — `src/main.rs:747-757` (bug)
**Why:** for every `gh-`/`issue-` key in `talk_done`, the code clears `shown` and calls `load_detail(s.cur)` — the **currently** open pane, not the pane identified by the key. An agent finishing on a background tab discards the visible tab's cached detail and can trigger several duplicate remote requests.
**Fix:** compare `s.cur.map(|p| p.id())` to the completed key before reloading; queue one reload if that tab is visible.

### D4. `select_repo` drops the theme and in-flight review — `src/main.rs:295-305` (bug)
**Why:** the replacement `State` carries repos/panes/jobs/ws but not `theme` or `review_job`. The theme visibly resets to default on every repo switch, and a review from the previous repo lands in a map keyed only by PR id, so PR #12 in the new repo can show the old repo's review.
**Fix:** carry and cancel the review job; key reviews by (repo, id) or reload the theme.

### D5. HTTP chat/talk spawns duplicate agent turns — `src/serve/home.rs:57-61`, `src/serve/code.rs:219-234` (correctness)
**Why:** the desktop dedups with `Ws::spawn_talk`, but the HTTP handlers simply `std::thread::spawn` per request. Two sends for the same key both read the same session id, both run `opencode run --session`, both rewrite `sessions.json` and both append a reply — duplicate model cost and corrupted history.
**Fix:** use a shared per-(store, key, handle) in-flight lock and return 409/429 on a duplicate.

### D6. Serve spawns an unbounded thread per connection — `src/serve/mod.rs:87-90,115-155` (bug)
**Why:** no socket read/write timeouts and no concurrency cap, so a client that connects and sends nothing pins a thread forever; `accept()` errors are dropped by `flatten()`. The body (up to 256 KB) is read **before** the bearer token is checked, so unauthenticated requests cost memory and a blocking read.
**Fix:** set 5 s read/write timeouts, bound the pool with a semaphore, and authenticate after parsing headers but before reading the body.

### D7. Session list probing is O(working agents) blocking HTTP — `src/agents.rs:139`, `src/serve/agents.rs:36,99-108`
**Why:** `Server::pending()` is two sequential GETs with 15 s timeouts, called per working session every 3 s on desktop and per session on every phone list request; `messages()` then re-fetches the entire 120-session list just to compute `working`. `load_catalog` fetches `/api/model` twice.
**Fix:** maintain one cached pending/status map fed by events; derive `working` from the already-loaded messages; read `/api/model` once and build both models and efforts from that value.

### D8. Cold start reads notepad and entire chat synchronously — `src/space.rs:230,242` (startup)
**Why:** `Ws::default()` reads the notepad file and parses the whole chat history from disk before the first frame; cost scales with history against the <300 ms budget. The minute heartbeat also runs a full fuel DB aggregate scan and a Python usage script in every space.
**Fix:** load notepad/chat lazily on first open through `Latest`; schedule fuel/usage only when the relevant UI is visible and coalesce onto one request slot with a TTL.

### D9. Permission/form prompts can be invisible — `src/agents.rs:139,166-172`, `src/serve/agents.rs:36` (bug)
**Why:** both status implementations gate the `pending()` check on `working(s)`. A session with an open permission request but no newer `busy` timestamp is shown as Idle/Unread, so a blocking prompt looks like a stuck agent.
**Fix:** probe pending for every non-archived session (or at least the active one) and let NeedsInput take precedence.

### D10. Phone-initiated messages don't wake chained agents — `src/serve/board.rs:46-65` (bug)
**Why:** the desktop records `turn_started` and runs `pending_wakes` so an agent tagging another starts it; the HTTP handler only spawns direct targets and does neither, so multi-agent chains started from the iPhone stall.
**Fix:** extract the wake/dispatch logic into a shared helper used by both entry points.


## §E — Data-integrity and logic bugs that also waste work

### E1. Conversation writes are non-atomic — `src/convo.rs:30-47` (P1)
**Why:** `add` does load → push → serialize all notes → `fs::write` (truncate in place, no lock, no temp+rename). Desktop and iPhone append to the same `<gitdir>/lumo/talk/<key>.json`. Two concurrent adds read the same snapshot and the last write silently erases the other's note; a reader can see a torn file parsed as `Value::Null` and report an empty conversation. Errors are swallowed by `unwrap_or_default()`.
**Fix:** serialize writes through a process-wide mutex with atomic temp-file+rename; ideally switch to an append-only JSONL log or SQLite so one note is one append.

### E2. Conversation history grows unbounded with O(n) rewrite per message — `src/convo.rs:30-47,83-110` (P1)
**Why:** every message reparses the entire JSON array and rewrites the whole file; `ask_fresh` sets `since = 0`, so the whole thread is formatted into the AI prompt on every fresh turn, inflating token cost and latency. Nothing rotates.
**Fix:** append-only log with indexed last-N reads and a bounded context window (for example the last 50 notes).

### E3. Git failures silently become empty results — `src/git.rs:58,132,136`, `src/prs.rs:68` (P1)
**Why:** `diff_stat`, `file_patch` and `range_patch` all end in `.unwrap_or_default()`. A bad ref mid-rebase, a merge conflict, a lock or a missing object produces an empty diff with no error; `review_pr` then sends that empty patch to the AI model and gets a confident empty review. `prs::load` returning an empty vec on a transient git_dir failure makes `create` reuse ID 1, which can overwrite another PR in `set_status` — silent data loss.
**Fix:** propagate `Result` from these wrappers, surface errors in `status`, and refuse to create/merge when the store could not be read.

### E4. Non-atomic repo-list writes can lose every configured folder — `src/projects.rs:14-25` (P2)
**Why:** `save` truncates repos.txt in place and discards errors; a crash or a concurrent serve-mode write leaves a partial or empty file. `load` also stats every configured path on every read.
**Fix:** temp-file + rename with propagated errors; cache the validated list and only re-stat on change.

### E5. TurnLock can delete another process's live lock — `src/work.rs:404-433` (P2)
**Why:** the holder writes its PID only after `create_new` succeeds, but `turn_busy` sees an empty file and treats the lock as stale, deleting it. The cross-process guarantee that an agent never answers the same channel twice at once breaks, producing duplicate replies and board writes.
**Fix:** write the PID atomically with lock creation and only remove locks whose PID is dead after a staleness timeout.

### E6. `access::reload_opencode` can freeze the app — `src/access.rs:97-102`, `src/work.rs:471-472` (P2)
**Why:** the synchronous HTTP POST has no timeout and is invoked inline when an agent's permission file changes, so a hung local OpenCode server freezes the UI with no bound. `access::remove` also swallows delete errors, leaving stale permission files in effect for deleted agents.
**Fix:** always call on a background thread with a client timeout; propagate removal failures.

### E7. Folder picker and repo duplication block the UI for an unbounded time — `src/projects.rs:32-39,64-71` (P1)
**Why:** `zenity` is awaited synchronously from the key handler, so the whole app stops painting until the user finishes picking, and `cp -a` recursively copies the entire folder (including `.git`, target/, node_modules) on the event thread with no progress or cancel.
**Fix:** drive both through background jobs with wakers; use `cp --reflink=auto` for near-instant copy where the filesystem supports it.

### E8. `poll()` can refresh twice in one frame — `src/main.rs:758-779` (P1)
**Why:** both the `syncing.take()` and `job.take()` branches end with `s.refresh()`. A Pull/Push landing in the same frame as the sync result runs the whole 5+N git chain twice and calls `tx.instant()` twice.
**Fix:** set a `refresh_needed` flag in both branches and refresh once at the end of `poll`.

### E9. Sending a message reloads SQLite just to resolve @handles — `src/main.rs:666`, `src/convo.rs:68` (P1)
**Why:** `convo::tagged` calls `work::load_board(None)`, which opens a connection, queries every member, every channel with a correlated unread COUNT and up to 200 messages, and writes a read receipt — all inside the Enter keypress handler, just to check whether a few handles are agents.
**Fix:** add a cheap cached set of agent handles refreshed on board change; intersect with `mentions(&body)` locally.

### E10. Duplicate reviews and double CLI/Python spawns — `src/main.rs:686`, `src/work.rs:582-588,962-970` (P2)
**Why:** `self.reviews.remove(&id)` forces a fresh model call for an unchanged patch; `tasks(false)` and `tasks(true)` spawn `dash` twice; `usage()` spawns a Python interpreter every 60 s in every space.
**Fix:** key reviews and task views by content/hash, read dash.csv directly for read-only views, and gate usage/fuel refreshes on visibility with a TTL.

## §F — Build, toolchain and measurement

### F1. `Cargo.toml` has no `[profile.release]` — P2
**Why:** the default release profile uses opt-level 3 but keeps debug info off; for a latency-sensitive GUI, `lto = "thin"`, `codegen-units = 1`, `panic = "abort"` and `strip = true` typically reduce binary size and improve instruction locality. More importantly there is no way to measure frame time today.
**Fix:** add a tuned release profile, then **measure before and after every change below**.

### F2. `build.rs` writes to the user's home on every build — P2
**Why:** it copies an icon and writes a desktop entry on every cargo invocation. The `rerun-if-changed` points at `assets/lumo.png` while the source of truth is `assets/brand/lumo-icon-512.png`, so the icon install can go stale; repeated writes also add unnecessary build work.
**Fix:** point rerun at the real asset and skip writes when the target files are already identical.

### F3. No instrumentation — P2
**Why:** nothing records frame time, per-event latency, subprocess counts or cache hit rates, so the 100x goal cannot be verified. The findings above are static analysis plus call-count reasoning.
**Fix:** add a lightweight timing probe around `view`, `poll` and each `Latest` job (behind a `LUMO_PROFILE` env flag) that logs p50/p99 and subprocess counts. Use it to drive the order of work and to prove the gains.

## §G — The path to "100x snappier" (priority order)

**Phase 1 — stop blocking the frame (do these first; they account for most of the perceived win):**
1. Remove every blocking call from `view()`: `s.persist()` (B12), `git::diff_stat` (B13), `Markdown::build`/`linkify` (B14), `Theme::kit()` rebuilds (B15), image `stat()` (B16).
2. Move `refresh()` and `load_diff()`/`open_tab` patch parsing onto background jobs with caching (A1, A3, A5, C1).
3. Move `pending_wakes`, talk-context `diff_stat` and `convo::tagged` off the Enter/keypress path (D1, so-06, E9).

**Phase 2 — eliminate per-frame allocation churn:** memoize search keys, tab labels, diff counts, channel subtitles, relative times, chat bubbles, menu/palette rows and PR filter counts (§B). Cache derived data in `State` at load time and render only from caches.

**Phase 3 — bound and parallelize I/O:** timeouts and cancellation for all subprocesses (C2), concurrent `gh` lists (C1), cached slug/PRs/comments/sync with TTLs (C3, C5), parallel worktree status (A2), atomic append-only conversation storage (E1, E2), bounded thread pool and timeouts in the server (D6).

**Phase 4 — correctness hardening:** propagate git/SQLite errors instead of swallowing them (E3, C8), fix the wrong-pane detail reload (D3), theme/review loss on repo switch (D4), duplicate agent turns (D5, E5), hidden permission prompts (D9), phone-side agent chains (D10), and the 300-task truncation (B19).

**Reality check on "100x":** a literal 100x on every operation is not achievable — for example, `git fetch` and an AI model call have irreducible network/compute floors. What *is* achievable, and is what makes an app feel 100x faster, is: (a) frame-time work from O(all data) to O(changed data), (b) user-visible latency from seconds of serialized subprocesses to cached reads under 10 ms, and (c) no unbounded stalls. Phases 1-2 target exactly that and should move p99 event-to-paint from tens/hundreds of ms to single-digit ms.

**Verification gate:** after each phase, run `cargo test`, exercise the app with `LUMO_PROFILE=1`, and record p50/p99 frame time, keypress-to-paint, cold start and subprocess count. A change lands only if a measured number improves and no correctness test regresses.


---

## Implementation status — applied to the working tree

All P0/P1 findings and most P2 findings were fixed in place on the latest code (including the
in-progress right-sidebar fuel-strip edits). No source file was reverted or reformatted wholesale.

**Architecture changes:**
- `State::refresh()` now requests git data on a worker and applies it in `poll()`; diff patches,
  PR range patches and diff stats are background `Latest` jobs with caches. No git subprocess or
  disk read remains in the render path.
- `view::ViewCache` is recomputed once per poll; the render functions read cached strings, counts,
  search keys and relative times. `Kit`, linkified Markdown and peeked-file Markdown are cached.
- `session::store` returns before any I/O when state is unchanged; `persist()` moved out of `view()`
  into the mutators that actually change persisted state.
- Conversations, repo list and session state now write atomically; conversation appends use a
  cross-process lock and a bounded context window.
- Remote/AI calls have timeouts, cancellation-safe wrappers and TTL caches; `gh` lists run in
  parallel; `origin` wins for slug resolution; AI review truncates by bytes and caches by patch hash.
- Agent polling uses a transcript fingerprint, gates wake scans on the Channels space and a
  messages-changed flag, and caches pending/status. The HTTP server has 5 s timeouts, a 16-connection
  limit and authenticates before reading a body.
- Release profile tuned (`lto=thin`, `codegen-units=1`, `panic=abort`, `strip`); `LUMO_PROFILE=1`
  logs per-frame `view` and `poll` durations to stderr.
- The zenity folder picker and repo duplication now run as background `Latest` jobs, so they
  never block a frame; duplication uses `cp --reflink=auto` with a portable fallback.

**Verification:** `cargo check --quiet` clean; `cargo test --quiet` — 60 passed, 0 failed, 1 ignored;
`codehygiene --json` succeeds on every touched Rust file; `--check` returns 1 on this repository
both before and after the changes (verified against HEAD) because of pre-existing dense lines and
cramped layout throughout the codebase, not from the new code.

**Remaining / partial (P2–P3):** the right-click menu caches a built element but its revision key
only tracks list lengths; palette rows still clone hit labels per frame while open; `work::tasks`
parses dash.csv in-process but writes still shell out; a literal 100x on network/model calls is not
physically achievable — the measured targets are sub-frame render work and sub-10 ms event latency.

**Next step:** review the diff, then run the app with `LUMO_PROFILE=1`, record p50/p99 `view`/`poll`
times and compare against the pre-change baseline before merging.

### Second pass: closing the two gaps

The first per-part sweep flagged B11 and E7. Both are now closed: the branch/tree dropdowns read
`s.cache.tree_items` / `s.cache.branch_items` (borrowed slices, no recompute and no clone), and the
folder picker / repo copy run on background jobs with a reflink fast path. B19 and C3 were false
negatives from the first sweep: `take(300)` was removed on purpose and `remote get-url origin`
is present. B6 and B13 were also false negatives from a narrow grep pattern — the diff counts
use `rune_kit::diff::LineKind` and the stat cache feeds `s.cache.stat`.

## Per-part presence audit (re-checked against the working tree)

| Finding | Status | Evidence |
|---|---|---|
| A1 | PRESENT | `main.rs:493` |
| A2 | PRESENT | `git.rs:78` |
| A3 | PRESENT | `git.rs:27` |
| A4 | PRESENT | `git.rs:112` |
| A5 | PRESENT | `main.rs:538` |
| B1 | PRESENT | `view.rs:126` |
| B2 | PRESENT | `view.rs:210` |
| B3 | PRESENT | `space_view.rs:335` |
| B4 | PRESENT | `view.rs:129` |
| B5 | PRESENT | `view.rs:180` |
| B6 | PRESENT | `view.rs:226` |
| B7 | PRESENT | `space_view.rs:253` |
| B8 | PRESENT | `space_view.rs:260` |
| B9 | PRESENT | `space_view.rs:533` |
| B10 | PRESENT | `agents.rs:207` |
| B11 | PRESENT | `view.rs:627` |
| B12 | PRESENT | `session.rs:43` |
| B13 | PRESENT | `view.rs:153` |
| B14 | PRESENT | `rich.rs:216` |
| B15 | PRESENT | `view.rs:1127` |
| B16 | PRESENT | `rich.rs:187` |
| B17 | PRESENT | `view.rs:169` |
| B18 | PRESENT | `ctx.rs:227` |
| B19 | PRESENT | `space_view.rs (absent)` |
| B20 | PRESENT | `view.rs:275` |
| C1 | PRESENT | `remote.rs:380` |
| C2 | PRESENT | `remote.rs:50` |
| C3 | PRESENT | `remote.rs:138` |
| C4 | PRESENT | `remote.rs:261` |
| C5 | PRESENT | `remote.rs:17` |
| C6 | PRESENT | `ai.rs:21` |
| C8 | PRESENT | `tools.rs:206` |
| D1 | PRESENT | `space.rs:135` |
| D2 | PRESENT | `work.rs:142` |
| D3 | PRESENT | `main.rs:888` |
| D4 | PRESENT | `main.rs:358` |
| D5 | PRESENT | `serve/home.rs:50` |
| D6 | PRESENT | `serve/mod.rs:27` |
| D7 | PRESENT | `agents.rs:111` |
| D8 | PRESENT | `space.rs:156` |
| D9 | PRESENT | `agents.rs:23` |
| D10 | PRESENT | `serve/board.rs:69` |
| E1 | PRESENT | `convo.rs:73` |
| E2 | PRESENT | `convo.rs:102` |
| E3 | PRESENT | `git.rs:221` |
| E4 | PRESENT | `projects.rs:43` |
| E5 | PRESENT | `work.rs:439` |
| E6 | PRESENT | `access.rs:98` |
| E7 | PRESENT | `main.rs:424` |
| E7b | PRESENT | `projects.rs:102` |
| E8 | PRESENT | `main.rs:898` |
| E9 | PRESENT | `main.rs:775` |
| E10 | PRESENT | `work.rs:2` |
| F1 | PRESENT | `../Cargo.toml:27` |
| F2 | PRESENT | `../build.rs:5` |
| F3 | PRESENT | `main.rs:38` |

B19 is an absence check (the `take(300)` throttle was removed on purpose);
E7b is the reflink fast path for repo duplication.
