# 04 — Implementation Plan (step by step)

Conventions for every step:
- Branch `feat/crew-1.0`. One commit per step: `crew(step N): <summary>`.
- Definition of done = `cargo build --release` ✓, `cargo test` ✓ (all existing QA suites too), `cargo clippy --all-targets -- -D warnings` ✓, the listed security IDs have tests, and the step's acceptance checks pass by hand.
- Don't reformat or refactor files you aren't changing. `app.rs` and `modals.rs` are huge: add new UI in new files and call them from `app.rs` with a few lines.
- New persisted fields are always `#[serde(default)]`. Old `~/.aqro/session_state.json` must still load (add a test with a fixture JSON copied from the current format).

---

## Phase 0 — Groundwork & spikes

### Step 0.1 — Crate layout + deps
- Add deps: `rusqlite` (bundled), `interprocess` 2, `getrandom`.
- Decide lib+bins vs `#[path]` include for sharing `crew/protocol.rs` with the bridge (see `02` §2). Record the choice at the top of `src/crew/mod.rs`.
- Create empty modules from `02` §2 with `//! purpose` docs; `src/bin/aqro-bridge.rs` with `fn main(){}`.
- Make sure `cargo build --release` puts `aqro-bridge.exe` next to `Aqro.exe`; update `launch-aqro.bat`/release copy step if the release folder is hand-maintained.
- **Accept:** both binaries build; tests green; release size delta noted in commit message.

### Step 0.2 — SPIKE: native session IDs (no production code)
For each of Codex, Agy, Hermes, OpenCode, find a reliable way to learn the conversation ID of a session we just launched, *inside an isolated profile HOME*. Try in this order: a flag to pre-assign/name the session; a `list --json` command and before/after diff; reading the store on disk read-only. Record for each: command, output format, latency, ambiguity cases.
- Output: `new-feature-1.0/spikes/native-session-ids.md` with a table → this fills the "spike" cells in `02` §8.

### Step 0.3 — SPIKE: MCP injection per agent
For each agent find the session-only way to add an MCP server (no writes to user config): Codex `-c mcp_servers…` (and the key that passes env vars through), Agy `--settings` JSON with `mcpServers`, Hermes, OpenCode (`OPENCODE_CONFIG_CONTENT`?). Use a throwaway stdio MCP server (e.g. a 30-line Python echo server in `spikes/`) to verify the tool shows up and env vars arrive.
- Output: `spikes/mcp-injection.md`.

### Step 0.4 — SPIKE: account-switch portability
Can a Codex / Agy / OpenCode conversation be moved between two isolated HOMEs and resumed? Test with two throwaway profiles. Record exact files involved. If not portable → carry-over stays the plan.
- Output: `spikes/thread-portability.md`. Also list the exact "usage limit" messages each CLI prints (search their docs/changelogs; `agy usage --json` output format).

---

## Phase 1 — F1 Agent Identity

### Step 1.1 — Identity model
- `crew/identity.rs`: `validate_name`, `validate_handle`, `handle_from_name("Code Reviewer") -> "@code-reviewer"`, `ensure_unique(handle, existing) -> "@builder-2"`, reserved handles (S26).
- Auto-name on spawn when none given: `"<Agent> <n>"` → `Claude 2` / `@claude-2`.
- `PaneState.color_idx` assigned round-robin from theme palette.
- **Tests:** validation table, uniqueness across all workspaces, reserved handles, unicode names. **Security:** S26.

### Step 1.2 — Rename UI
- `ui/rename_popup.rs`: double-click a pane header title (tiling_grid.rs ~line 864) or right-click → "Rename…" opens a small popup: Name, Handle (auto-follows name until edited), Color swatches. Enter = save, Esc = cancel.
- Launcher modal (`render_launcher_modal`) gets a "Name" field (optional).
- Name shows in: pane header, sidebar fleet list, Omni-Spotlight `@panes`, handoff modal, Board task cards.
- Claude panes launched after this step get `--name "<Display Name>"` so the name shows in Claude's own `/resume` picker too.
- Persisted via existing session state save. **Accept:** rename, restart app, names survive.

---

## Phase 2 — F2 Exact Resume

### Step 2.1 — NativeSessionRef + Claude pinning
- Add `NativeSessionRef` + `PaneState.native`, `last_active_at` (serde default).
- `crew/native_session.rs` with the resolver trait; implement **Claude** fully: on fresh spawn, generate UUIDv4, add `--session-id <uuid>`; store `native = {id, exact:true, profile_id}`. Don't add it when user args already contain `--resume/-r/--continue/-c/--session-id`.
- Replace `resolve_native_resume_args` usage in `wake_pane`: if `pane.native` exists → `resolver.resume_args()`, else old behavior.
- Update the existing test `native_resume_args_match_all_agents` (keep old function for fallback, add new tests).
- **Accept:** open two Claude panes in the same repo, talk to each, close Aqro, reopen, wake both → each resumes its own conversation.

### Step 2.2 — Discovery for other agents (from spike 0.2)
- Implement `discover()` for each agent the spike found reliable. Run on a background thread (`std::thread::spawn` + result via channel to UI), at +5 s/+20 s/+60 s after spawn and on exit. Mark ambiguous → leave None.
- Persist to `native_sessions` table too (once DB exists; until Phase 3 keep it in `PaneState` only).
- **No-lag:** zero process spawns on the UI thread. **Security:** S18 (validate IDs before storing).

### Step 2.3 — Welcome-back dialog + staggered wake
- Setting `startup_resume: Ask|Auto|Never` (in `tasks.rs` settings; default Ask) + toggle in settings UI.
- `ui/resume_dialog.rs` per `02` §8 (table with checkboxes, resume type badge ✓/~/✗, last active).
- Wake queue in `AqroApp`: `VecDeque<(pane_id, WakeStrategy)>`, pops one per 250 ms, `request_repaint_after(250ms)` while non-empty.
- Registry check: refuse to wake a pane whose native session is already live elsewhere (S21).
- Track `last_active_at` from PTY output timestamps (sample on save, not per frame).
- **Accept:** 8 dormant panes → Resume all → panes come up one by one, UI stays smooth (no frame > 50 ms).

---

## Phase 3 — F3 Hub & Bridge (headless, no UI yet)

### Step 3.1 — DB layer
- `crew/db.rs`: open `~/.aqro/aqro.db` (WAL, NORMAL, FK on), migrations from `02` §3.2, writer thread with batched transactions, read API that runs on a dedicated reader connection (never the UI thread).
- **Tests:** migrations idempotent; concurrent write/read; corrupt DB → backed up with existing `backup_corrupt_file` and recreated.

### Step 3.2 — Protocol + hub listener
- `crew/protocol.rs`: frame types, `read_frame`/`write_frame` with 64 KiB cap.
- `crew/hub.rs`: random pipe name, user-only ACL + reject-remote (S1, S2), accept thread, connection threads (≤32), hello/token auth with 2 s deadline + constant-time compare (S3, S4), token table `HashMap<token_hash, pane_id>` (store SHA-256 of token, compare hashes in constant time).
- `HubEvent` / `HubCommand` channels to the app; `CrewSnapshot` published by the app.
- Start hub in `AqroApp::init_with_home`; shut down cleanly on exit (drop listener, join threads with timeout).
- **Tests:** all S1–S6 tests from `03`.

### Step 3.3 — aqro-bridge (MCP stdio server)
- Read `AQRO_HUB_PIPE/AQRO_PANE_ID/AQRO_HUB_TOKEN`; if missing → start anyway and answer every tool with "not running inside Aqro".
- JSON-RPC 2.0 over stdio, newline-delimited; implement `initialize` (return `instructions` from hub `welcome`), `notifications/initialized`, `tools/list`, `tools/call`, `ping`. Log only to stderr. Exit when stdin closes.
- Tool schemas exactly as `02` §5 (JSON Schema with `maxLength`/`maximum`).
- **Tests:** feed scripted JSON-RPC into the bridge with a mock hub (in-process pipe) — golden responses.

### Step 3.4 — Wire spawn env + MCP injection
- In the spawn path (`pty_mgr.spawn` callers: launcher, wake, squads, kanban dispatch, handoff), add env `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, `AQRO_HUB_TOKEN` (fresh token per spawn) and the per-agent MCP args from spike 0.3. Centralise this in one function `crew::launch_decorations(agent, pane, profile) -> (extra_args, extra_env)` so no call site is missed.
- Per-pane MCP config files in `~/.aqro/run/` (S23, S24). Revoke token on exit/close.
- **Accept:** spawn Claude in Aqro, run `/mcp` inside it → `aqro` server connected, `crew_whoami` returns its name. Same for every agent the spike covered.

---

## Phase 4 — F4 Crew Chat

### Step 4.1 — Room engine
- `crew/room.rs`: message struct, ring buffer, `route()` per `02` §6, chain depth, token-bucket rate limits, redaction (S15), policy check (S8), auto-approve detection (S9), NeedsYou hold (S10), muted, shell skip.
- Delivery uses the **existing** `pending_briefs` path (extend `PendingBrief` with `crew_msg_id: Option<i64>` so delivery status flows back).
- **Tests:** S7–S11, S15, S27 tests from `03`; routing table tests.

### Step 4.2 — Slash commands
- `crew/commands.rs`: pure parser → `enum CrewCommand`. Fuzz/proptest-style table tests (no panics; unknown → Help). Wire each command to existing actions (launcher, wake, broadcast, handoff, rename).

### Step 4.3 — Crew Dock UI
- `ui/crew_dock.rs`, opened with **`Alt+I`** (free today) and a header button; `SidePanel::right("aqro_crew_dock")` declared **before** scratchpad/git drawers so it's the outermost right column; resizable 300–560 px; remembers width/open state in settings.
- Layout: **Roster strip** (every pane across every workspace: color dot, name, agent badge, account alias, state; click = focus pane; right-click = mute/rename/resume/switch) → **Message list** (virtualized per `02` §11; agent color bar; per-target delivery chips: queued / delivered / held ⏸ / blocked) → **Composer** (multiline, `Enter` send, `Shift+Enter` newline, `@` autocomplete from roster, `/` command autocomplete, "To:" chip defaulting to the focused pane).
- Blocked-chain and policy-held messages render inline [Deliver] [Drop] / [Continue ▶] buttons.
- Unread badge on the header button; "Needs You" agents pinned at the top of the roster.
- Make sure the composer counts as a text-input widget for `AqroApp::non_terminal_widget_focused` (app.rs ~line 379) so keystrokes don't leak into terminals.
- **Accept:** see `06-QA-CHECKLIST.md` §Crew. Perf budget from `02` §11 with a 5,000-message synthetic room (add a debug command to generate it).

### Step 4.4 — Agent-to-agent end-to-end
- Manual scenario: `@architect` (agy) asks `@builder` (claude) to implement; builder replies via `crew_post`; reviewer (codex) is pulled in by mention. Verify chain depth stops a ping-pong at 4.
- Write an integration test with two fake agents (scripted bridges) exercising post → push → reply.

---

## Phase 5 — F5 Shared Brain

### Step 5.1 — Vault + safe file API
- `crew/brain.rs`: root resolution (`~/.aqro/brains/<slug>-<hash8>`; setting to override per project), scaffold `README.md`, `context/project.md`, `inbox.md` on first use; path validation (S12–S14) with the fuzz test.
### Step 5.2 — Index
- FTS5 indexing thread per `02` §9, backlinks from `[[wikilinks]]`, front matter tags.
### Step 5.3 — MCP tools + chat hooks
- `brain_search/read/write/recent` in hub + bridge. `/note`, `/pin`, `/brain` commands. Daily chat export to `chat/YYYY-MM-DD.md` (on the DB thread, redacted).
### Step 5.4 — Brain UI
- A "Brain" tab in the Crew dock: search box, recent notes, read-only preview, buttons "Open in Obsidian" (if `obsidian://` handler registered, else "Open folder") and "Edit in external editor" (existing editor setting).
- **Accept:** a decision written by Claude via `brain_write` is found by Agy via `brain_search` within 5 s; the same file opens in Obsidian.

---

## Phase 6 — F6 Switch Account, Keep Thread

### Step 6.1 — Limit detection
- `crew/accounts.rs`: per-agent phrase lists (from spike 0.4), checked in the PTY reader on the new chunk only (cheap `memchr`/lowercase window), debounced 60 s. Sets `limit_hit_at` on the session; pane banner + Crew system message with account buttons (profiles for the same agent).
- Optional: "Usage" button for agy panes runs `agy usage --json` in background (in the pane's profile env) and shows the result in a tooltip.
### Step 6.2 — Claude exact transfer
- Implement the Claude plan from `02` §10 with S18–S22. Pane keeps its name/handle/color; header shows account alias change; audit log entry.
- **Tests:** temp dirs as two profiles; transcript copied; credentials files untouched; non-UUID rejected; size cap; symlink refusal.
### Step 6.3 — Carry-over for other agents (+ exact where spike 0.4 proved portability)
- Respawn under target profile with the handoff brief from the existing handoff builder + a link to the agent's brain journal. Label "~ carry-over".
- Hermes: show the pooled-credentials tip + one-click `hermes auth list` pane.
### Step 6.4 — Manual switch
- Pane context menu "Switch account…" and `/switch @x --account alias` use the same code path.

---

## Phase 7 — Hardening & release
- Run the full `03` test list; `cargo audit`; `cargo clippy -D warnings`.
- Perf pass with `AQRO_FRAME_STATS=1` against the budget.
- Update `README.md` (features, `Alt+I`, slash commands) and the shortcuts modal.
- Bump version to 3.3.0 / 4.0.0; rebuild `release/Aqro.exe` + `aqro-bridge.exe`; sign both with the existing cert script.
