# Aqro v3.0 Design System & UX Architecture (`DESIGN.md`)

> **Inspiration Triad**: **Apple** (macOS Sequoia Spatial Craft, Typography & Material Depth) × **Herdr** (Live Agent State Telemetry & Glanceable Fleet Sidebar) × **BridgeMind** (Operational Modes `Code | Board | Thread`, Squad Presets, Kanban Dispatch & Git Worktree Isolation)

---

## 1. Stack
- **Runtime**: 100% Pure Rust (`rustc` / `cargo`, zero Chromium, zero Node.js, zero WebView)
- **GPU Rendering**: `eframe` + `egui` (`glow` hardware OpenGL backend, 60–144 FPS immediate-retained hybrid)
- **Icons**: Custom anti-aliased GPU vector icon engine (`src/ui/icons.rs` — zero OS emoji dependency)
- **Motion**: Time-based smooth interpolation (`ctx.animate_value_with_time` / `animate_bool_responsive`)
- **PTY & Terminal Core**: `portable-pty` (ConPTY) + `vt100` (10,000-line scrollback, 24-bit TrueColor, Bracketed Paste, live telemetry)

---

## 2. Theme System & Design Tokens (`~/.aqro/settings.json`)

Aqro ships three runtime-switchable studio themes with strict semantic layering (Canvas → Surface → Card → Elevated + Specular Hairlines):

| Token | **Aqro Reserve** (Default) | **Apple Graphite** (macOS Pro) | **Bridge Midnight** (Slate) |
| :--- | :--- | :--- | :--- |
| `bg.terminal` | `#0B0907` | `#090A0C` | `#070A12` |
| `bg.base` | `#110D0A` | `#0E1014` | `#0B101B` |
| `bg.surface` | `#181310` | `#15181E` | `#111827` |
| `bg.card` | `#211A15` | `#1D2129` | `#182235` |
| `bg.hover` | `#2B221C` | `#262B36` | `#212E46` |
| `accent.primary` | `#D4AF37` (Champagne Gold) | `#4DA3FF` (System Blue) | `#818CF8` (Electric Indigo) |
| `accent.secondary` | `#B0835E` (Warm Bronze) | `#A1A1AA` (Titanium) | `#38BDF8` (Sky Cyan) |
| `status.working` | `#7CA064` (Sage Emerald) | `#32D74B` (Apple Green) | `#34D399` (Mint) |
| `status.needs_you` | `#E5A93C` (Signal Amber) | `#FF9F0A` (Apple Orange) | `#FBBF24` (Amber) |
| `status.done` | `#5B9BD5` (Cerulean) | `#64D2FF` (Ice Cyan) | `#60A5FA` (Blue) |
| `status.error` | `#C94B5B` (Crimson) | `#FF453A` (Apple Red) | `#F87171` (Coral Red) |
| `fg.primary` | `#F4ECE2` | `#F5F6FA` | `#F1F5F9` |
| `fg.secondary` | `#CBBFB2` | `#C4C6CE` | `#CBD5E1` |
| `fg.muted` (WCAG AA >=4.5:1) | `#A4978A` | `#969AA6` | `#94A3B8` |
| `fg.dim` | `#84776B` | `#767A86` | `#74859E` |
| `radius` | `10px` (outer) / `7px` (controls) | `10px` / `7px` | `10px` / `7px` |

---

## 3. Information Hierarchy & Spatial Layout

1. **Unified Custom Frameless Top Bar (40px — Apple macOS Style)**
   - **Left**: Brand mark + Active Space/Project selector pill + Sidebar toggle (`Ctrl+B`).
   - **Center**: **Operational Mode Segmented Control (`Code` | `Board` | `Thread`)** + **Spotlight Command Trigger (`Ctrl+K`)**.
   - **Right**: **Herdr Urgent Attention Pill (`● N Needs You` — `Alt+U` 1-click jump)** + Git Worktree/Branch Pill (`Alt+G`) + Scratchpad/Vault (`Alt+C`) + Skills (`Alt+S`) + Profiles (`Alt+P`) + Theme Cycle + Custom Window Controls (`—`, `□`, `✕` + edge resize handles).

2. **Left Glanceable Fleet & Spaces Sidebar (Herdr Style)**
   - **Active Agent Fleet Rollup**: Real-time list of every running agent across all workspaces with animated status dots:
     - `Working` (actively streaming output)
     - `Needs You` (detected confirmation/permission prompt `[Y/n]`, `Approve`, `Allow`, etc.)
     - `Done` (finished burst while unfocused — unreviewed badge)
     - `Idle` (waiting at prompt)
     - `Exited` (terminated with code)
   - **Spaces (Repositories & Worktrees)**: Quick switching, filtering, Explorer reveal, and 1-click New Project Wizard.

3. **Three Operational Modes (BridgeMind Style)**
   - **`Code` Mode**: Binary-tree GPU tiling & floating panes, enhanced with inline **Quick-Approve Banner (`[✓ Approve]` `[✕ Deny]`)** whenever an agent enters `Needs You`, plus **1-Click Squad Presets** on the Launchpad (*Solo AGY*, *Pair: AGY + Claude*, *Triad: Architect + Builder + QA*, *4× Swarm*).
   - **`Board` Mode (Kanban Mission Control)**: 4-column board (`Backlog` → `In Progress` → `Review` → `Done`) persisted to `~/.aqro/tasks.json`. Cards hold structured Briefs, target agent, optional **Git Worktree Isolation**, and **`▶ Dispatch Agent`** to spawn & brief an agent in 1 click, mirroring live agent telemetry back onto the card.
   - **`Thread` Mode (Readable Transcript & Composer)**: Clean, distraction-free block transcript of the focused agent session with a rich bottom **Natural-Language Prompt Composer** (`Ctrl+Enter` to send via Bracketed Paste) and quick action chips (`Approve y`, `Reject n`, `Interrupt Ctrl+C`, `Copy Transcript`, `Save to Scratchpad`).

---

## 4. Decisions Log
- **2026-11-16 — Init & v3.0 UX Upgrade**: Established `DESIGN.md` for Pure Rust `egui`/`glow` stack. Replaced OS emoji icons with custom GPU vector primitives (`src/ui/icons.rs`), introduced custom frameless Apple-inspired chrome with multi-theme tokens, Herdr real-time PTY state telemetry, BridgeMind `Code | Board | Thread` modes, Kanban task dispatcher (`src/managers/tasks.rs`), Squad Presets, and 1-click `git worktree` isolation.
- **2026-11-17 — 15-Agent Security & 20-Agent UX Hardening (v3.1)**: Calibrated all 3 studio palettes (`Aqro Reserve`, `Apple Pro Graphite`, `Bridge Midnight`) to pass WCAG AA contrast (`>= 4.5:1` on cards and surfaces), unified dynamic `palette()` tokens across 100% of modals and drawers, converted `NeedsYou` Quick-Approve into a zero-resize floating overlay, bounded `ACTIVE FLEET` scroll height for 20+ simultaneous agents, added modal backdrop scrims, Quit Confirmation guard, and refined geometric vector icons (`Help`, `Users`, `Bolt`, `Folder`, `Rotate`, `FloatWindow`).

---

## 5. Component Inventory
- `ui::icons` — Anti-aliased GPU vector icon set & pulsing telemetry badges
- `ui::header` — Unified custom frameless titlebar, segmented mode switcher, Spotlight trigger, workspace tab strip
- `ui::sidebar` — Animated Spaces & Live Fleet Roster sidebar (`Working` / `Needs You` / `Done` / `Idle`)
- `ui::tiling_grid` — Specular layered pane cards, Squad Preset Launchpad, inline `Needs You` quick-approve bar, snap ghosts
- `ui::board_view` — BridgeMind-inspired 4-column Kanban Mission Control with 1-click Agent + Worktree Dispatch
- `ui::thread_view` — Clean readable session transcript reader & multiline prompt composer
- `ui::terminal_view` — Batched GPU VT100 renderer with selection, regex search, zoom, and scrollback pill
- `ui::drawers` — Git Source Control + Worktree manager, Diff viewer, Shared Scratchpad & CRUD Prompt Vault
- `ui::modals` — 5-Step Project Wizard, Session Launcher (with Git Worktree toggle), Skill Marketplace, Multi-Account Profiles, Broadcast, Spotlight Command Palette, Shortcuts
