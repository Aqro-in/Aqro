# 06 — Manual QA checklist (run on a release build)

## Identity (F1)
- [ ] New Claude pane auto-named "Claude 1" / `@claude-1`; second one gets `@claude-2`.
- [ ] Double-click header → rename to "Builder" → handle becomes `@builder`; sidebar, spotlight, board cards update.
- [ ] Try `@all`, `@you`, `@system` as handles → refused with a message.
- [ ] Restart Aqro → names, handles, colors intact.
- [ ] Inside the Claude pane, `/resume` picker shows "Builder".

## Exact resume (F2)
- [ ] Two Claude panes in the **same repo**, different conversations. Close Aqro. Reopen → Welcome-back dialog lists both with ✓ exact.
- [ ] Resume all → each pane shows its own previous conversation (not the same one twice).
- [ ] Agy/Hermes/Codex/OpenCode panes show ✓ or ~ honestly, matching the spike results.
- [ ] 8 dormant panes → Resume all → they start one by one; UI never freezes.
- [ ] Setting = Never → no dialog, panes dormant, manual Wake still works.
- [ ] Try waking a pane whose session is already live elsewhere → refused with a clear toast.

## Hub & bridge (F3)
- [ ] In a Claude pane: `/mcp` shows `aqro` connected; ask it to call `crew_whoami` → returns "Builder".
- [ ] Same in agy, codex, hermes, opencode (where spike 0.3 said possible); others show 📵 in the roster.
- [ ] `Get-Process` command lines don't contain the hub token. `~/.aqro/run/*.json` has no token.
- [ ] Close a pane → its bridge process exits; its token no longer works.

## Crew chat (F4)
- [ ] `Alt+I` opens the dock on the right; scratchpad (`Alt+C`) and git (`Alt+G`) still work alongside.
- [ ] Roster shows every pane across all workspaces with state dots; clicking focuses the pane.
- [ ] `@builder add a hello() fn` → typed into Builder's terminal only after it is idle; chip goes queued → delivered.
- [ ] While Builder shows an approval prompt (Needs You), a message to it is **held**, not typed.
- [ ] Ask Architect (agy) to "ask @builder to write tests and wait for its answer" → Builder receives `[crew · from Architect …]`, replies via `crew_post`, Architect sees it.
- [ ] Provoke a ping-pong → stops at depth 4 with a [Continue ▶] button.
- [ ] Agent posts something containing `rm -rf /` aimed at another agent → held for approval.
- [ ] Paste a fake `sk-ant-…` key in chat → stored/shown as `‹redacted›`.
- [ ] Typing in the composer never sends keys to the focused terminal.
- [ ] Debug-generate 5,000 messages → scrolling stays smooth, frame stats p95 < 8 ms.
- [ ] `/spawn claude as Reviewer`, `/rename`, `/resume`, `/mute`, `/stop`, `/note`, `/pin`, `/brain` all work; `/foo` shows help and does nothing.

## Shared brain (F5)
- [ ] First use creates `~/.aqro/brains/<project>-xxxx/` with README, context/project.md, inbox.md (not inside OneDrive).
- [ ] Claude writes a decision via `brain_write`; Agy finds it with `brain_search` within 5 s.
- [ ] "Open in Obsidian" opens the vault; edit a note in Obsidian → searchable in Aqro within a few seconds.
- [ ] Ask an agent to `brain_write` to `../../evil.md`, `C:\x.md`, `notes/con.md`, `a.md:stream` → all refused.
- [ ] `brain_write` create on an existing file → refused; append works.

## Account switch (F6)
- [ ] Two Claude profiles (work, personal). Have a conversation on work. Pane menu → Switch account → personal → same conversation continues (it remembers what you said).
- [ ] Personal profile folder now has the transcript but **no** work credentials.
- [ ] Simulate a limit message (debug command that injects the phrase) → banner + Crew system message with account buttons.
- [ ] Codex/Agy switch → labelled "~ carry-over"; the new session receives the handoff brief.
- [ ] Audit log (`Alt+A`) shows each switch.

## Regression
- [ ] All three existing modes (Code/Board/Thread), Kanban dispatch, handoff, broadcast, git drawer, diff studio, themes still work.
- [ ] `cargo test` — all old qa_* tests pass.
