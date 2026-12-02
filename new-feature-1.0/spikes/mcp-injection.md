# Step 0.3 Spike — Session-Only MCP Injection & Env Passthrough

Tested on Windows (`2026-12-02`) using isolated throwaway profile directories under `%TEMP%\aqro-spike-03` (`HOME`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`, `HERMES_HOME`, `XDG_*` redirected) with [echo_mcp.py](./echo_mcp.py) (37 lines) verifying MCP handshake (`initialize`, `notifications/initialized`, `tools/list`) and passthrough of `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` without making paid LLM calls.

## Summary Matrix

| Agent | Tested Version | Session-Only Injection (No User Config Writes) | Exact Flag / Env Key | Env Passthrough (`AQRO_HUB_PIPE`, `AQRO_PANE_ID`, `AQRO_HUB_TOKEN`) | Verdict |
|---|---|---|---|---|---|
| **Claude Code** | `2.1.334` | ✅ Yes | `--mcp-config <file-or-json>` (+ optional `--strict-mcp-config`) | ✅ Inherited directly from parent process env | **PASS — Exact session-only** |
| **Codex CLI** | `0.154.0` | ✅ Yes | `-c mcp_servers.aqro.command="<abs_bridge>"` `-c mcp_servers.aqro.args=[]` `-c mcp_servers.aqro.env_vars=["AQRO_HUB_PIPE","AQRO_PANE_ID","AQRO_HUB_TOKEN"]` | ⚠️ **Stripped by default**; MUST list keys in `mcp_servers.aqro.env_vars` | **PASS — Exact session-only (with `env_vars`)** |
| **OpenCode** | `1.18.30` | ✅ Yes | Env `OPENCODE_CONFIG_CONTENT='{"mcp":{"aqro":{"type":"local","command":["<abs_bridge>"]}}}'` | ✅ Inherited directly from parent process env | **PASS — Exact session-only** |
| **Antigravity (`agy`)** | `1.5.22` | ❌ No dedicated session-only MCP flag | `--settings` **rejects** `mcpServers`; reads `<HOME>/.gemini/config/mcp_config.json` (or `--gemini_dir=<dir>`) | ✅ Inherited directly from parent process env | **PARTIAL — Profile-HOME `mcp_config.json` (or push-only fallback)** |
| **Hermes Agent** | `v0.20.0 (2026.8.3)` | ❌ No CLI/env MCP override flag | Reads `$HERMES_HOME/config.yaml` `mcp_servers.aqro` | ⚠️ **Stripped by default** (`_build_safe_env`); MUST interpolate `${AQRO_HUB_*}` under `mcp_servers.aqro.env` | **PARTIAL — Profile-HOME `config.yaml` with `${VAR}` (or push-only fallback)** |

---

## Per-Agent Findings

### 1. Claude Code (`claude.exe` `2.1.334`)
- **Injection mechanism:**
  - `--mcp-config <configs...>` accepts either a path to a JSON file (e.g. `~/.aqro/run/mcp-<pane>.json`, `0600`) or an inline JSON string:
    ```json
    {
      "mcpServers": {
        "aqro": {
          "command": "C:\\path\\to\\aqro-bridge.exe",
          "args": []
        }
      }
    }
    ```
  - Note: `--strict-mcp-config` restricts MCP servers strictly to `--mcp-config`; omit it during normal Aqro launches so the user's own MCP servers remain available alongside `aqro`.
  - Also supports `--append-system-prompt "<text>"` for belt-and-braces crew identity instructions.
- **Env passthrough:**
  - Verified with both file and inline `--mcp-config` (`claude -p --bare --strict-mcp-config --mcp-config ... --debug mcp`).
  - Claude spawned `echo_mcp.py`, sent `server/discover` (note: `aqro-bridge` should handle/return JSON-RPC `-32601` for `server/discover` before `initialize`), then `initialize` -> `notifications/initialized` -> `tools/list`.
  - `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` all arrived in the MCP child process directly from parent env without appearing in `--mcp-config` or `argv` (satisfies S6).
- **Config cleanliness:**
  - Checked `$CLAUDE_CONFIG_DIR/.claude.json`: no `aqro`, `echo_mcp`, or `mcpServers` entries were persisted.
- **Verdict:** **PASS.** Use `--mcp-config <~/.aqro/run/mcp-<pane>.json>` (no tokens in the file) + env vars `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, `AQRO_HUB_TOKEN`.

---

### 2. Codex CLI (`codex.exe` `codex-cli 0.154.0`)
- **Injection mechanism:**
  - `-c, --config <key=value>` overrides TOML config for that invocation only:
    - `-c mcp_servers.aqro.command="<abs_bridge_path>"` (TOML string; backslashes escaped `\\`, or TOML literal string `'C:\...'` without escaping)
    - `-c mcp_servers.aqro.args=[]`
    - `-c mcp_servers.aqro.env_vars=["AQRO_HUB_PIPE","AQRO_PANE_ID","AQRO_HUB_TOKEN"]`
  - Verified with `codex mcp list --json` and `codex mcp get aqro --json` that all three `-c` flags parse cleanly into `transport.type = "stdio"`.
- **Env passthrough (CRITICAL finding):**
  - **Without `mcp_servers.aqro.env_vars`:** Codex **stripped** `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` — `echo_mcp.py` received `null` for all three!
  - **With `-c mcp_servers.aqro.env_vars=["AQRO_HUB_PIPE","AQRO_PANE_ID","AQRO_HUB_TOKEN"]`:** Tested via `codex exec --skip-git-repo-check ...`; Codex spawned `echo_mcp.py`, ran `initialize` -> `notifications/initialized` -> `tools/list`, and all three env vars arrived intact.
  - Because `env_vars` only names the variable keys (not the secret token values), `AQRO_HUB_TOKEN` stays out of `argv` (satisfies S6).
- **Config cleanliness:**
  - Inspected `$CODEX_HOME`: no `config.toml` was created or modified.
- **Verdict:** **PASS.** Requires `-c mcp_servers.aqro.env_vars=["AQRO_HUB_PIPE","AQRO_PANE_ID","AQRO_HUB_TOKEN"]` in addition to `command` (and `args=[]`).

---

### 3. OpenCode (`opencode.cmd` `1.18.30`)
- **Injection mechanism:**
  - Env var `OPENCODE_CONFIG_CONTENT` containing JSON:
    ```json
    {"mcp":{"aqro":{"type":"local","command":["C:\\path\\to\\aqro-bridge.exe"]}}}
    ```
  - Verified via `opencode debug config` and `opencode mcp list` (shows `✓ aqro connected`).
  - Merge behavior verified: when `$XDG_CONFIG_HOME/opencode/opencode.json` already defined `mcp.existing_user_mcp`, `opencode debug config` showed **both** `existing_user_mcp` and `aqro` under `mcp` — `OPENCODE_CONFIG_CONTENT` deep-merges and does not clobber existing user MCP servers.
- **Env passthrough:**
  - `opencode mcp list` spawned `echo_mcp.py`, ran `initialize` -> `notifications/initialized` -> `tools/list`, and `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` all arrived directly from the parent process env without needing `mcp.aqro.environment` in `OPENCODE_CONFIG_CONTENT` (keeping the token out of config JSON as well).
- **Config cleanliness:**
  - Checked `$XDG_CONFIG_HOME/opencode`: no files were created or modified.
- **Note on Windows execution:**
  - `opencode.ps1` fails under default PowerShell `ExecutionPolicy` (`UnauthorizedAccess`), whereas `opencode.cmd` (or `cmd /c opencode` / resolving the underlying binary) works. Check how `PtyManager` invokes `opencode` on Windows.
- **Verdict:** **PASS.** Set `OPENCODE_CONFIG_CONTENT` in the pane's launch env + `AQRO_HUB_*` env vars.

---

### 4. Antigravity (`agy.exe` `1.5.22`)
- **What did NOT work (`01-RESEARCH.md` hypothesis disproved):**
  - `agy --settings '{"mcpServers":{...}}'` **fails immediately** with exit code `1`:
    `Error: --settings: unknown setting "mcpServers"`
  - `--settings` only accepts `settings.json` keys (e.g. `statusLine`, `editorMode`), not `mcp_config.json` keys.
  - `--mcp-config` and `--plugin-dir` do not exist (`flags provided but not defined`).
  - Note also on `-p` / `--print`: `-p` takes the prompt as its string argument (`-p "hello"`), not as a boolean flag; placing flags after `-p` triggers an argument error.
  - `ANTIGRAVITY_GEMINI_DIR`, `GEMINI_DIR`, and `ANTIGRAVITY_CONFIG_REL_DIR` had no effect on `agy mcp list`.
- **What DOES work:**
  - `--gemini_dir=<path>` (or `--gemini-dir=<path>`) is accepted by top-level `agy` and `agy mcp list`, and caused `agy -p hi` to launch `echo_mcp.py` from `<path>/config/mcp_config.json`. **Caveat:** it also creates `<path>/antigravity-cli/` and redirects *all* `.gemini` state (conversations, settings, etc.) to `<path>`, so pointing it at a per-pane temp dir would isolate conversations/auth away from the user/profile `.gemini` state.
  - Standard MCP config location is `<HOME>/.gemini/config/mcp_config.json`:
    ```json
    {
      "mcpServers": {
        "aqro": {
          "command": "C:\\path\\to\\aqro-bridge.exe",
          "args": []
        }
      }
    }
    ```
- **Env passthrough:**
  - Verified with `agy -p hi` (both via `<HOME>/.gemini/config/mcp_config.json` and `--gemini_dir`): AGY sent `server/discover`, `initialize`, `notifications/initialized`, `tools/list`, `notifications/roots/list_changed`, and **inherited `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` directly from parent env** with no `env` entry in `mcp_config.json`.
- **Verdict:** **PARTIAL (no true session-only flag).**
  - **Recommended path in Aqro:** When launching AGY under an **Aqro-isolated profile** (`profiles.rs` sets `HOME`/`USERPROFILE` to `~/.aqro/profiles/agy/<slug>/`), Aqro owns that directory and can safely ensure `<profile_home>/.gemini/config/mcp_config.json` contains `mcpServers.aqro` with **only** `command: "<abs_bridge_path>"` and `args: []` (no tokens, no pane IDs). Multiple AGY panes sharing that profile each receive their own `AQRO_HUB_PIPE`/`AQRO_PANE_ID`/`AQRO_HUB_TOKEN` via process env.
  - When launching AGY **without** an isolated `HOME` (e.g. raw Default profile pointing at real `%USERPROFILE%`): do **not** silently edit the user's real `~/.gemini/config/mcp_config.json`; either run push-only (`"📵 no tools"`, as designed in `02-ARCHITECTURE.md` §5) or offer an explicit one-time opt-in ("Install Aqro MCP into this profile").

---

### 5. Hermes Agent (`hermes.exe` `v0.20.0 (2026.8.3)`)
- **CLI / env inspection (verified in `hermes_cli/main.py`, `hermes_cli/config.py`, `tools/mcp_tool.py`):**
  - Hermes has **no** session-only CLI flag or env var to inject MCP servers (`HERMES_CONFIG` appears only in `_ENV_VAR_NAME_DENYLIST`; `--ignore-user-config` skips `config.yaml`; `--safe-mode` disables all MCP servers).
  - Hermes reads `mcp_servers` from `$HERMES_HOME/config.yaml` (default `~/.hermes/config.yaml`) plus enabled plugins.
- **Env passthrough (CRITICAL finding in `tools/mcp_tool.py` `_build_safe_env` & `_interpolate_env_vars`):**
  - **By default, Hermes STRIPS parent env vars** before spawning stdio MCP servers (only `_SAFE_ENV_KEYS`, `XDG_*`, secret-backend keys, and explicit `env:` keys survive). Verified via `hermes mcp test aqro`: `AQRO_HUB_PIPE`, `AQRO_PANE_ID`, and `AQRO_HUB_TOKEN` all arrived as `null` when omitted from `mcp_servers.aqro.env`.
  - **With `${VAR}` interpolation in `config.yaml`:** `tools/mcp_tool.py::_interpolate_env_vars` resolves `${VAR}` from `os.environ` (and profile secret scope) at connection time:
    ```yaml
    mcp_servers:
      aqro:
        command: "C:\\path\\to\\aqro-bridge.exe"
        args: []
        env:
          AQRO_HUB_PIPE: "${AQRO_HUB_PIPE}"
          AQRO_PANE_ID: "${AQRO_PANE_ID}"
          AQRO_HUB_TOKEN: "${AQRO_HUB_TOKEN}"
    ```
  - Verified via `hermes mcp test aqro`: `✓ Connected`, `1` tool discovered (`aqro_echo`), and all three env vars arrived intact (`AQRO_HUB_PIPE`, `AQRO_PANE_ID`, `AQRO_HUB_TOKEN`) **without storing any token in `config.yaml`** (satisfies S6).
- **Verdict:** **PARTIAL (no true session-only flag; relies on `$HERMES_HOME/config.yaml`).**
  - **Recommended path in Aqro:** Note `profiles.rs` currently redirects `HOME`/`USERPROFILE` for all agents and sets `CLAUDE_CONFIG_DIR`/`CODEX_HOME`/`GEMINI_CLI_HOME` specifically, so for Hermes Aqro should also set `HERMES_HOME` inside the profile storage (e.g. `<profile_storage>/.hermes`). Inside an Aqro-owned `HERMES_HOME`, Aqro can write the token-free `mcp_servers.aqro` block above (using `${AQRO_HUB_*}` placeholders) to `$HERMES_HOME/config.yaml`. Multiple Hermes panes sharing one profile each pass their own `AQRO_HUB_*` in process env. If launched without an Aqro-owned `HERMES_HOME`, do not silently mutate the user's real `~/.hermes/config.yaml` (fall back to push-only or explicit user opt-in via `hermes mcp add`).

---

## Implementation Notes for Phase 3 (`aqro-bridge` & `launch_decorations`)
1. **`server/discover` probe:** Both Claude Code and AGY sent a JSON-RPC request with `"method": "server/discover"` before `"initialize"`. Ensure `aqro-bridge` returns a clean JSON-RPC `-32601` (`Method not found`) error for unknown methods rather than exiting or logging to stdout.
2. **No secrets in argv or config files (S6):** Confirmed achievable on all 5 agents:
   - Claude (`--mcp-config`), OpenCode (`OPENCODE_CONFIG_CONTENT`), and AGY (`mcp_config.json`) inherit `AQRO_HUB_*` directly from parent env.
   - Codex requires `mcp_servers.aqro.env_vars=["AQRO_HUB_PIPE","AQRO_PANE_ID","AQRO_HUB_TOKEN"]` (key names only, no values).
   - Hermes requires `env: { AQRO_HUB_PIPE: "${AQRO_HUB_PIPE}", ... }` in `$HERMES_HOME/config.yaml` (placeholder names only, no values).
3. **`aqro-bridge` graceful degradation when launched outside Aqro (Step 3.3):** Especially important for AGY and Hermes if the user later launches a profile outside Aqro where `mcp_config.json` or `config.yaml` already contains `aqro` — `aqro-bridge` will see missing/unexpanded `AQRO_HUB_PIPE` (or literal `"${AQRO_HUB_PIPE}"` in Hermes!) and should immediately report `"not running inside Aqro"` without failing handshake.
