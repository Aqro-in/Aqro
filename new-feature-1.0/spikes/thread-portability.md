# Spike 0.4 — Thread Portability & Usage-Limit Detection

Tested on 2026-12-02 on Windows (`x86_64`) using strictly isolated throwaway profiles (`home_a`, `home_b`) under `%TEMP%\aqro-spike-04` with `HOME`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME`, and `HERMES_HOME` overridden. No real user profile directories were modified.

Installed versions inspected:
- **Claude Code**: `2.1.334` (`C:\Users\nambu\.local\bin\claude.exe`)
- **Codex CLI**: `codex-cli 0.154.0` (`C:\Users\nambu\AppData\Local\Programs\OpenAI\Codex\bin\codex.exe`)
- **Antigravity (`agy`)**: `1.5.22` (`C:\Users\nambu\AppData\Local\agy\bin\agy.exe`)
- **Hermes Agent**: `v0.20.0 (2026.8.3)` (`C:\Users\nambu\AppData\Local\hermes\hermes-agent\`)
- **OpenCode**: `1.18.30` (`C:\Users\nambu\AppData\Roaming\npm\node_modules\opencode-ai\bin\opencode.exe`)

---

## 1. Cross-Home Conversation Store Portability

### Summary Verdict

| Agent | Store Portable? | Transfer Mechanism | Exact Files Involved | Recommended F6 Strategy |
|---|---|---|---|---|
| **Codex** (`0.154.0`) | **Yes (Portable)** | Copy rollout JSONL file (`sessions/` or `archived_sessions/`) to target `$CODEX_HOME`; Codex auto-backfills `state_5.sqlite` on startup | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<ts>-<uuid>.jsonl` (or `.jsonl.zst`, or `archived_sessions/...`). Do **not** copy `state_5.sqlite` or `auth.json` | **Exact transfer** (copy single validated `<uuid>` rollout file) |
| **OpenCode** (`1.18.30`) | **Yes (Portable via CLI)** | `opencode export <sessionID>` in src HOME → `opencode import <file>` in dst HOME (with `cwd` = target workspace) | `$XDG_DATA_HOME/opencode/opencode.db` (default `$HOME/.local/share/opencode/opencode.db`). **Never copy `opencode.db` raw** (contains `account`/`credential` tables!) | **Exact transfer via `export`/`import`** |
| **Agy** (`1.5.22`) | **Store Portable, Auth Blocker** | Copy `conversations/<uuid>.db` (+ `brain/<uuid>/`) to dst `%USERPROFILE%\.gemini\antigravity-cli\`; `conversation_summaries.db` auto-reconciles | `%USERPROFILE%\.gemini\antigravity-cli\conversations\<uuid>.db` + `brain\<uuid>\` | **Carry-over until keyring isolation is solved** (see critical caveat below) |

---

### 1.1 Codex CLI (`codex-cli 0.154.0`)

**Storage layout observed in `$CODEX_HOME` (`home_a\codex`):**
- `sessions\YYYY\MM\DD\rollout-<YYYY-MM-DDTHH-MM-SS>-<uuid>.jsonl` (also supports `.jsonl.zst` and `archived_sessions\`)
  - Line-delimited JSON with `ordinal`, `timestamp`, `type` (`session_meta`, `turn_context`, `response_item`, `event_msg`), and `payload`.
  - First line is `session_meta` containing `id` / `session_id` (UUID), `cwd`, `cli_version`, `model_provider`, etc.
- `state_5.sqlite` (SQLite WAL):
  - `threads` table (`id`, `rollout_path`, `created_at`, `updated_at`, `source`, `model_provider`, `cwd`, `title`, `sandbox_policy`, `approval_mode`, `tokens_used`, `has_user_event`, `archived`, `cli_version`, `first_user_message`, `preview`, `history_mode`, `name`, `project_id`, `originator`, etc.)
  - `thread_dynamic_tools`, `backfill_state`, `thread_spawn_edges`, `remote_control_enrollments`, `thread_sections`, `rollout_migration_state`, `rollout_migration_skipped_rollouts`, `projects`, `project_roots`, `project_idempotency_keys`, `thread_artifacts`, `external_agent_config_imports`.
  - **Important**: `threads.rollout_path` stores an **absolute path** (e.g., `...\home_a\codex\sessions\2026\12\02\rollout-...jsonl`), and `remote_control_enrollments` stores `account_id`.
- `thread_history_1.sqlite` (`thread_items`, `thread_history_projection_state`) — paginated item projection cache.
- `memories_1.sqlite`, `queue_1.sqlite`, `goals_1.sqlite`, `logs_2.sqlite`.
- `auth.json` — OpenAI/ChatGPT OAuth or API key credentials.

**Empirical test (`home_a` → `home_b`):**
1. Started a real thread (`01a23751-9722-7200-932c-6e09b864e3e6`) in `home_a` via `codex app-server` (`thread/start` + `turn/start`), producing `home_a\codex\sessions\2026\12\02\rollout-2026-12-02T20-43-43-01a23751-9722-7200-932c-6e09b864e3e6.jsonl`.
2. Copied **only** that `.jsonl` file into `home_b\codex\sessions\2026\12\02\` (fresh `home_b\codex`, no `state_5.sqlite`, no `thread_history_1.sqlite`, no `auth.json`).
3. In `home_b`:
   - `codex app-server` `thread/list` immediately listed the thread (`"preview":"hello spike"`, `"historyMode":"paginated"`), auto-backfilling `home_b\codex\state_5.sqlite` with `rollout_path` updated to `home_b\codex\sessions\...`.
   - `thread/resume` succeeded (`status: idle`), and `thread/read` (`includeTurns: true`) hydrated the user turn from the rollout file.
   - `codex exec resume --skip-git-repo-check 01a23751-9722-7200-932c-6e09b864e3e6 "ping"` from a different CWD (`home_b\work`) loaded `session id: 01a23751-9722-7200-932c-6e09b864e3e6` and proceeded straight to the API request (401 Unauthorized due to empty auth in `home_b`).

**Verdict & Transfer Rules for Codex:**
- **Portable.** Validate `<uuid>` (S18), locate the matching `rollout-*-<uuid>.jsonl` (or `.jsonl.zst`) under `<src_codex_home>/sessions/` (or `archived_sessions/`), and copy **only** that file to the identical relative path under `<dst_codex_home>` (S19, no symlinks).
- **Never** copy `auth.json`, `state_5.sqlite`, `remote_control_enrollments`, or `installation_id`. Codex automatically backfills `state_5.sqlite` in the target profile.
- Resume command: `codex resume <uuid>` (or `codex resume --all <uuid>` if CWD changed).

---

### 1.2 OpenCode (`1.18.30`)

**Storage layout observed (`home_a`):**
- Database path (`opencode db path`):
  - `$XDG_DATA_HOME\opencode\opencode.db` when `XDG_DATA_HOME` is set.
  - `$HOME\.local\share\opencode\opencode.db` when `XDG_DATA_HOME` is unset (tested by unsetting `XDG_*` with only `HOME`/`USERPROFILE`/`APPDATA`/`LOCALAPPDATA` set).
- **Critical security schema finding (`opencode db`):** `opencode.db` stores **both** session history and credentials in the same SQLite database:
  - Session/project tables: `project`, `project_directory`, `workspace`, `session`, `message`, `part`, `todo`, `session_share`, `session_context_epoch`, `session_input`, `session_message`, `event_sequence`, `event`, `permission`, `migration`, `data_migration`.
  - **Credential tables**: `account` (`email`, `url`, `access_token`, `refresh_token`, `token_expiry`), `account_state` (`active_account_id`, `active_org_id`), `control_account`, `credential` (`label`, `value`, ...).
  - Therefore, **copying `opencode.db` directly between profiles would violate S19** (leaking/overwriting auth tokens).

**Empirical test (`home_a` → `home_b` via `opencode export` / `opencode import`):**
- Inspected `opencode.exe` CLI handlers:
  - `opencode export [sessionID]` writes `Exporting session: <id>` to **stderr** and pure JSON (`{"info": <session>, "messages": [{"info": <message>, "parts": [<part>, ...]}]}`) to **stdout**.
  - `opencode import <file>` parses the JSON, validates `session.Info` + `MessageV2.Info` (`agent` and `model` required on messages) + `MessageV2.Part`, rebinds `projectID`, `directory`, and `path` to the current working directory's project, and upserts into `session`, `message`, and `part` **preserving the original `session.id`**.
- Tested round-trip from `home_a` (`ses_test123456789`) to `home_b`:
  - `opencode export ses_test123456789` → UTF-8 JSON file → `opencode import <file>` in `home_b` printed `Imported session: ses_test123456789` (exit 0).
  - `opencode session list` and `opencode db` in `home_b` confirmed `session`, `message`, and `part` rows all present under `ses_test123456789`.

**Verdict & Transfer Rules for OpenCode:**
- **Portable via built-in CLI (`export` / `import`).**
- Transfer steps:
  1. Validate `<sessionID>` (`[A-Za-z0-9._-]{1,128}`, S18).
  2. In source profile env, run `opencode export <sessionID>` (capture stdout only; do **not** pass `--sanitize` if exact context is wanted, or consider `--sanitize` optional) and write JSON to a 0600 temp file under `~/.aqro/run/`.
  3. In destination profile env with `cwd = pane_cwd`, run `opencode import <temp_json>`. Delete temp file afterward.
  4. Respawn with `opencode -s <sessionID>`.
- Never copy `opencode.db` directly.

---

### 1.3 Antigravity (`agy` `1.5.22`)

**Storage layout observed in `%USERPROFILE%\.gemini\antigravity-cli\`:**
- `conversations\<uuid>.db` — **per-conversation SQLite database** (observed 416 KB for an empty session), containing tables: `trajectory_meta`, `steps`, `gen_metadata`, `executor_metadata`, `parent_references`, `trajectory_metadata_blob`, `battle_mode_infos`.
- `brain\<uuid>\` — per-conversation scratch/upload/artifact directory.
- `conversation_summaries.db` — SQLite index (`conversation_summaries`, `conversations_fts` FTS5, `conversation_parents`). Stores `app_data_dir = 'antigravity-cli'` (relative name, not home-rooted) and `workspace_uris`.
- `.gemini\config\projects\default-cli-project.json`, `config.json`, `mcp_config.json`.

**Empirical test (`home_a` → `home_b`):**
1. Created conversation `c7f7f28b-19d1-413e-b5c4-1d497fa627dc` in `home_a` via `agy acp --disable-telemetry` (`session/new`).
2. Copied **only** `conversations\c7f7f28b-19d1-413e-b5c4-1d497fa627dc.db` and `brain\c7f7f28b-19d1-413e-b5c4-1d497fa627dc\` to `home_b\.gemini\antigravity-cli\` (without copying `conversation_summaries.db`, `installation_id`, or `config\`).
3. In `home_b`:
   - `agy conversations list` automatically reconciled `conversation_summaries.db` and listed `c7f7f28b-19d1-413e-b5c4-1d497fa627dc`.
   - `agy acp` `session/load` and `session/resume` succeeded and returned `"sessionId":"c7f7f28b-19d1-413e-b5c4-1d497fa627dc"`. (Note: `acp` `session/list` returned `[]` in `home_b` because `workspace_uris` in the copied trajectory still referenced `home_a\work`, while direct resume by ID via `session/load` / `session/resume` / `--conversation <uuid>` succeeded.)

**CRITICAL ACCOUNT-ISOLATION FINDING FOR `agy` (F6 Blocker):**
- During isolated testing in `home_a` (with `HOME`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, and `GEMINI_CLI_HOME` all redirected to `%TEMP%\aqro-spike-04\home_a`), `agy usage --json` **still authenticated as the host user's real Google account**!
- Inspected `home_a\.gemini\antigravity-cli\log\cli-*.log` and `agy.exe`:
  ```
  keyringAuth: loaded token, expiry=... expired=false
  ChainedAuth: authenticated via keyring (effective: keyring)
  ```
- `agy.exe` stores its Google OAuth token in **Windows Credential Manager** via `zalando/go_keyring`, **not** inside `%USERPROFILE%\.gemini\`.
- **Impact on F6**:
  1. For OAuth-authenticated `agy` users, swapping `HOME`/`USERPROFILE`/`APPDATA`/`LOCALAPPDATA` alone **does not switch accounts** — both profiles hit the same Credential Manager entry unless Aqro explicitly swaps `agy`'s Credential Manager token via `keyring` (or the profile uses `GEMINI_API_KEY` / `GOOGLE_API_KEY` / `AGY_ADC_AUTH` + `GOOGLE_APPLICATION_CREDENTIALS`).
  2. Once account auth is isolated (API key / ADC / Credential Manager swap), the `agy` conversation store itself (`conversations/<uuid>.db` + WAL/SHM if checkpointed + `brain/<uuid>/`) **is portable** across HOMEs and resumes via `--conversation <uuid>` (`-r <uuid>`). Until Credential Manager isolation is added for `agy` OAuth, keep `agy` account-switch labelled **`~ carry-over` (or disabled for OAuth-only profiles)** so users aren't misled into thinking the account switched.

---

## 2. Usage-Limit & Quota-Exhausted Error Messages

All strings below were extracted directly from the installed CLI binaries/sources on this machine.

### 2.1 Claude Code (`2.1.334`)

Extracted from `claude.exe` rate-limit detection (`Oia` / `Iia` / `Mia` + `5-hour` / `weekly` / `monthly` limit formatters):

- **Prefix list (`Oia`)**:
  - `"You've hit your..."` (e.g., `"You've hit your limit · resets ..."`, `"You've hit your monthly spend limit"`, `"You've hit your channel's monthly spend limit."`)
  - `"You've reached your..."` (e.g., `"You've reached your Fable limit for this week. Switch models?"`, `"You've reached your Fable limit"`)
  - `"You're out of usage credits"` (`"You're out of usage credits. Switch to another model"`, `"You're out of usage credits. Run /usage-credits to keep using"`, `"You're out of usage credits. See Usage in Settings"`)
  - `"Your org is out of usage · add funds to continue"`
  - `"Your org is out of usage · contact your admin"`
  - `"Your seat type doesn't include usage credits"` / `"Your seat type doesn't include usage"`
  - `"Your usage allocation has been disabled by your admin"`
  - `"Your group's usage limit is set to $0"`
  - `"Fable 5 requires usage credits"` (and regex `^(?:Fable|Haiku|Mythos|Opus|Sonnet)(?: [^\u00B7\n]{1,40})? requires usage credits\.`)
  - `"You're out of extra usage"`
  - `"Your seat type doesn't include extra usage"`
- **Other quota/window strings**:
  - `"Usage limit reached"`
  - `"5-hour limit"` / `"Reset your 5-hour limit now"` / `"Couldn't reset your 5-hour limit right now"`
  - `"weekly limit"` / `"Opus limit"` / `"Sonnet limit"` / `"Fable limit"` / `"usage credit limit"`
  - `"This service is disabled for your org"`
  - `"monthly spend limit"` / `"org's monthly spend limit"` / `"org's monthly usage limit"`
  - API/telemetry error codes: `usage_limit_reached`, `rate_limit`

---

### 2.2 Codex CLI (`0.154.0`)

Extracted from `codex.exe` binary strings:

- **Plan / usage-limit messages**:
  - `"You've hit your usage limit."`
  - `"You've hit your usage limit for <model>. Switch to another model now"`
  - `"You've hit your usage limit. Upgrade to Plus to continue using Codex (https://chatgpt.com/explore/plus)"`
  - `"You've hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/codex/settings/usage to purchase more credits"`
  - `"You've hit your usage limit. Visit https://chatgpt.com/codex/settings/usage to purchase more credits"`
  - `"You've hit your usage limit. To get more access now, send a request to your admin"`
  - `"Usage limit reached. You've reached your usage limit. Increase your limits to continue using codex."`
- **Workspace / credits / spend-cap messages**:
  - `"Your workspace is out of credits. Add credits to continue."`
  - `"Your workspace is out of credits. Ask your workspace owner to refill in order to continue."`
  - `"Your workspace is out of credits. Ask your workspace owner to add more."`
  - `"You're out of credits. Your workspace is out of credits. Add credits to continue using Codex."`
  - `"You've reached your workspace credit limit"`
  - `"You hit your spend cap set in your workspace. Increase your spend cap to continue."`
  - `"Ask an owner to increase your spend cap to continue."`
  - `"Request a limit increase from your owner to continue using codex."`
- **Internal/JSON-RPC error codes (`CodexErrorInfo` / `UsageLimitReached`)**:
  - `usage_limit_reached`, `quota_exceeded`, `usage_not_included`, `rate_limit`
  - `workspace_owner_usage_limit_reached`, `workspace_member_usage_limit_reached`, `workspace_member_credits_depleted`

---

### 2.3 Antigravity (`agy` `1.5.22`)

#### Quota / error strings in `agy.exe`
- User-facing / step error strings:
  - `"You have exhausted your quota on this model."`
  - `"Your organization's prepaid balance is insufficient. Contact your administrator to add funds."`
  - `"Usage limit reached"`
  - `"Quota exhausted"`
  - `"rate limited"`
  - `"MODEL_CAPACITY_EXHAUSTED"` (`503` transient capacity) / `"RESOURCE_EXHAUSTED"` (`429` gRPC/HTTP status) / `"QUOTA_EXHAUSTED"` / `"GEMINI_ENTERPRISE_USER_QUOTA_EXHAUSTED"` / `"STOP_REASON_QUOTA_EXHAUSTED"`
- Builtin `swarm_board` monitor regex in `agy.exe`:
  ```js
  const QUOTA_RE = /RESOURCE_EXHAUSTED|quota|\b429\b|exhausted your capacity|rate.?limit/i;
  ```

#### `agy usage --help` output
```text
Usage: agy.exe usage [flags]

Show account quota usage

Flags:
  -h               Show help
  --help           Show help
  --json           Shorthand for --output-format json
  --output-format  Output format (text, json, stream-json)
```

#### `agy usage` (plain text) output format
Tab-separated rows (`<group>\t<bucket_name>\t<percent>%\t<RFC3339 reset_time>`):
```text
Gemini Models	Weekly Limit Remaining	99%	2026-12-09T14:27:35Z
Gemini Models	Five Hour Limit Remaining	96%	2026-12-02T19:27:35Z
Claude and GPT models	Weekly Limit Remaining	80%	2026-12-07T05:46:03Z
Claude and GPT models	Five Hour Limit Remaining	100%	1970-01-01T00:00:00Z
```

#### `agy usage --json` output format
Single JSON object on stdout:
```json
{
  "conversation_id": "",
  "status": "SUCCESS",
  "response": "Gemini Models\tWeekly Limit Remaining\t100%\t...\n...",
  "duration_seconds": 0,
  "num_turns": 0,
  "usage": {
    "input_tokens": 0,
    "output_tokens": 0,
    "thinking_tokens": 0,
    "cache_read_tokens": 0,
    "total_tokens": 0
  },
  "command": {
    "name": "usage",
    "data": {
      "description": "Within each group, models share a weekly limit and a 5-hour limit...",
      "groups": [
        {
          "name": "Gemini Models",
          "description": "Models within this group: ...",
          "buckets": [
            {
              "id": "gemini-weekly",
              "name": "Weekly Limit Remaining",
              "description": "You have used some of your weekly limit, it will fully refresh in 6 days, 23 hours.",
              "window": "weekly",
              "remaining_fraction": 0.9960106611251831,
              "reset_time": "2026-12-09T14:27:35Z"
            },
            {
              "id": "gemini-5h",
              "name": "Five Hour Limit Remaining",
              "description": "You have used some of your 5-hour limit, it will fully refresh in 4 hours, 21 minutes.",
              "window": "5h",
              "remaining_fraction": 0.9840425848960876,
              "reset_time": "2026-12-02T19:27:35Z"
            }
          ]
        },
        {
          "name": "Claude and GPT models",
          "description": "Models within this group: ...",
          "buckets": [
            {
              "id": "3p-weekly",
              "name": "Weekly Limit Remaining",
              "description": "...",
              "window": "weekly",
              "remaining_fraction": 0.798417329788208,
              "reset_time": "2026-12-07T05:46:03Z"
            },
            {
              "id": "3p-5h",
              "name": "Five Hour Limit Remaining",
              "window": "5h",
              "remaining_fraction": 1,
              "reset_time": "1970-01-01T00:00:00Z"
            }
          ]
        }
      ]
    }
  }
}
```
Note: `remaining_fraction` is `0.0..=1.0`, `window` is `"weekly"` or `"5h"`, and unused buckets have `reset_time: "1970-01-01T00:00:00Z"` with `description` omitted.

---

### 2.4 Hermes Agent (`v0.20.0`)

Extracted directly from `hermes-agent\agent\conversation_loop.py`, `agent\error_classifier.py`, `hermes_cli\auth.py`, `gateway\run.py`, and `run_agent.py`:

- **Billing / credit / subscription exhaustion (`conversation_loop.py`)**:
  - `"Billing or credits exhausted: <summary>"` / `"❌ Billing or credits exhausted — <summary>"`
  - `"⚠️ Billing or credits exhausted — switching to fallback provider..."`
  - Anthropic subscription: `"<provider> reported that your Claude subscription usage is exhausted for <model> (included quota + extra-usage credits)."`
  - Generic provider: `"<provider> reported that billing, credits, or account entitlement is exhausted for <model>."`
  - Nous Portal (`nous_account.py`): `"Your Nous Portal credits are exhausted..."`
  - Auth helper (`hermes_cli\auth.py`): `"Subscription credits are exhausted. Top up/renew credits, then retry."`
- **Rate limit / Codex pool quota (`conversation_loop.py`, `hermes_cli\auth.py`, `gateway\run.py`, `run_agent.py`)**:
  - `"❌ Rate limited after <N> retries — <summary>"`
  - `"⚠️ Rate limited — switching to fallback provider..."`
  - `"⏱️ Rate limited. Waiting <T>s (attempt <k>/<N>)..."`
  - `"Codex provider quota exhausted (429); retry after <N>s."`
  - `"Codex provider quota exhausted (429). Credentials are still valid; retry after the usage limit resets."`
  - `"credential pool: no available entries (all exhausted or empty)"`
  - `"Your API balance or quota is exhausted. Check your provider dashboard."`
  - `"Your plan's usage limit has been reached. It resets in ~<N>h."` / `"Your plan's usage limit has been reached. Please wait until it resets."`
  - `"all API retries were exhausted before a response was produced (provider errors / rate limits)."`
- **Upstream patterns Hermes's own classifier (`agent/error_classifier.py`) matches**:
  - Billing: `"insufficient credits"`, `"insufficient_quota"`, `"insufficient balance"`, `"credit balance"`, `"credits exhausted"`, `"credits have been exhausted"`, `"no usable credits"`, `"top up your credits"`, `"payment required"`, `"billing hard limit"`, `"exceeded your current quota"`, `"out of extra usage"`, `"balance_depleted"`, `"not available on the free tier"`, `"personal-team-blocked:spending-limit"`
  - Rate limit / quota: `"rate limit"`, `"rate_limit"`, `"too many requests"`, `"throttled"`, `"resource_exhausted"`, `"servicequotaexceededexception"`, `"usage limit"`, `"limit exceeded"`, `"key limit exceeded"`, `"usage limit reached"`, `"usage limit has been reached"`

---

### 2.5 OpenCode (`1.18.30`)

Extracted from `opencode.exe` bundled error formatters:

- **OpenCode Go / Free tier (`FreeUsageLimitError` / `GoUsageLimitError`)**:
  - `"Free limit reached"` / `"Subscribe to OpenCode Go for reliable access to the best open-source models for $10/month."`
  - `"Go limit reached"`
  - `"Usage limit reached. It will reset in <duration>. To continue using this model now, enable usage from your available balance"` (or `"<limitName> usage limit reached. It will reset in <duration>..."`)
- **OpenAI / Anthropic / Gateway provider errors surfaced by OpenCode**:
  - `"Quota exceeded. Check your plan and billing details."` (from `case "insufficient_quota"`)
  - `"Rate limit exceeded"` (`GatewayRateLimitError` / `rate_limit_exceeded` / `RateLimitError` on HTTP `429`)
  - `"Provider is overloaded"` (separate from per-account quota)

---

## 3. Recommendations for Phase 6 (`crew/accounts.rs`)

1. **PTY Limit-Detection Phrases (Step 6.1)**:
   Match case-insensitively on the newly arrived PTY output chunk (after stripping ANSI escapes or scanning ASCII lowercase window), **avoiding** generic `"overloaded"`, `"Usage:"`, or `"context window"` to prevent false positives:
   - **Shared**: `"usage limit reached"`, `"usage limit has been reached"`, `"you've hit your usage limit"`, `"you've hit your limit"`, `"you've reached your"`, `"quota exceeded"`, `"insufficient_quota"`, `"exceeded your current quota"`, `"credit balance"`, `"credits exhausted"`, `"credits have been exhausted"`, `"out of credits"`, `"out of usage credits"`, `"out of extra usage"`, `"billing hard limit"`
   - **Claude**: `"your org is out of usage"`, `"your seat type doesn't include"`, `"your group's usage limit is set to $0"`, `"requires usage credits."`, `"hit your monthly spend limit"`, `"hit your channel's monthly spend limit"`
   - **Codex**: `"your workspace is out of credits"`, `"workspace credit limit"`, `"you hit your spend cap"`, `"usage_limit_reached"`, `"workspace_owner_usage_limit_reached"`, `"workspace_member_credits_depleted"`
   - **Agy**: `"you have exhausted your quota"`, `"prepaid balance is insufficient"`, `"quota exhausted"`, `"exhausted your capacity"`, `"resource_exhausted"`, `"gemini_enterprise_user_quota_exhausted"` (do **not** trigger account-switch on transient `MODEL_CAPACITY_EXHAUSTED` since `agy` retries it automatically)
   - **Hermes**: `"billing or credits exhausted"`, `"rate limited after"`, `"codex provider quota exhausted"`, `"your plan's usage limit has been reached"`, `"all available entries (all exhausted"`
   - **OpenCode**: `"free limit reached"`, `"go limit reached"`, `"enable usage from your available balance"`, `"freeusagelimiterror"`, `"gousagelimiterror"`
2. **Transfer Plan Updates (Steps 6.2–6.3)**:
   - **Claude**: Exact file copy of `<uuid>.jsonl` + `<uuid>/` sibling dir (unchanged).
   - **Codex**: Can be upgraded from `~ carry-over` to **✓ exact** by copying only `sessions/.../rollout-*-<uuid>.jsonl` (or `.jsonl.zst` / `archived_sessions/`) and resuming with `codex resume <uuid>`.
   - **OpenCode**: Can be upgraded from `~ carry-over` to **✓ exact** via `opencode export <id>` → `opencode import <file>` in target profile + `cwd`, then `opencode -s <id>`.
   - **Agy**: Store (`conversations/<uuid>.db` + `brain/<uuid>/`) is portable, **but** OAuth tokens live in Windows Credential Manager rather than `%USERPROFILE%`. Keep Agy as `~ carry-over` unless Aqro also manages `agy`'s keyring entry per profile (or restricts exact switch to API-key/ADC profiles).
   - **Hermes**: Keep native credential-pool UX (`hermes auth add` / `hermes auth list`).
