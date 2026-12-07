# Aqro v3.2 Design System & UX Architecture (`DESIGN.md`)

> **Inspiration Triad**: **Apple** (macOS Sequoia Spatial Craft, Typography & Material Depth) × **Herdr** (Live Agent State Telemetry & Glanceable Fleet Sidebar) × **BridgeMind** (Operational Modes `Code | Board | Thread`, Squad Presets, Kanban Dispatch & Git Worktree Isolation)

---

## 1. Stack
- **Runtime**: 100% Pure Rust (`rustc` / `cargo`, zero Chromium, zero Node.js, zero WebView)
- **GPU Rendering**: `eframe` + `egui` (`glow` hardware OpenGL backend, 60–144 FPS immediate-retained hybrid)
- **Icons**: Custom anti-aliased GPU vector icon engine (`src/ui/icons.rs` — zero OS emoji dependency)
- **Motion**: Time-based smooth interpolation (`ctx.animate_value_with_time` / `animate_bool_responsive`)
- **PTY & Terminal Core**: `portable-pty` (ConPTY) + `vt100` (10,000-line scrollback, 24-bit TrueColor, Bracketed Paste, visibility gating, live telemetry)

---

## 2. Theme System & Design Tokens (`~/.aqro/settings.json`)

Aqro ships five runtime-switchable studio themes with strict semantic layering (`Canvas` → `Surface` → `Card` → `Elevated` + Specular Hairlines):

| Token | **Aqro Reserve** (Default) | **Apple Graphite** | **Bridge Midnight** | **Aqro Daylight** | **High Contrast Dark** |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `bg.terminal` | `#0B0907` | `#090A0D` | `#070A12` | `#FAF8F4` | `#000000` |
| `bg.base` | `#110D0A` | `#0E1014` | `#0B101B` | `#F4F0E8` | `#050507` |
| `bg.surface` | `#181310` | `#15181E` | `#111827` | `#EBE5DA` | `#0C0D12` |
| `bg.card` | `#211A15` | `#1D2129` | `#182235` | `#FDFCF9` | `#14161E` |
| `bg.hover` | `#2B221C` | `#262B36` | `#212E46` | `#E2DBCF` | `#1E222E` |
| `accent.primary` | `#D8B442` | `#52A8FF` | `#8B95FA` | `#7A5400` | `#FFD447` |
| `accent.secondary` | `#C99B74` | `#B4B8C5` | `#47C4FB` | `#6E472B` | `#70E0FF` |
| `status.working` | `#7CC468` | `#36DB52` | `#38DBA0` | `#166A32` | `#5EEB7A` |
| `status.needs_you` | `#F2AE3D` | `#FFAA1D` | `#FBBF24` | `#8C4E00` | `#FFC233` |
| `status.done` | `#64AAE6` | `#64D2FF` | `#68AEFC` | `#14529E` | `#70C8FF` |
| `status.error` | `#E55C6C` | `#FF5C52` | `#F97575` | `#B01E2B` | `#FF7A85` |
| `fg.primary` | `#F4ECE2` | `#F5F6FA` | `#F1F5F9` | `#161310` | `#FFFFFF` |
| `fg.secondary` | `#CBBFB2` | `#C4C6CE` | `#CBD5E1` | `#322C26` | `#E6EAF2` |
| `fg.muted` | `#A4978A` | `#969AA6` | `#94A3B8` | `#524A40` | `#C2C9D6` |
| `fg.dim` | `#908376` | `#858A96` | `#7E8FA7` | `#5E554A` | `#A6B0C2` |
| `radius` | `10px` / `7px` | `10px` / `7px` | `10px` / `7px` | `10px` / `7px` | `10px` / `7px` |

---

## 3. Information Hierarchy & Spatial Layout

1. **Unified Custom Frameless Top Bar (40px — Apple macOS Style)**
   - **Left**: Brand mark + Active Space/Project selector pill + Sidebar toggle (`Ctrl+B`).
   - **Center**: **Operational Mode Segmented Control (`Code` | `Board` | `Thread`)** + **Omni-Spotlight Trigger (`Ctrl+K`)**.
   - **Right**: **Herdr Urgent Attention / Working / Done / Conflict Pills** (`Alt+U` 1-click jump) + Audit Log (`Alt+A`) + Git Worktree/Branch Pill (`Alt+G`) + Scratchpad/Vault (`Alt+C`) + Skills (`Alt+S`) + Profiles (`Alt+P`) + Theme Cycle (`Alt+T`) + Custom Window Controls (`—`, `□`, `✕` + edge resize handles).

2. **Left Glanceable Fleet & Spaces Sidebar (Herdr Style)**
   - **Active Agent Fleet Rollup**: Real-time list of every running or dormant session across all 7 CLI agents (`Antigravity`, `Claude Code`, `OpenCode`, `Hermes`, `Codex CLI`, `Gemini CLI`, `Aider`) + native shells, showing animated status orbs, turn counts, cost hints, and worktree collision indicators.
   - **Spaces (Repositories & Worktrees)**: Quick switching, filtering, Explorer reveal, and 1-click New Project Wizard.

3. **Three Operational Modes (BridgeMind Style)**
   - **`Code` Mode**: Binary-tree GPU tiling & floating panes with 2D geometric navigation (`Alt+H/J/K/L`, `Alt+Arrows`), split resizing (`Alt+Ctrl+Arrows`), clickable file/URL link overlays, Dormant pane restore & wake strategies, inline **Quick-Approve / Quick-Reply**, and **1-Click Squad Presets**.
   - **`Board` Mode (Kanban Mission Control)**: 4-column drag-and-drop board (`Backlog` → `In Progress` → `Review` → `Done`) persisted to `~/.aqro/tasks.json`. Cards hold Briefs, target agent, priority, tags, checklist items, base-branch worktree isolation, Shipped safety checks, and **`▶ Dispatch`**.
   - **`Thread` Mode (Structured Transcript & Composer)**: Block-parsed conversation timeline (`src/ui/thread_parser.rs`) with collapsible tool calls, syntax-highlighted code fences, inline diffs, Inter-Agent Handoffs, and bottom Prompt Composer (`Ctrl+Enter`).

---

## 4. Decisions Log
- **2026-11-16 — Init & v3.0 UX Upgrade**: Established `DESIGN.md` for Pure Rust `egui`/`glow` stack. Replaced OS emoji icons with custom GPU vector primitives (`src/ui/icons.rs`), introduced custom frameless Apple-inspired chrome with multi-theme tokens, Herdr real-time PTY state telemetry, BridgeMind `Code | Board | Thread` modes, Kanban task dispatcher (`src/managers/tasks.rs`), Squad Presets, and 1-click `git worktree` isolation.
- **2026-11-17 — 15-Agent Security & 20-Agent UX Hardening (v3.1)**: Calibrated all 3 studio palettes (`Aqro Reserve`, `Apple Pro Graphite`, `Bridge Midnight`) to pass WCAG AA contrast (`>= 4.5:1` on cards and surfaces), unified dynamic `palette()` tokens across 100% of modals and drawers, converted `NeedsYou` Quick-Approve into a zero-resize floating overlay, bounded `ACTIVE FLEET` scroll height for 20+ simultaneous agents, added modal backdrop scrims, Quit Confirmation guard, and refined geometric vector icons (`Help`, `Users`, `Bolt`, `Folder`, `Rotate`, `FloatWindow`).
- **2026-11-19 — Aqro v3.2 Architecture & 5-Pillar Upgrade**: Expanded CLI orchestration to 7 coding agents (`Codex CLI`, `Gemini CLI`, `Aider` added), added session persistence & dormant wake snapshots (`src/managers/session_store.rs`), full keyboard landmark cycling (`F6`/`Shift+F6`) and link detection (`src/ui/link_detector.rs`, `src/ui/keyboard_encoder.rs`), `Aqro Daylight` and `High Contrast Dark` palettes, Omni-Spotlight (`Ctrl+K`) with frecency ranking, Kanban drag-and-drop + Shipped safety inspection, structured Thread parsing (`src/ui/thread_parser.rs`) + Inter-Agent Handoffs, virtualized Split Diff Studio with inline review comments (`src/ui/diff_viewer.rs`, `src/ui/syntax.rs`), multi-worktree Collision Radar, execution policy guardrails (`src/managers/policy.rs`), and SHA-256 hash-chained Audit Logging (`src/managers/audit.rs`, `Alt+A`).
- **2026-12-08 — Desktop Attention Notifications (`src/notify/`)**: Background watcher thread (4 Hz, lock-free session atomics, debounced per-session state machine) raises *Needs input* / *Finished* / *Crashed* events even while the main window is minimized. Native WinRT toasts (registered AUMID `Aqro.AgentFleet`, silent, XML-escaped agent text, auto-withdrawn when answered or when Aqro regains focus) + in-memory synthesized WAV chimes via `PlaySoundW`. Floating bubble is an eframe **deferred viewport** (own repaint schedule, never re-runs the main UI), `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, spring physics, atomic center-preserving resizes via `SetWindowPos`, calm low-fps ambient mode after 8 s. Root window is created transparent for GL alpha, so the main UI paints an opaque `bg.base` layer first. QA hooks: `AQRO_HOME`, `AQRO_NOTIFY_DEMO=1`, `AQRO_BUBBLE_SNAPSHOT_DIR`, `AQRO_ROOT_SNAPSHOT`.

---

## 5. Component Inventory
- `ui::icons` — Anti-aliased GPU vector icon set & pulsing telemetry badges
- `ui::header` — Unified custom frameless titlebar, segmented mode switcher, Spotlight trigger, fleet telemetry/conflict pills, workspace tab strip
- `ui::sidebar` — Animated Spaces & Live Fleet Roster sidebar (`Working` / `Needs You` / `Done` / `Idle` / `Dormant`)
- `ui::tiling_grid` — Specular layered pane cards, Dormant pane snapshot/wake cards, Squad Preset Launchpad, inline `Needs You` quick-approve/reply bar, snap ghosts
- `ui::board_view` — Drag-and-drop 4-column Kanban Mission Control with card detail drawer & 1-click Agent + Worktree Dispatch
- `ui::thread_view` / `ui::thread_parser` — Structured transcript parser (markdown, code fences, tool calls, diffs) & multiline prompt composer
- `ui::terminal_view` / `ui::keyboard_encoder` / `ui::link_detector` — Batched GPU VT100 renderer with visibility gating, full xterm keyboard encoding, file/URL link detection, regex search, zoom, and scrollback pill
- `ui::diff_viewer` / `ui::syntax` — Virtualized Split/Unified Diff Studio with word-level diffs, syntax highlighting, hunk staging/discard, and inline review submission
- `ui::drawers` — Git Source Control + Worktree/Collision manager, Shared Scratchpad, Prompt Vault & Template Preview
- `ui::modals` — 5-Step Project Wizard, Session Launcher, Skill Marketplace, Multi-Account Profiles (with redacted env inspection), Broadcast, Omni-Spotlight, Handoff Modal, Audit Log Viewer, Shortcuts, Quit Confirm
- `managers::session_store` / `managers::policy` / `managers::audit` — Session & snapshot persistence, execution risk guardrails, and tamper-evident SHA-256 audit log
