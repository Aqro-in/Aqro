# 05 — Antigravity prompts (copy-paste, one per step)

## Setup (once)

```powershell
cd C:\Users\nambu\OneDrive\Desktop\Projects\AqroCLi\Aqro
git status                     # commit or stash anything pending first
git checkout -b feat/crew-1.0
agy --mode plan --effort high
```

Use `--mode plan` for spikes and the first look at each phase, then let it edit (accept-edits) for the build steps. Start a **fresh agy conversation per phase** so its context stays small; it re-reads the plan files each time.

## The standing preamble (paste at the top of EVERY prompt)

```
You are working in the Rust project at C:\Users\nambu\OneDrive\Desktop\Projects\AqroCLi\Aqro
(egui 0.31 + portable-pty, Windows GNU toolchain). The plan lives in new-feature-1.0/.
Read new-feature-1.0/README.md, 02-ARCHITECTURE.md, 03-SECURITY.md and the step below in
04-IMPLEMENTATION-PLAN.md before changing anything.

Hard rules:
1. Do ONLY the step named below. Do not start the next step.
2. No async runtime (no tokio in Aqro's own code). std threads + channels, like the existing code.
3. Nothing blocking on the UI thread (no fs, sqlite, process spawn, pipe I/O inside update()).
4. Don't reformat or refactor code you aren't changing. New UI goes in new files under src/ui/.
5. New persisted fields use #[serde(default)]; old ~/.aqro/session_state.json must still load.
6. Implement every security control ID the step lists and write its test.
7. Finish with: cargo build --release, cargo test, cargo clippy --all-targets -- -D warnings.
   All must pass, including the existing qa_* test files. Paste the summary lines.
8. Then show me `git diff --stat` and a 5-line summary, and STOP for my review. Don't commit.
```

## Step prompts

**0.1**
```
<preamble>
Step 0.1 — Crate layout + deps. Decide lib+bins vs #[path] include for sharing src/crew/protocol.rs
with src/bin/aqro-bridge.rs, explain the choice in 3 lines, then implement it. Create the empty
modules listed in 02-ARCHITECTURE.md §2 with //! doc comments only.
```

**0.2 / 0.3 / 0.4 (spikes — plan mode, no production code)**
```
<preamble>
Step 0.2 SPIKE. Do not modify src/. Use only throwaway profiles under %TEMP% (set HOME/USERPROFILE/
APPDATA/LOCALAPPDATA to a temp dir) so my real accounts and history are never touched or read.
For codex, agy, hermes, opencode: find a reliable way to learn the conversation ID of a session we
just launched (flags, list --json diff, read-only store inspection). Write findings to
new-feature-1.0/spikes/native-session-ids.md as a table: agent | method | exact command | output
sample (redacted) | ambiguity cases | verdict.
```
(Change the step number/topic for 0.3 → `spikes/mcp-injection.md`, 0.4 → `spikes/thread-portability.md`. For 0.3, the spike may create a tiny echo MCP server in `new-feature-1.0/spikes/`.)

**1.1**
```
<preamble>
Step 1.1 — Identity model in src/crew/identity.rs (+ PaneState.color_idx). Security: S26.
Include table tests for validation, uniqueness across workspaces, reserved handles.
```

**1.2**
```
<preamble>
Step 1.2 — Rename UI (src/ui/rename_popup.rs), launcher Name field, name shown everywhere listed,
Claude panes get --name "<Display Name>" when spawned fresh. Show me screenshots-in-words of where
each entry point is (file:line).
```

**2.1**
```
<preamble>
Step 2.1 — NativeSessionRef + Claude pinning with --session-id/--resume. Don't inject --session-id
if the user's args already contain --resume/-r/--continue/-c/--session-id. Add the fixture test that
an old-format session_state.json still loads.
```

**2.2**
```
<preamble>
Step 2.2 — Discovery for the agents that spikes/native-session-ids.md marked reliable. Background
threads only. Security: S18.
```

**2.3**
```
<preamble>
Step 2.3 — startup_resume setting, Welcome-back dialog (src/ui/resume_dialog.rs), staggered wake
queue (1 pane / 250 ms), same-session-live-twice guard. Security: S21.
```

**3.1 → 3.4** (one prompt each)
```
<preamble>
Step 3.X — <title from plan>. Security: <IDs from the plan step>. For 3.2 use interprocess 2's
sync API; set the pipe security descriptor to current-user-only and reject remote clients; if
interprocess can't set the descriptor, use windows-sys CreateNamedPipeW directly behind a small
module and tell me why.
```

**4.1 → 4.4, 5.1 → 5.4, 6.1 → 6.4, 7** — same pattern: `<preamble>` + `Step X.Y — <title>. Security: <IDs>.`

## Review loop (you, after each step)

1. Read the diff summary. Skim anything in `app.rs` — it should be small.
2. `cargo run --release` and try the step's **Accept** line from `04`.
3. If good: `git add -A && git commit -m "crew(step X.Y): …"`.
4. If not: reply to agy with the exact failure, e.g. *"Rename popup opens but Enter doesn't save; also handle didn't update in the sidebar."* Don't let it move on.

## When to pull Claude back in

Use Claude here for the review-heavy, security-sensitive moments:
- After **3.2** (hub auth/ACL): ask Claude for `/code-review` on the diff.
- After **4.1** (routing + policy + loop guards).
- After **6.2** (file copying between profiles).
- Final: `/security-review` on the whole branch before you sign the release.
