# Aqro (アクロ)

> **A desktop terminal-session manager for orchestrating multiple CLI coding agents** (*Antigravity CLI*, *Claude Code*, *OpenCode*, *Hermes CLI*) with shared context, multi-account credential isolation, and native PTY performance.

---

## ⚡ Architecture & Stack

- **Desktop & Native Core**: Tauri (Rust backend + `portable-pty`) alongside high-performance WebSocket PTY runtime powered by native ConPTY / pseudo-terminals for zero-latency bidirectional streaming.
- **Frontend**: React 19 + TypeScript + Vite + `@xterm/xterm` + TailwindCSS.
- **Tiling Layout Engine**: Dynamic binary tree tiling with horizontal/vertical recursive splits, draggable resize handles, and keyboard-first spatial focus navigation.
- **Aesthetic**: Hyprland-inspired cyberpunk void theme (`#07090e`), luminous active focus borders, subtle backdrop blur, and custom monospace typography.

---

## 🔍 Phase 0 — Discovery Findings (Antigravity CLI)

During Phase 0 discovery, the installed Antigravity CLI was thoroughly inspected:
1. **CLI Inspection (`agy --help`)**:
   - `agy` does not provide `--config-dir` or `--profile` CLI flags.
2. **Credential & Configuration Storage**:
   - `agy` stores all configuration, session histories, logs, and token caches under `~/.gemini/antigravity-cli/` and `~/.gemini/config/`.
   - Paths like `~/.antigravity` or `~/.config/antigravity` are not used by the CLI.
3. **Environment Variable & Account Isolation Strategy**:
   - `agy` reads `$HOME` and `$USERPROFILE` directly to resolve `~/.gemini/`.
   - By scoping `USERPROFILE` (on Windows) and `HOME` (on Windows/Linux/macOS) in the spawned PTY process to point to `~/.aqro/profiles/antigravity/<alias>/`, `agy` runs completely isolated with its own `.gemini/` configuration, tokens, and history. Concurrent panes with different profiles never cross-contaminate.

---

## 🚀 Key Features

### 1. Agent Detection & Launcher
- On launch, Aqro scans `$PATH` and system directories across Windows, macOS, and Linux for `agy`, `claude`, `opencode`, and `hermes`.
- Shows detection status, resolved binary paths, and versions in the launcher.
- Press `Alt+N` or click `+ NEW AGENT SESSION` to open the launcher.

### 2. Hyprland-Inspired Tiling Terminal Manager & Window Snapping
- **Interactive Drag-to-Move & Snap**: Grab any terminal pane's title bar or grip handle to drag and dynamically snap into place:
  - **Pane Snapping**: Snap Left (`50%`), Snap Right (`50%`), Snap Top (`50%`), Snap Bottom (`50%`), or Center Swap (`⮂`).
  - **Workspace Perimeter Snapping**: Drag to the outer edges of the screen to snap across the full workspace (Workspace Left, Right, Top, Bottom halves).
  - **Live Snapping Ghost**: Glowing cyberpunk cyan overlay (`border-accent-cyan` with pulsating glow) showing precise drop targets in real time.
- **Floating / Detached Window Mode (`Alt+F`)**: Pop windows out into floating overlays with magnetic edge snapping, 8-way resize handles, and 1-click re-docking into the tiling tree.
- **Spatial Keyboard Movement**: Move or swap windows across the layout using `Alt + Shift + ← / → / ↑ / ↓`.
- **Recursive Binary Tree Tiling**: Split right (`Alt+Shift+H`) and split down (`Alt+Shift+V`).
- **Draggable Dividers**: Smooth split ratio adjustment with mouse drag.
- **Spatial Focus Navigation**: `Alt + H / J / K / L` or `Alt + Arrows`.
- **Maximize & Restore**: `Alt + M` to maximize pane; `Alt + W` to close.
- **Multi-Workspace Switcher**: `Alt + 1 .. 9` to switch tabs instantly.

### 3. In-Terminal Search & Terminal Superpowers
- **In-Terminal Find Bar (`Ctrl+F`)**: Real-time regex, case sensitivity, and whole word search with match navigation (`Enter` / `Shift+Enter`), highlighted occurrences, and match counter.
- **Font Zoom & Clear Buffer**: 1-click zoom in/out font scaling and buffer clear shortcuts.
- **Process Crash / Exit Recovery**: Interactive banner with 1-click `↺ Restart Session` to re-spawn terminated agent processes seamlessly without losing layout placement.

### 4. Multi-Cast Broadcast Command Mode (`Ctrl+Shift+B`)
- Send shell commands, builds, test runners, or agent prompts simultaneously to all panes or selected subsets of agent sessions in real-time.
- Quick suggestion chips (`git status`, `npm test`, `clear`, etc.) and agent type batch selectors (All AGY, All Claude, All OpenCode, All Hermes).

### 5. Shared Inter-Agent Context Scratchpad & Prompt Vault (`Alt+C`)
- Fast persistent markdown scratchpad synchronized across windows (`~/.aqro/scratchpad.md`).
- Prompt Vault featuring standardized templates (Root-Cause Bug Diagnosis, OWASP & Security Audit, Performance Optimization, TDD Suite, Clean Architecture Refactor).
- 1-Click "Send to Active Terminal" and "Copy to Clipboard".

### 6. Multi-Account Profiles for Antigravity CLI
- Isolated profiles stored under `~/.aqro/profiles/antigravity/<alias>/`.
- Each pane displays an account badge (e.g. `[default]`, `[work]`, `[personal]`).
- Settings & Profiles manager (`Alt+P`) allows adding new profiles, configuring custom environment variables, deleting profiles, and one-click re-authentication in an isolated terminal pane.

### 7. 1-Click Skill Library & Open-Source Hub (`~/.aqro/skills/`)
- **1-Click Skill Marketplace**: Browse a curated registry of 25+ production-grade skills across **Anthropic / Claude Code**, **Google Antigravity / Gemini**, and **Open-Source Community** ecosystems.
- **1-Click Installation**: Install any skill directly into `~/.aqro/skills/<name>/SKILL.md` with instant status feedback and WebSocket synchronization across all panes.
- **GitHub & Remote URL Importer**: Paste any public GitHub Markdown link, Gist, or raw URL to automatically parse frontmatter and install custom skills in 1-click.
- **Category & Source Filtering**: Filter by Architecture, Frontend, Backend, DevOps, Security, Testing, Languages (TypeScript, Python, Rust, Go), and AI/Prompt Engineering.
- **Inject to Active Project**: 1-click inject into the active workspace's agent folder (`.agents/skills/<name>/SKILL.md` for Antigravity, `.claude/skills/` for Claude, etc.).
- **Built-in Skill Creator & Editor**: Full Markdown editor with live frontmatter parsing, trigger condition tags, and validation.
- **New Project Scaffolder**: 1-click project directory creation with Git initialization and pre-installed skills.

### 8. VS Code-Style Git Source Control Panel
- Auto-refreshing Source Control panel (`Alt+G`) powered by filesystem watchers.
- Git Push & Pull remote synchronization buttons with ahead/behind indicators (`↑X ↓Y`).
- Stash (`git stash`) and Pop Stash (`git stash pop`) actions.
- Interactive Commit History Diff Viewer: click any commit in the log to inspect full unified patch diffs.
- Per-file or bulk stage (`+`), unstage (`-`), discard (`↺`), branch switcher, and commit input with `Ctrl+Enter` support.

---

## ⌨️ Keyboard Shortcuts Reference

| Shortcut | Action |
| :--- | :--- |
| `Drag Header` | Drag to move & snap into place (edges, halves, swap) |
| `Alt + Shift + ← / →` | Move / Swap active window left or right |
| `Alt + Shift + ↑ / ↓` | Move / Swap active window up or down |
| `Alt + E` | Equalize all pane splits to 50/50 ratio |
| `Alt + R` | Rotate split layout direction (Horizontal <-> Vertical) |
| `Alt + F` | Toggle Floating / Detached Window mode |
| `Ctrl + F` | Find / search text inside active terminal pane |
| `Ctrl + Shift + B` | Multi-Cast Broadcast command input to all panes |
| `Alt + C` | Toggle Shared Scratchpad & Prompt Vault |
| `Alt + N` | Open Agent Session Launcher |
| `Alt + Shift + H` | Split active pane horizontally (right) |
| `Alt + Shift + V` | Split active pane vertically (down) |
| `Alt + H / J / K / L` | Navigate focus between tiled panes |
| `Alt + M` | Toggle Maximize / Restore active pane |
| `Alt + W` | Close active pane |
| `Alt + 1 .. 9` | Switch to Workspace 1 through 9 |
| `Double Click Tab` | Inline rename workspace tab |
| `Alt + G` | Toggle Git Source Control Panel |
| `Alt + S` | Open Shared Skill Library & Scaffolder |
| `Alt + P` | Open Multi-Account Profile Manager |
| `Ctrl + Shift + P` / `Ctrl + K` / `F1` | Open Command Palette |
| `?` or `Ctrl + /` | Open Keyboard Shortcuts Cheat Sheet |

---

## 🛠️ Getting Started & Desktop App (.exe)

### 1. Launch Native Desktop App (.exe)
You can directly run the compiled standalone Windows desktop executable:
- **Standalone `.exe`**: [release/Aqro.exe](file:///C:/Users/nambu/OneDrive/Desktop/Projects/aqro/release/Aqro.exe)
- **1-Click Quick Launcher**: Double-click [launch-aqro.bat](file:///C:/Users/nambu/OneDrive/Desktop/Projects/aqro/launch-aqro.bat) in the project root.

### 2. Desktop Development Mode (Live Reload)
```bash
# Starts the local backend server, frontend, and opens the native desktop window
npm run dev
```

### 3. Build Standalone `.exe` from Source
```bash
# Builds the frontend, server bundle, and packages a Windows .exe into release/
npm run build:exe
```

### 4. Web-Only Mode (Browser Fallback)
```bash
# Run in browser mode on http://localhost:5173
npm run dev:web
``` 
