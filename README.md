# Aqro (アクロ) — Pure Rust Agent Fleet Studio (v3.2)

> **A 100% Pure Rust, GPU-accelerated desktop workspace for orchestrating autonomous CLI coding agents** (*Antigravity*, *Claude Code*, *OpenCode*, *Hermes*, *Codex CLI*, *Gemini CLI*, *Aider*, and native shells).
> Crafted with **Apple** spatial precision, **Herdr** live agent state telemetry, and **BridgeMind** multi-mode execution (`Code | Board | Thread`).

---

## ✨ Design & UX Pillars (v3.2)

1. **Spatial Chrome, 5 Studio Themes (`Alt+T`) & 2D Tiling Navigation**
   - Custom unified 40px frameless window bar with native edge/corner resize handles, crisp anti-aliased GPU vector icons (`src/ui/icons.rs`), specular top hairlines, and `F6` / `Shift+F6` keyboard landmark focus cycling (`Header` → `Sidebar` → `Canvas` → `Right Drawer`).
   - 2D geometric pane focus & swap (`Alt+H/J/K/L`, `Alt+Arrows`, `Alt+Shift+Arrows`) plus live split resizing (`Alt+Ctrl+Arrows`).
   - Instant runtime theme switching (`~/.aqro/settings.json`):
     - **Aqro Reserve** (Warm Espresso `#110D0A` + Champagne Gold `#D8B442`)
     - **Apple Pro Graphite** (Space Black `#0E1014` + System Blue `#52A8FF`)
     - **Bridge Midnight** (Deep Slate `#0B101B` + Electric Indigo `#8B95FA`)
     - **Aqro Daylight** (Warm Stone Light `#F4F0E8` + Amber Ink `#7A5400`)
     - **High Contrast Dark** (WCAG AAA `#050507` + High-Vis Gold `#FFD447`)

2. **Live Telemetry, Session Persistence & Dormant Wake**
   - Real-time PTY stream analysis (`src/managers/pty.rs`) surfaces **Working**, **Needs You** (`Alt+U` 1-click jump + inline **`[✓ Approve (y)]` `[✕ Deny (n)]` `[↵ Enter]`**), **Done**, **Idle**, and **Exited**, plus turn/token/cost telemetry hints and fleet summaries.
   - Workspace layouts and scrollback snapshots (`~/.aqro/sessions.json`) persist across restarts with **Wake** / **Wake All Dormant** strategies (native CLI resume, fresh launch, or custom shell).

3. **Omni-Spotlight (`Ctrl+K`), Kanban Drag-and-Drop & Inter-Agent Handoffs**
   - **`Code` Mode (`Ctrl+1`)**: Recursive binary-tree GPU tiling + floating panes, drag-to-snap halves/swaps, clickable file/URL link detection (`OpenFileLink` → Split Diff Studio or configured external editor), and **1-Click Squad Topologies**.
   - **`Board` Mode (`Ctrl+2` — Mission Control Kanban)**: Persistent 4-column Kanban board (`Backlog` → `In Progress` → `Needs Review` → `Shipped` in `~/.aqro/tasks.json`) with drag-and-drop reordering, base-branch selection, worktree safety inspection on Shipped moves, and **`▶ Dispatch`**.
   - **`Thread` Mode (`Ctrl+3`)**: Structured block transcript parser (`src/ui/thread_parser.rs`) for markdown, code fences, tool calls, and diffs, paired with a multiline Prompt Composer (`Ctrl+Enter`) and **Inter-Agent Handoffs** across panes.
   - **Omni-Spotlight (`Ctrl+K`)**: Unified scoped search (`@panes`, `>commands`, `#tasks`, `/files`, `:prompts`) with frecency ranking.

4. **Split Diff Studio, Inline Review Comments & Worktree Collision Radar**
   - Virtualized side-by-side / unified diff viewer (`src/ui/diff_viewer.rs`) with syntax highlighting (`src/ui/syntax.rs`), hunk staging/discard, inline line review comments, and **`SendReview`** directly to an active coding agent pane.
   - 1-click **Git Worktree Isolation** with custom base branches and periodic **Fleet Collision Radar** highlighting concurrent edits across worktrees.

5. **Execution Policy Guardrails, Profiles & Tamper-Evident Audit Log (`Alt+A`)**
   - Risk classifier (`src/managers/policy.rs`) with `Guarded` (default), `WorkspaceSafe`, and `Unrestricted` modes across terminal dispatch, broadcast, quick replies, and git pushes.
   - Isolated multi-account profiles (`Alt+P`) with OS credential vault / redacted env inspection, plus a SHA-256 hash-chained **Audit Log** (`src/managers/audit.rs`, `Alt+A`).
   - Prompt Vault templates (`{{branch}}`, `{{diff}}`, `{{file}}`, `{{input:...}}`) with live `TemplatePreview` and token estimates.

6. **Desktop Attention Notifications & Floating Bubble (`src/notify/`)**
   - When Aqro is in the background and a Claude Code / Antigravity (or any) agent **needs your input**, **finishes a long turn**, or **crashes**, Aqro sends a native Windows toast plus a small synthesized chime.
   - A tiny always-on-top **bubble** (Wispr Flow style) floats above the taskbar while you're tabbed out: a cute blob mascot with a live waveform while agents work, an amber count badge when someone needs you, and a spring-animated expansion that shows *who* needs you and the actual prompt.
   - **Click** the bubble or toast → jumps straight to that pane. **Drag** it anywhere (position remembered). **Right-click / ×** dismisses. It never steals keyboard focus and stays out of the taskbar and Alt+Tab.
   - Toggle desktop toasts, sound, bubble, and "finished" pings in **Studio Settings → Notifications** (with a *Send test notification* button).

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + 1` / `2` / `3` | Switch Mode: **Code** / **Board** / **Thread** |
| `Alt + U` | Jump to Next Blocked Agent (**Needs You**) |
| `Alt + T` | Cycle 5 Studio Themes |
| `Ctrl + K` / `Ctrl + Shift + P` / `F1` | Open Omni-Spotlight Command Palette |
| `F6` / `Shift + F6` | Cycle Keyboard Region Focus (`Header` / `Sidebar` / `Canvas` / `Drawer`) |
| `Alt + N` | Open Agent Session & Worktree Launcher |
| `Alt + O` | Open 5-Step New Project Wizard |
| `Ctrl + O` | Open Existing Folder on Disk |
| `Ctrl + B` / `Alt + B` | Toggle Fleet & Spaces Sidebar |
| `Alt + Shift + H` / `V` | Split Active Pane Right / Down *(Code mode)* |
| `Alt + H / J / K / L / Arrows` | 2D Spatial Focus Navigation *(Code mode)* |
| `Alt + Shift + Arrows` | Swap Active Pane Spatially *(Code mode)* |
| `Alt + Ctrl + Arrows` | Resize Active Split Ratio *(Code mode)* |
| `Drag Pane Header` | Interactive Snap / Swap / Perimeter Split *(Code mode)* |
| `Alt + F` / `Alt + M` | Toggle Floating Window / Maximize Active Pane *(Code mode)* |
| `Alt + E` / `Alt + R` | Equalize Splits 50/50 / Rotate Split Directions *(Code mode)* |
| `Alt + W` | Close Active Terminal Pane *(Code mode)* |
| `Alt + 1 .. 9` | Switch Workspace Tab 1–9 |
| `Ctrl + F` | In-Terminal Search (Regex / Case / Whole Word) |
| `Ctrl + Shift + C` / `V` | Copy Terminal Selection / Paste Clipboard |
| `Ctrl + Enter` *(Thread)* | Send Thread Prompt Composer |
| `Ctrl + Shift + B` | Multi-Cast Broadcast Command Input |
| `Alt + C` | Toggle Shared Scratchpad & Prompt Vault |
| `Alt + G` | Toggle Git Source Control Drawer |
| `Alt + A` | Toggle Policy Audit Log Viewer |
| `Alt + S` / `Alt + P` | Open Skill Library / Multi-Account Profiles |
| `Ctrl + /` | Open Keyboard Shortcuts Reference |

---

## 🛠️ Run & Build

- **Standalone Native `.exe`**: Run [release/Aqro.exe](file:///C:/Users/nambu/OneDrive/Desktop/Projects/AqroCLi/Aqro/release/Aqro.exe) or [launch-aqro.bat](file:///C:/Users/nambu/OneDrive/Desktop/Projects/AqroCLi/Aqro/launch-aqro.bat)
- **Build Optimized Release Binary**: `cargo build --release`
- **Run Unit Tests**: `cargo test`
