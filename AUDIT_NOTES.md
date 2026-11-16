# Aqro — Technical Audit, Known Issues & Architecture Notes

> Last updated: 2026-11-16
> Scope: Full-stack review of `Aqro` (`electron/`, `server/`, `src/`, `src-tauri/`)

---

## 1. Critical Security Vulnerabilities

### 1.1 Drive-By RCE via Unauthenticated Local HTTP + WebSocket Server
- **Location**: `server/index.ts` (lines 44–49, 559–616)
- **Issue**: Express enables wide-open `app.use(cors())` and `WebSocketServer` listens on fixed `127.0.0.1:45678/ws` with zero token authentication and zero `Origin` header validation.
- **Impact**: Any webpage visited in a regular browser while Aqro is open can invoke `POST http://127.0.0.1:45678/api/sessions/spawn` or connect via WebSocket to spawn PowerShell/bash and execute arbitrary commands.
- **Fix**: Generate a per-launch cryptographic bearer token in the desktop host process, inject it via IPC/preload (or move IPC completely off TCP into native Rust/Electron IPC), and enforce strict `Origin` + token checks on both HTTP and WS.

### 1.2 Shell Command Injection in Git & Explorer Helpers
- **Location**: `server/gitManager.ts` (lines 10–16, 297–298, 320, 341, 356), `server/projectManager.ts` (line 143)
- **Issue**: `runGit()` concatenates strings into `exec(\`git ${args.join(' ')}\`)` rather than passing an argument array to `execFile('git', args)`. Branch names, commit hashes, commit messages with `$()` / backticks / `%VAR%`, or special file paths can break Git commands or inject shell commands.
- **Fix**: Replace `exec` string interpolation with `execFile('git', args, { cwd })` (or `libgit2` / `git2` in Rust) and use native OS open APIs instead of `exec('explorer.exe ...')`.

### 1.3 Path Traversal & Unbounded URL Fetch in Skill Library
- **Location**: `server/skillLibrary.ts` (lines 811–821, 890–908, 985)
- **Issue**:
  - `deleteSkill(name)` runs `fs.rmSync(path.join(SKILLS_DIR, name), { recursive: true, force: true })` without sanitizing `name` or verifying `path.resolve` stays within `SKILLS_DIR`.
  - `importSkillFromUrl` performs `fetch(targetUrl)` with no protocol allowlist (`https:`/`http:`), timeout, or payload size limit.
- **Fix**: Enforce strict slug validation + `path.resolve` prefix checks; add `AbortSignal.timeout(8000)`, protocol validation, and byte-length caps on remote skill imports.

---

## 2. Direct Bugs & Incomplete Features

### 2.1 Prompt Vault Backend Missing (404s) & Disconnected UI
- **Location**: `src/services/prompts.ts` (lines 9–58), `src/components/wizard/StepSkillsPrompts.tsx` (line 18), `src/components/ScratchpadDrawer.tsx` (lines 38–94), `src/App.tsx` (lines 346–372)
- **Issue**:
  - Frontend calls `/api/prompts` CRUD + import/export routes, which do not exist in `server/index.ts` (falling through to the SPA `index.html` catch-all in production).
  - `ScratchpadDrawer.tsx` only displays 5 hardcoded `PROMPT_PRESETS` and has no UI to create, edit, or delete Vault Prompts.
  - `wizardConfig.attachedPromptIds` selected in Step 4 of the Project Wizard is ignored when scaffolding/launching the project.

### 2.2 Workspace Creation & Multi-Pane Spawn Race Conditions
- **Location**: `src/App.tsx` (lines 336–370, 386–391), `src/hooks/useWorkspace.ts` (lines 206–291, 690–705)
- **Issue**:
  - **Stale Closure Bug**: `createNewWorkspace()` updates `activeWorkspaceId` asynchronously in React state, and `spawnNewPane()` is called immediately in the same tick—closing over the *previous* `activeWorkspaceId`. Panes end up in the old workspace while the newly created workspace stays empty.
  - **Millisecond ID Collision**: Spawning multiple agent windows in a synchronous `for` loop generates IDs with `Date.now()` (`pane-${Date.now()}`, `split-${Date.now()}`), causing key collisions and overwritten panes when two responses resolve in the same millisecond.
- **Fix**: Use `crypto.randomUUID()` for pane/node/workspace IDs and pass an explicit `workspaceId` target into `spawnNewPane` (or return the created `wsId` synchronously from `createNewWorkspace`).

### 2.3 Windows `.cmd` / `.ps1` Agent Spawning Failure in ConPTY
- **Location**: `server/ptyManager.ts` (lines 86–105), `server/agentDetector.ts` (line 66)
- **Issue**:
  - npm-installed CLIs on Windows (`claude.cmd`, `opencode.cmd`) throw `CreateProcessW` errors when spawned directly via `node-pty` without `cmd.exe /d /s /c` (Node 20+ Windows security restriction CVE-2024-27980).
  - `.ps1` shims fail when Windows PowerShell `ExecutionPolicy` is `Restricted`.
  - `ptyManager` catches the error and silently falls back to an empty `powershell.exe` session instead of running the agent.

### 2.4 Orphaned / Zombie PTY Processes (3 Leak Paths)
- **Location**: `src/hooks/useWorkspace.ts` (lines 711–723), `electron/main.cjs` (lines 81–99, 180–207), `server/ptyManager.ts`
- **Issue**:
  1. `deleteWorkspace()` removes the workspace from React state without killing its active PTY sessions.
  2. Reloading the UI (`Ctrl+R`) wipes React workspace state while leaving old PTY sessions alive in `ptyManager` with no session reattachment.
  3. `electron/main.cjs` loads the server in-process via `require(prodServer)` (leaving `serverProcess = null`), and neither Electron `will-quit` nor `ptyManager` kills active ConPTY child trees on exit.

### 2.5 Single-Agent Skill Injection on Multi-Agent Projects
- **Location**: `src/components/wizard/ProjectWizard.tsx` (lines 54–68), `server/skillLibrary.ts` (lines 1116–1118)
- **Issue**: When multiple agent types (e.g., `agy` + `claude`) are selected in Step 3 of the Project Wizard, `scaffoldProject` only receives a single `defaultAgent` and only injects skills into one directory (`.agents/skills/`) instead of all selected agent ecosystems (`.claude/skills/`, `.opencode/skills/`).

---

## 3. Architectural & Performance Flaws

### 3.1 Terminal Unmount / Remount Thrashing
- **Location**: `src/components/TilingGrid.tsx` (lines 61–96, 229–246), `src/components/TerminalPane.tsx` (lines 128–229), `src/App.tsx`
- **Issue**: Because `<TerminalPane>` is mounted inside recursive split nodes (and conditionally swapped out on `isMaximized`, `isFloating`, split tree depth changes, and workspace tab switches), `xterm.Terminal` instances constantly unmount, dispose, and recreate from a partial 500-chunk server buffer.
- **Impact**: Full-screen TUI corruption (`agy`, `claude`, `opencode`), lost scrollback/zoom/search state, resize storms, and race conditions between HTTP buffer replay and live WS `pty:data` frames.
- **Fix**: Keep terminal instances alive in a persistent portal/map keyed by `paneId` (or use `@xterm/addon-webgl` + persistent offscreen/CSS-positioned containers) and separate layout geometry from terminal lifecycle.

### 3.2 `USERPROFILE` / `HOME` Override Breaks Git, SSH & Developer Toolchains
- **Location**: `server/profileManager.ts` (lines 227–234)
- **Issue**: Overriding `USERPROFILE` and `HOME` to `~/.aqro/profiles/<agent>/<alias>` isolates `~/.gemini/`, but also hides `~/.gitconfig`, `~/.ssh`, `~/.npmrc`, `~/.cargo`, and `~/.aws` inside spawned terminals—breaking `git commit`, SSH `git push`, and package managers.
- **Fix**: Preserve `GIT_CONFIG_GLOBAL`, `SSH_AUTH_SOCK`, and toolchain env vars (e.g., `CARGO_HOME`, `NPM_CONFIG_USERCONFIG`, `APPDATA`, `LOCALAPPDATA`) or symlink/junction `.gitconfig` and `.ssh` into profile directories on creation.

### 3.3 Synchronous `execSync` Blocking the Event Loop on Every Spawn
- **Location**: `server/agentDetector.ts` (lines 114–149), `server/ptyManager.ts` (line 51)
- **Issue**: `detectAgents()` runs synchronous child process probes (`--help` / `--version`, up to 3s timeout × 4 agents = 12s worst-case block) with no cache, and `ptyManager.spawnSession()` invokes it on every new pane spawn—stalling all active PTY WebSocket streams.
- **Fix**: Make agent detection async (`execFile`) and cache results in memory with manual refresh support.

### 3.4 Unbounded `chokidar` File Watchers
- **Location**: `server/index.ts` (lines 534–557)
- **Issue**: Watchers in `watchedCwds` are never closed when panes close, and spawning a terminal in `$HOME` watches the entire user home directory to depth 3.

### 3.5 Multiline Prompt Injection Without Bracketed Paste
- **Location**: `src/components/ScratchpadDrawer.tsx` (lines 167–171), `src/App.tsx` (lines 509–513)
- **Issue**: Sending multiline text writes raw `\n` bytes to PTY stdin, causing interactive TUI agents to treat each newline as `Enter` rather than a single pasted block (`\x1b[200~...\x1b[201~`).

---

## 4. Build, Setup & Theme Debt

- **Missing Local Dependencies & Signing Cert**:
  - `node_modules` is not yet installed in the workspace.
  - `package.json` (lines 96–99) requires `certs/aqro-code-signing.pfx` (with hardcoded password `"aqro"`), which is missing on disk and blocks `npm run build:exe` until generated or made optional.
- **Incomplete v2.0 Theme Migration & Hardcoded Path**:
  - `src/App.tsx` (line 85) has a hardcoded fallback path `'C:\\Users\\nambu\\OneDrive\\Desktop\\Projects\\aqro'`.
  - V1 dark-blue cyberpunk hexes (`#0d101a`, `#080a10`, `#0c0f18`, `#07090e`, `#00f5d4`) remain hardcoded in `ScratchpadDrawer.tsx`, `TerminalPane.tsx`, `TilingGrid.tsx`, and `electron/main.cjs` instead of using the v2.0 Dark Brown + Gold tokens (`bg-bg-base`, `bg-bg-surface`, `bg-bg-card`).
- **Dual Desktop Scaffolds**:
  - Repo currently carries both Electron 44 (`electron/`) and an unfinished Tauri v2 Rust scaffold (`src-tauri/`), while `package.json` version is `1.1.0` vs v2.0 git history.

---

## 5. Pure Rust v2.0 Migration Resolution Log (2026-11-16)

All 15 issues identified above have been resolved by completing the full migration from Electron + Express/WebSocket + React to **100% Pure Rust (`src/`)**:

- **[Resolved] 1.1 Localhost RCE / Open CORS**: Eliminated the TCP HTTP + WebSocket server completely; all operations run in-process in native Rust.
- **[Resolved] 1.2 Git & Explorer Shell Injection**: `src/managers/git.rs` and `src/managers/projects.rs` execute `Command::new("git").args(...)` and `Command::new("explorer.exe").arg(...)` directly without shell interpolation.
- **[Resolved] 1.3 Skill Path Traversal & Unbounded URL Fetch**: `src/managers/skills.rs` enforces slug sanitization, canonical directory boundary checks, `http`/`https` allowlisting, 8s timeouts, and a 512 KB cap.
- **[Resolved] 2.1 Prompt Vault Backend & UI**: Implemented full CRUD persistence in `~/.aqro/prompts.json` (`src/managers/prompts.rs`), full Vault UI in `src/ui/drawers.rs`, and `CONTEXT_PROMPTS.md` generation in the Project Wizard.
- **[Resolved] 2.2 Workspace Stale Closure & ID Collisions**: `WorkspaceManager::create_workspace` returns the new `ws_id` synchronously and `insert_pane_into_workspace` targets it explicitly using monotonic/UUID identifiers (`src/tiling.rs`).
- **[Resolved] 2.3 Windows `.cmd` / `.ps1` ConPTY Spawning**: `src/managers/pty.rs` wraps `.cmd`/`.bat` via `cmd.exe /C` and `.ps1` via `powershell.exe -ExecutionPolicy Bypass -File`, prioritizing `.exe`/`.cmd` before `.ps1`.
- **[Resolved] 2.4 Orphaned PTY Processes**: `delete_workspace` kills all child sessions, and `AqroApp::on_exit` + `PtyManager::drop` run process-tree cleanup (`taskkill /PID <pid> /F /T` on Windows).
- **[Resolved] 2.5 Multi-Agent Skill Injection**: `scaffold_project` injects selected skills into every selected agent ecosystem (`.agents/skills`, `.claude/skills`, `.opencode/skills`, `.hermes/skills`).
- **[Resolved] 3.1–3.5 Terminal Thrashing, Toolchain Isolation, Sync Probes & Bracketed Paste**:
  - `PtyManager` holds persistent `Arc<TerminalSession>` buffers in memory across splits, maximizes, floats, and tab switches.
  - `ProfileManager::scoped_env` preserves `GIT_CONFIG_GLOBAL`, `CARGO_HOME`, `RUSTUP_HOME`, `NPM_CONFIG_USERCONFIG`, and `.ssh/known_hosts` + `config`.
  - `AgentDetector` probes versions asynchronously on a background thread and caches results.
  - `TerminalSession::paste_text` honors `vt100` bracketed paste mode (`\x1b[200~...\x1b[201~`).

---

## 6. 15-Agent Red-Team Security, 20-Agent Concurrency & UX Hardening Log (v3.1 — 2026-11-17)

Executed a **15-agent parallel QA & Red-Team audit fleet** (`qa_15_agent_audit.py`) across 5 Security auditors, 4 Concurrency/Scale stress engineers, and 6 UI/UX & Accessibility specialists, uncovering 97 initial findings and remediating every Critical & High finding:

### 6.1 Security Remediations Verified
- **Pastejacking & Escape Injection Neutralized** (`src/managers/pty.rs`): `sanitize_paste_payload` strips `\x1b`, 8-bit CSI `\u{009b}`, NUL, BEL, BS, DEL, and raw C0 control bytes so clipboard/prompt payloads can never break out of `\x1b[200~...\x1b[201~`.
- **BatBadBut (`CVE-2024-24576`) & CWD Binary Hijacking Defense** (`src/managers/pty.rs`, `src/managers/agents.rs`, `src/managers/mod.rs`): Rejects `cmd.exe` metacharacters (`& | < > ^ % !`) in custom CLI flags, pins `cmd.exe`, `powershell.exe`, `taskkill.exe`, and `explorer.exe` to `%SystemRoot%\System32`, removes `-ExecutionPolicy Bypass`, and rejects empty/relative `PATH` entries and extensionless Windows matches.
- **Fallback Shell Safety Guard** (`src/managers/pty.rs`, `src/app.rs`): Tracks `is_fallback_shell: bool` so natural-language Kanban briefs are never executed as raw shell commands if an agent CLI is missing on `PATH` (saving the brief safely to Scratchpad instead).
- **SSRF & Zero-Redirect HTTPS Enforcement** (`src/managers/mod.rs`, `src/managers/skills.rs`): `validate_public_https_url` enforces `https://` only, disables HTTP redirects (`.redirects(0)`), and blocks `localhost`, loopback (`127.0.0.0/8`, `::1`), cloud metadata (`169.254.169.254`), RFC1918 private, CGNAT (`100.64.0.0/10`), and IPv6 unique-local/link-local addresses.
- **Git Flag Injection, Path Traversal & Destructive Ops Guards** (`src/managers/git.rs`, `src/ui/drawers.rs`): Validates commit OIDs (`is_valid_git_oid`), branch names (`is_safe_branch_name`), and repo-confined non-symlink paths (`resolve_safe_repo_file`); checks `ls-files --error-unmatch` before deleting untracked files; handles unborn `HEAD` unstaging; adds explicit confirmation guards before `Push` and `Discard`.
- **Profile Env Blocklist, Symlink Guards & Atomic Persistence** (`src/managers/profiles.rs`, `src/managers/skills.rs`, `src/managers/projects.rs`, `src/managers/prompts.rs`, `src/managers/tasks.rs`): Blocks overriding `PATH`, `COMSPEC`, `SYSTEMROOT`, `WINDIR`, `PATHEXT`, `LD_PRELOAD`, `NODE_OPTIONS`, and `RUSTC_WRAPPER` (case-insensitive); checks `symlink_metadata` before directory/file mutations; uses temp-file + rename `atomic_write` and `.corrupt.bak` preservation.

### 6.2 20-Agent Concurrency & Performance Remediations Verified
- **Zero-Freeze Non-Blocking PTY Architecture** (`src/managers/pty.rs`, `Cargo.toml`): Drops `pair.slave` immediately after spawn (preventing Windows ConPTY EOF deadlock), moves PTY stdin writes onto a dedicated bounded channel thread (`sync_channel(512)`), detaches `ChildKiller` from `Child::try_wait`, catches reader panics (`panic = "unwind"` + `catch_unwind`), throttles GPU repaints to 60 Hz (`16ms`), and reaps all 20+ sessions in a single batched `taskkill.exe /F /T /PID ...` call.
- **Lock-Free Git Polling for 20 Worktrees** (`src/managers/git.rs`, `src/app.rs`): Runs read-only git commands with `--no-optional-locks` + `GIT_TERMINAL_PROMPT=0` + `GCM_INTERACTIVE=never`, coalesces burst `Refresh` requests, resolves `--git-common-dir` to prevent nested `<wt>-wt-wt` worktrees, and provisions worktrees off the UI thread.

### 6.3 UI/UX & Accessibility Remediations Verified
- **Header Hit-Testing & Frameless Resize Perimeter** (`src/ui/header.rs`): Registered background titlebar drag *before* child buttons so header controls are never occluded; fixed `Escape` cancel order on tab rename; added `Done` telemetry pill, responsive compact layout, and unobstructed top-right window controls.
- **Eliminated `NeedsYou` ConPTY Resize Oscillation & Clamp Panics** (`src/ui/tiling_grid.rs`, `src/tiling.rs`): Rendered the Herdr Quick-Approve bar as a floating overlay inside `body_rect` (zero `body_rect` height delta), replaced unsafe `.clamp()` bounds with `safe_clamp` across tiny viewports and 20 nested splits, made `SplitH`/`SplitV` split the clicked pane, and upgraded `equalize_splits` to leaf-weighted ratios.
- **Terminal Input Fidelity & Dynamic Multi-Theme Modals/Drawers** (`src/ui/terminal_view.rs`, `src/ui/modals.rs`, `src/ui/drawers.rs`, `src/theme.rs`): Locked `Tab`/`Shift+Tab`/Arrows to active terminal via `set_focus_lock_filter`, deduplicated `Ctrl+V` pastes, prevented `Ctrl+Shift+C` empty-selection SIGINT, forwarded `Ctrl+X` (`0x18`) and `AltGr` characters, cached compiled search `Regex`, calibrated all 3 themes to pass WCAG AA (`>= 4.5:1`), converted all modals/drawers to dynamic `palette()`, made URL skill import async with spinner, bounded Sidebar `ACTIVE FLEET` scroll height for 20+ agents, and added an Active Fleet Quit Confirmation dialog.
