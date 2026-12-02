# 01 — Research & Field Findings

## 1. What Aqro already has (don't rebuild it)

| Area | Where | State | What it means for us |
|---|---|---|---|
| PTY sessions | `src/managers/pty.rs` (`PtyManager::spawn`, `TerminalSession`) | Solid. Reader thread per session, repaint throttled (8 ms visible / 250 ms hidden), `paste_and_submit` with bracketed paste, `is_ready_for_brief()`, `activity_state()` (Working / NeedsYou / Done / Idle / Exited). | Crew delivery reuses `paste_and_submit` + the readiness check. |
| Queued brief delivery | `app.rs` `pending_briefs` loop (~line 2588) | Waits until agent is ready, refuses to type briefs into plain shells (sends to Scratchpad instead), audit-logs. | **The chat's delivery path is this queue.** No new PTY writer. |
| Persistence | `managers/session_store.rs`, `tiling.rs::from_persisted` | Saves layout + panes to `~/.aqro/session_state.json`; on load **every pane becomes `Dormant`**; 2000-line snapshot per pane. | Base for F2. |
| Resume | `session_store::resolve_native_resume_args` | Claude → `--continue`, Codex → `resume --last`, Gemini → `--resume`, Agy/Hermes/OpenCode → **nothing**. | **Bug:** `--continue` / `--last` = "most recent in this folder". Two Claude panes in one repo both resume the same chat. AGY/Hermes never resume. F2 fixes this. |
| Wake | `app.rs::wake_pane`, `WakeStrategy::{Resume,Fresh,Shell}`, "Wake All Dormant" | Works, manual only. | F2 adds a startup dialog + exact IDs + staggered wake. |
| Names | `PaneState.custom_title`, `PaneState.role_alias` | Fields exist and are displayed, **but there is no rename UI and no uniqueness**. | F1 makes them first-class. |
| Multi-account | `managers/profiles.rs` | Per-profile isolated HOME/USERPROFILE/APPDATA, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`; secrets in Windows Credential Manager (`keyring`). | F6 is mostly "move a conversation between two profiles". Note: because HOME is swapped per profile, **MCP config must be injected by CLI flags/env, not by editing user config files.** |
| Handoff | `HandoffModalState`, `open_handoff_for_pane` | Builds a brief from a pane's transcript and sends it to another pane/agent. | Reused as the "carry-over" fallback in F6. |
| Scratchpad / Prompt vault | right drawer, `prompts.rs` | Single shared text pad. | Brain (F5) supersedes it for long-term memory; keep scratchpad as-is. |
| Policy + audit | `policy.rs`, `audit.rs` | Risk classifier, Guarded/WorkspaceSafe/Unrestricted, SHA-256 hash-chained audit log. | Every chat delivery and account switch goes through these. |
| Async model | std threads + `Arc<Mutex>` + `mpsc`. `tokio` is only a transitive dep. | | **Keep it that way.** No async runtime in the UI app. |
| Toolchain | `stable-x86_64-pc-windows-gnu`; MinGW gcc 16.2 on PATH | | `rusqlite` with `bundled` will compile. |

`AUDIT_NOTES.md` describes the old Electron/Node version (HTTP server on `127.0.0.1:45678` with no auth). The Rust app has no network listener today. **The new hub must not bring that hole back** (see `03-SECURITY.md`).

## 2. Verified CLI capabilities (run on this machine, 2026-12-02)

| Agent | Version | Pre-assign session ID | Resume by ID | Name a session | Inject MCP without touching user config | Account isolation |
|---|---|---|---|---|---|---|
| Claude Code | 2.1.334 | ✅ `--session-id <uuid>` | ✅ `-r/--resume <id or name>` | ✅ `-n/--name <name>` | ✅ `--mcp-config <json or file>` (+ `--append-system-prompt`) | `CLAUDE_CONFIG_DIR` |
| Codex CLI | 0.154.0 | ❌ | ✅ `codex resume <uuid or name>` | ? (resume accepts "session name") → SPIKE | ✅ `-c mcp_servers.aqro.command=...` | `CODEX_HOME` |
| Antigravity `agy` | 1.5.22+ | ❌ | ✅ `--conversation/-r/--resume <id>` | ? | ✅ probably `--settings <json>` (session-only, never saved) → SPIKE confirm `mcpServers` key | Isolated HOME (profiles). `agy usage` shows quota |
| Hermes Agent | 0.20.0 | ❌ (but `--pass-session-id`) | ✅ `--resume <id or title>`, `-c <name>` | `hermes sessions rename` | SPIKE (`hermes mcp …`, config.yaml under isolated HOME) | Own `hermes profile` + **pooled creds `hermes auth add`** with exhaustion tracking |
| OpenCode | 1.18.30 | ❌ | ✅ `-s/--session <id>` (+ `--fork`) | ? | SPIKE (`OPENCODE_CONFIG_CONTENT` env?) | providers per HOME |
| Gemini CLI | not installed | — | `--resume` (index/latest) | — | settings.json | `GEMINI_CLI_HOME` |

Session storage observed on disk:

- **Claude:** `<CLAUDE_CONFIG_DIR or ~/.claude>/projects/<cwd with non-alnum → '-'>/<uuid>.jsonl` (confirmed: this very session is `…/C--Users-nambu-OneDrive-Desktop-Projects-aqro/2f287bef-….jsonl`). One file per conversation → **portable between accounts by copying one file.**
- **Codex:** no `sessions/` dir here; state lives in SQLite (`~/.codex/*.sqlite`, plus `migrate-rollouts` mentions "paginated thread history"). Copying a thread between `CODEX_HOME`s is **not proven**. SPIKE.
- **Agy:** `~/.gemini/antigravity-cli/conversations/` + `conversation_summaries.db`. `agy conversations list` exists. Portability: SPIKE.
- **Hermes:** SQLite session store (`hermes sessions …`, `export` to JSONL/Markdown). Native multi-credential pool makes F6 mostly "use Hermes' own pool".

Rule we derive: **"exact" resume and "exact" account transfer are guaranteed for Claude only today.** Every other agent gets *best available*: discovered ID if the spike finds a reliable way, else `--continue`-style, else a carry-over brief. The UI must show which one you're getting (✓ exact / ~ approximate).

## 3. Prior art (what others did, what we take)

- **herdr** (Rust agent multiplexer) — agent-state detection from process + output, persistent sessions, and a **local socket API that lets agents create panes, read output and wait on each other**. Aqro already copied the state idea; we take the "agents can call the multiplexer" idea via MCP.
- **BridgeMind** — Code/Board/Thread modes (already in Aqro).
- **Local agent chat rooms over MCP:** *Chat Room* (SQLite, one room per git project, human operator included), *Murmur* (one local daemon, each agent connects with its own label), *Bothread* (room + task board + notes), *WhatsAgent* (notes that Codex needs a manual "nudge" because it doesn't poll). Lesson: **pull-only (agent calls `read`) is not enough — you also need push (type into the agent's terminal when it's idle).** Aqro can do push because it owns the PTYs; standalone MCP servers can't. That's our edge.
- **Obsidian-style shared memory:** second-brain-mcp (read-only tools, human-approved writes), MemoryChat / AI Memory Hub (plain markdown in a vault, keyword search), Basic Memory (local markdown + MCP). Lessons: markdown is the source of truth; an index is derived; multi-agent writes need **append-mostly + edit leases/version checks**; never store credentials in the vault.

Sources: [herdr](https://github.com/ogulcancelik/herdr), [herdr guide](https://betterstack.com/community/guides/ai/herdr-ai-agent/), [Chat Room](https://pypi.org/project/chat-room/), [Murmur](https://raw.githubusercontent.com/instavm/murmur/main/README.md), [Bothread](https://mcpservers.org/servers/adamace9/bothread), [WhatsAgent](https://mcpservers.org/servers/ivanmak/whatsagent), [second-brain-mcp](https://github.com/noesskeetit/second-brain-mcp), [MemoryChat](https://github.com/dhawal-ss/memorychat), [AI Memory Hub](https://images.glama.ai/mcp/servers/vib28/ai-memory-hub).

## 4. Key decisions (and why)

| Decision | Chosen | Rejected | Why |
|---|---|---|---|
| How agents talk | **MCP tools (pull) + PTY injection when idle (push)** | PTY-only; MCP-only | Pull alone needs polling; push alone has no structured reply path or identity. |
| Transport app↔bridge | **Windows named pipe, per-launch random name, current-user ACL, reject remote clients**; Unix socket in `~/.aqro/run/` 0600 elsewhere | localhost TCP/HTTP | Browsers can't reach a named pipe (kills the drive-by RCE class from the old audit). No port to scan. |
| MCP server process | **Separate tiny console binary `aqro-bridge`** (stdio JSON-RPC, hand-rolled) | `Aqro.exe --mcp` subcommand; `rmcp` crate | `Aqro.exe` is `windows_subsystem="windows"`; a separate console bin makes stdio reliable. Hand-rolled MCP is ~300 lines and avoids pulling tokio into the build. |
| Agent identity | **Env vars `AQRO_PANE_ID` + `AQRO_HUB_TOKEN` (per spawn, 256-bit)**, inherited by the bridge the agent launches | Agent self-declares its name | An agent can't impersonate another pane; token rotates on every spawn. |
| Storage | **SQLite (`rusqlite` bundled, WAL)** at `~/.aqro/aqro.db` for rooms, native-session registry, brain index | JSONL files | FTS5 for the brain, cheap paging for chat, one writer thread. |
| Brain location | **`~/.aqro/brains/<project-slug>-<hash8>/`** (plain markdown, Obsidian-compatible) | `<repo>/.aqro/brain` | Your projects live under **OneDrive**, which uploads to the cloud. `~/.aqro` is outside OneDrive, so "everything local" actually holds. Setting lets you move it into the repo if you want it versioned. |
| Brain search | **SQLite FTS5 (BM25) + wikilink backlinks** | local embeddings | Fully local, fast, no model download. Embeddings can come later behind a setting. |
| Loop safety | **Chain-depth limit + per-agent rate limit + never inject into a "Needs You" pane** | Trust agents | Two agents can ping-pong forever and burn both quotas; typing into an approval prompt could approve a tool call. |
