// Architecture choice (Step 0.1): Keep `src/main.rs` as `[[bin]] name = "Aqro"` and add
// `[[bin]] name = "aqro-bridge"` sharing `src/crew/protocol.rs` via `#[path = "../crew/protocol.rs"]`.
// This avoids moving all modules to `lib.rs`, keeps `qa_*` tests untouched, and keeps `aqro-bridge` tiny.
//! Crew orchestration subsystem: agent identity, exact resume, local hub, chat room, brain, and accounts.

pub mod accounts;
pub mod brain;
pub mod commands;
pub mod db;
pub mod hub;
pub mod identity;
pub mod native_session;
pub mod protocol;
pub mod room;
