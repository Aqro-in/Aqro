# Aqro (アクロ) — Pure Rust Agent Fleet Studio (v3.0)

> **A 100% Pure Rust, GPU-accelerated desktop workspace for orchestrating autonomous CLI coding agents** (*Antigravity CLI*, *Claude Code*, *OpenCode*, *Hermes CLI*, and native shells).
> Crafted with **Apple** spatial precision, **Herdr** live agent state telemetry, and **BridgeMind** multi-mode execution (`Code | Board | Thread`).

---

## ✨ Design & UX Pillars (v3.0)

1. **Apple-Inspired Frameless Spatial Chrome & Multi-Theme Studio (`Alt+T`)**
   - Custom unified 40px frameless window bar with native edge/corner resize handles, crisp anti-aliased GPU vector icons (`src/ui/icons.rs`), dual-depth cards with specular top hairlines, and 160ms spring-interpolated layout transitions.
   - Instant runtime theme switching (`~/.aqro/settings.json`):
     - **Aqro Reserve** (Warm Espresso `#110D0A` + Champagne Gold `#D4AF37`)
     - **Apple Pro Graphite** (macOS Space Black `#0E1014` + System Blue `#4DA3FF`)
     - **Bridge Midnight** (Deep Slate `#0B101B` + Electric Indigo `#818CF8`)

2. **Herdr-Inspired Live Agent Telemetry & Glanceable Fleet Roster**
   - Every PTY stream is analyzed in real time (`src/managers/pty.rs`) to surface live agent state across pane headers, workspace tabs, and the `ACTIVE FLEET` sidebar:
     - **Working** (pulsing emerald halo — actively streaming output)
     - **Needs You** (urgent amber beacon + header rollup pill + **`Alt+U` 1-click jump** + inline **`[✓ Approve (y)]` `[✕ Deny (n)]` `[↵ Enter]`** banner directly inside the pane!)
     - **Done** (cerulean badge when an unfocused agent completes a work burst)
     - **Idle** / **Exited**

3. **BridgeMind-Inspired Operational Modes (`Ctrl+1` / `Ctrl+2` / `Ctrl+3`)**
   - **`Code` Mode (`Ctrl+1`)**: Recursive binary-tree GPU tiling + floating panes, drag-to-snap halves/swaps, and **1-Click Squad Topologies** (*Pair Squad: AGY + Claude*, *Full-Stack Triad*, *4× Swarm Grid*).
   - **`Board` Mode (`Ctrl+2` — Mission Control Kanban)**: Persistent 4-column Kanban board (`Backlog` → `In Progress` → `Needs Review` → `Shipped` in `~/.aqro/tasks.json`). Write a structured **Brief**, choose a CLI teammate, toggle **Git Worktree Isolation**, and click **`▶ Dispatch`** to auto-provision a branch worktree, spawn the agent, inject the brief, and mirror live telemetry onto the card.
   - **`Thread` Mode (`Ctrl+3` — Clean Transcript & Prompt Composer)**: Distraction-free readable output stream with 1-click `Approve (y)` / `Reject (n)` / `Interrupt` / `Save Snapshot to Scratchpad`, paired with a multiline **Natural-Language Prompt Composer** (`Ctrl+Enter` via Bracketed Paste).

4. **1-Click Git Worktree Isolation (`git worktree add`)**
   - Available in both the **Session Launcher (`Alt+N`)** and **Kanban Dispatch**: automatically provisions `<repo>-worktrees/<slug>` on branch `aqro/<slug>` so parallel agents never collide on files or staging indexes.

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + 1` / `2` / `3` | Switch Mode: **Code** / **Board** / **Thread** |
| `Alt + U` | Jump to Next Blocked Agent (**Needs You**) |
| `Alt + T` | Cycle Studio Theme (Reserve Gold / Apple Graphite / Bridge Midnight) |
| `Ctrl + K` / `F1` | Open Spotlight Command Palette |
| `Alt + N` | Open Agent Session & Worktree Launcher |
| `Alt + O` | Open 5-Step New Project Wizard |
| `Ctrl + O` | Open Existing Folder on Disk |
| `Ctrl + B` / `Alt + B` | Toggle Fleet & Spaces Sidebar |
| `Alt + Shift + H` / `V` | Split Active Pane Right / Down |
| `Alt + H / J / K / L` | Spatial Focus Navigation |
| `Alt + Shift + Arrows` | Swap Active Pane Spatially |
| `Alt + F` / `Alt + M` | Toggle Floating Window / Maximize Active Pane |
| `Alt + E` / `Alt + R` | Equalize Splits 50/50 / Rotate Split Directions |
| `Alt + W` | Close Active Terminal Pane |
| `Alt + 1 .. 9` | Switch Workspace Tab 1–9 |
| `Ctrl + F` | In-Terminal Search (Regex / Case / Whole Word) |
| `Ctrl + Shift + C` / `V` | Copy Terminal Selection / Paste Clipboard |
| `Ctrl + Shift + B` | Multi-Cast Broadcast Command Input |
| `Alt + C` | Toggle Shared Scratchpad & Prompt Vault |
| `Alt + G` | Toggle Git Source Control Drawer |
| `Alt + S` | Open Skill Library & Marketplace |
| `Alt + P` | Open Multi-Account Profile Isolation Manager |
| `Ctrl + /` | Open Keyboard Shortcuts Reference |

---

## 🛠️ Run & Build

- **Standalone Native `.exe`**: Run [release/Aqro.exe](file:///C:/Users/nambu/OneDrive/Desktop/Projects/AqroCLi/Aqro/release/Aqro.exe) or [launch-aqro.bat](file:///C:/Users/nambu/OneDrive/Desktop/Projects/AqroCLi/Aqro/launch-aqro.bat)
- **Build Optimized Release Binary**: `cargo build --release`
- **Run Unit Tests**: `cargo test`
