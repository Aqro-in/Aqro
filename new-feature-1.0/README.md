# Aqro — New Feature 1.0 ("Crew")

Plan pack for the next Aqro release. Written 2026-12-02 against the code in `src/` (v3.2, ~46k LOC Rust, egui 0.31 + portable-pty).
It's meant to be executed by **Antigravity (`agy`)** step by step, with you reviewing between steps.

## What we're building (6 features)

| # | Feature | One-liner | Depends on |
|---|---------|-----------|------------|
| F1 | **Agent Identity** | Every pane gets a human name + unique `@handle` + color (e.g. "Builder" / `@builder`). Rename anytime. | — |
| F2 | **Exact Resume** | Each pane remembers its *own* native conversation ID. Reopen Aqro → "Welcome back" dialog → Resume all / pick / fresh. | F1 |
| F3 | **Aqro Hub** | Local, token-authenticated named-pipe hub + a tiny `aqro-bridge` MCP server that every agent gets automatically. | F1 |
| F4 | **Crew Chat** | Right-side chat dock: one shared room where you, Claude, AGY, Hermes, Codex… all talk. `@mentions` route to agents; agents reply via MCP. Slash-commands for control. Roster shows every session. | F3 |
| F5 | **Shared Brain** | Local, Obsidian-compatible markdown vault per project + SQLite FTS index. All agents read/write it through MCP. Openable in Obsidian. | F3 |
| F6 | **Switch Account, Keep Thread** | Usage limit hit on one account → one click → same conversation continues on another account you own. | F2 |

## Files in this folder (read in order)

1. `01-RESEARCH.md` — field findings: what already exists in Aqro, verified CLI flags on this machine, prior art, the key decisions.
2. `02-ARCHITECTURE.md` — components, data model, hub protocol, MCP tools, threading, no-lag rules.
3. `03-SECURITY.md` — threat model + mandatory mitigations + security test list.
4. `04-IMPLEMENTATION-PLAN.md` — phased, step-by-step build plan with files to touch, acceptance criteria and tests per step.
5. `05-ANTIGRAVITY-PROMPTS.md` — copy-paste prompts for `agy`, one per step, plus the review loop.
6. `06-QA-CHECKLIST.md` — manual test script for the finished feature.

## How to run this with Antigravity

```powershell
cd C:\Users\nambu\OneDrive\Desktop\Projects\AqroCLi\Aqro
git checkout -b feat/crew-1.0
agy --mode plan       # first prompt: "Read new-feature-1.0/ fully, then do Step 0 only."
```

Rules that keep agy on rails (they're also baked into every prompt in `05`):

- **One step per prompt.** Each step ends with `cargo build`, `cargo test`, `cargo clippy -- -D warnings` green and a commit.
- **Never touch unrelated code.** The app already has 3 big QA test files; they must stay green.
- **Spikes before features.** Steps marked SPIKE produce a short findings note in `new-feature-1.0/spikes/`, no production code.
- **Security checklist in `03` is not optional.** Every step lists which items it must satisfy.

## Order of work (≈ 6 phases)

```
Phase 0  Groundwork + spikes            (deps, module skeletons, CLI session-ID spikes)
Phase 1  F1 Identity                    (small, ships value immediately)
Phase 2  F2 Exact Resume                (fixes a real bug: 2 Claude panes in one repo resume the same chat)
Phase 3  F3 Hub + bridge                (the plumbing; no UI yet, tested headless)
Phase 4  F4 Crew Chat                   (the dock, routing, loop guards)
Phase 5  F5 Shared Brain                (vault + FTS + MCP tools + Obsidian button)
Phase 6  F6 Account switch              (limit detection + Claude exact transfer + carry-over for others)
```

Phases 1–2 are independent of the hub, so you get visible wins before the big plumbing lands.
