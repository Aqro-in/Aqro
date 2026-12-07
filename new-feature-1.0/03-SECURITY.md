# 03 — Security (threat model + mandatory controls)

Each control has an ID. Steps in `04-IMPLEMENTATION-PLAN.md` reference these IDs; a step isn't done until its IDs have a test.

## Assets
Your source code, your agents' credentials (Claude/Codex/Google/Nous logins, API keys in Credential Manager), the ability to run commands through agent panes, and the brain (may contain project secrets by accident).

## Threats → controls

### T1. Another local program or a web page talks to the hub
- **S1** Transport is a Windows **named pipe**, never TCP. Name `\\.\pipe\aqro-hub-<128-bit random hex>`, regenerated each launch.
- **S2** Pipe created with a security descriptor granting access **only to the current user SID** (and SYSTEM). `PIPE_REJECT_REMOTE_CLIENTS` set. On Unix: socket in `~/.aqro/run/` with dir 0700, socket 0600.
- **S3** First frame must be `hello` with a valid token within 2 s or the connection is dropped. Tokens: 32 bytes from OS RNG, hex-encoded, **compared in constant time**, one per pane spawn, revoked when the pane exits or is closed.
- **S4** Max 32 concurrent connections, max frame 64 KiB, max 50 calls/s per connection; violations close the connection and write an audit event.

### T2. An agent impersonates another agent or the user
- **S5** Identity = token → pane mapping held by the hub. Message `author_*` fields are filled by the hub, never from tool args. Agents can't post as `author_kind=user` or `system`.
- **S6** Token travels only in the agent's process env (not in argv, not in the MCP config file — argv is visible to every process via the process list).

### T3. Prompt-injection relay (agent A reads a poisoned web page/repo file, then tells agent B to do something dangerous)
- **S7** Pushed messages are wrapped with explicit provenance (`[crew · from <name> (<handle>, <agent>) · msg #n]`) and the MCP instructions tell agents that crew messages are teammate requests, not user authorization.
- **S8** Every push goes through the existing `policy.rs` classifier **on the message text**. `High`/`Critical` (e.g. contains `rm -rf`, `git push --force`, `curl … | sh`, credential paths, `Remove-Item -Recurse`) → not auto-delivered; shown to the user with [Deliver anyway] / [Drop].
- **S9** If the **target** pane runs with an auto-approve flag (`--dangerously-skip-permissions`, `--yolo`, `--mode auto`, Codex `--full-auto`/bypass, Unrestricted policy), agent-originated pushes to it **always** require user approval.
- **S10** Never inject into a pane in `NeedsYou` state (typing text into an approval prompt could approve a tool call).
- **S11** Loop guard: chain depth ≥ 4 stops auto-delivery; per-agent rate limit; global push budget (see `02` §6).

### T4. Path traversal / arbitrary file write via brain tools
- **S12** `brain_*` paths: relative only; components must match `[A-Za-z0-9 _.-]+`; no `..`, no leading `.`, no drive letters, no `:` (blocks NTFS ADS), no reserved Windows names (reuse `is_reserved_windows_name`), extension must be `.md`, depth ≤ 4, length ≤ 200.
- **S13** After joining, canonicalize the parent and verify it is inside the canonical brain root; refuse if any component is a symlink/junction (`symlink_metadata`).
- **S14** `brain_write` can only `create` (fails if exists) or `append`. No delete/overwrite tools. Sizes: write ≤32 KiB, file cap 2 MiB, vault cap 200 MiB.

### T5. Secrets leaking into chat, brain, or logs
- **S15** Redact before persisting or pushing: reuse `profiles::is_secret_env_key` logic + regexes for `sk-ant-…`, `sk-…`, `ghp_…`, `github_pat_…`, `AKIA[0-9A-Z]{16}`, `xox[abposr]-…`, `AIza…`, PEM private-key blocks, `Bearer <long>`. Replace with `‹redacted:kind›`.
- **S16** Never log tokens; `Debug` impls for token-bearing structs print `‹token›`.
- **S17** Daily chat export to the brain uses the already-redacted text.

### T6. Account switch copies the wrong thing
- **S18** Session IDs validated (UUID for Claude; `[A-Za-z0-9._-]{1,128}` otherwise) **before** building any path.
- **S19** Copy only the transcript file (and its sibling `<uuid>/` dir for Claude), never `.credentials.json`, `auth.json`, `settings*.json`, keychain items, or anything outside `projects/`. Don't follow symlinks. Size cap 200 MB.
- **S20** Destination root must be the target profile's `storage_path`, which `profiles.rs` already forces under `~/.aqro/profiles`.
- **S21** The same native session can't be live in two panes (registry lock) — prevents two accounts writing one transcript.
- **S22** Every transfer is audit-logged (src profile alias, dst alias, agent, session id hash — not content).

### T7. MCP config / bridge binary hijack
- **S23** Bridge path is the absolute path next to `Aqro.exe` (resolved from `std::env::current_exe()`), never looked up on PATH. Verify it exists and is a file at startup.
- **S24** Per-pane MCP config files go in `~/.aqro/run/` (created 0700/user-only ACL), contain no secrets, and are deleted on pane exit and on app start (stale cleanup).

### T8. Chat UI abuse
- **S25** Chat renders text only: no HTML, no remote images, no auto-opening links. Links go through the existing `link_detector` and require a click; `file:`/`javascript:`/custom schemes are not clickable.
- **S26** Slash commands are parsed by a strict grammar into an enum; nothing from chat text is ever passed to a shell. Agent names/handles validated: name `[\p{L}\p{N} _.-]{1,32}`, handle `@[a-z0-9][a-z0-9_-]{0,23}`; `@you`, `@all`, `@user`, `@system`, `@aqro` reserved.

### T9. Denial of service / resource exhaustion
- **S27** All queues bounded (hub→UI channel 4,096; pending deliveries 256; DB batch 10k). On overflow: drop oldest *system* messages first, never user messages, and show a warning.

## Security test list (must exist by the end)

| Test | Covers |
|---|---|
| `hub_rejects_bad_token_constant_time` (unit) + wrong-token connection closes | S3 |
| `hub_rejects_no_hello_within_2s` | S3 |
| `hub_caps_frame_size_and_connections` | S4 |
| `crew_post_author_comes_from_token_not_args` | S5 |
| `token_not_in_argv_or_mcp_config_file` | S6 |
| `policy_blocks_dangerous_agent_push` | S8 |
| `push_to_autoapprove_target_requires_user` | S9 |
| `never_inject_into_needs_you` | S10 |
| `chain_depth_blocks_at_4_and_continue_resets` | S11 |
| `brain_path_fuzz` (`..`, `C:\`, `\\?\`, `a/../../b.md`, `con.md`, `x.md:stream`, junction, unicode dots) | S12–S13 |
| `brain_write_cannot_overwrite_or_delete` | S14 |
| `redaction_patterns` (table test, each kind) | S15 |
| `claude_transfer_copies_only_transcript` + rejects non-UUID ids | S18–S20 |
| `same_native_session_not_live_twice` | S21 |
| `slash_command_parser_fuzz` (no panics, unknown → Help) | S26 |

Also run `cargo audit` (install with `cargo install cargo-audit`) once the new deps are in.
