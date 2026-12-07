//! Attention monitor: watches live agent sessions on a light background thread and turns
//! state transitions (`Working -> Needs You`, `Working -> Done`, crashes) into attention events.
//!
//! The monitor deliberately runs *off* the UI thread so notifications still fire while the main
//! window is minimized (eframe stops calling `update` for minimized windows on Windows).
//! It samples each session's lock-free atomics 4x per second; transcript text is only read
//! when an event actually fires.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::managers::pty::TerminalSession;
use crate::types::{AgentActivityState, AgentType};

use super::{chime, toast};

/// How often the watcher thread samples session state.
pub const TICK: Duration = Duration::from_millis(250);
/// Max events kept for the floating bubble.
const MAX_EVENTS: usize = 6;

const NEEDS_DEBOUNCE: Duration = Duration::from_millis(600);
const QUIET_DEBOUNCE: Duration = Duration::from_millis(1500);
const WORK_DEBOUNCE: Duration = Duration::from_millis(400);
/// A turn must have produced output for at least this long before "finished" is worth a ping.
const MIN_WORK_FOR_DONE: Duration = Duration::from_secs(4);
const COOLDOWN_NEEDS: Duration = Duration::from_secs(8);
const COOLDOWN_DONE: Duration = Duration::from_secs(12);
const COOLDOWN_CRASH: Duration = Duration::from_secs(5);
/// Minimum gap between two chimes, so a burst of events doesn't machine-gun sounds.
const SOUND_GAP: Duration = Duration::from_millis(1500);

pub fn bubble_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("aqro_attention_bubble")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttentionKind {
    NeedsInput,
    Finished,
    Crashed(u32),
}

impl AttentionKind {
    pub fn priority(self) -> u8 {
        match self {
            AttentionKind::NeedsInput => 3,
            AttentionKind::Crashed(_) => 2,
            AttentionKind::Finished => 1,
        }
    }

    fn slot(self) -> usize {
        match self {
            AttentionKind::NeedsInput => 0,
            AttentionKind::Finished => 1,
            AttentionKind::Crashed(_) => 2,
        }
    }

    fn cooldown(self) -> Duration {
        match self {
            AttentionKind::NeedsInput => COOLDOWN_NEEDS,
            AttentionKind::Finished => COOLDOWN_DONE,
            AttentionKind::Crashed(_) => COOLDOWN_CRASH,
        }
    }

    pub fn headline(self, name: &str) -> String {
        match self {
            AttentionKind::NeedsInput => format!("{name} needs your input"),
            AttentionKind::Finished => format!("{name} finished"),
            AttentionKind::Crashed(code) => format!("{name} exited (code {code})"),
        }
    }

    pub fn chime(self) -> chime::Chime {
        match self {
            AttentionKind::NeedsInput => chime::Chime::NeedsInput,
            AttentionKind::Finished => chime::Chime::Finished,
            AttentionKind::Crashed(_) => chime::Chime::Crashed,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AttentionEvent {
    pub seq: u64,
    pub kind: AttentionKind,
    pub ws_id: String,
    pub pane_id: String,
    pub name: String,
    #[allow(dead_code)] // kept for future per-agent icons in toasts
    pub agent: AgentType,
    pub folder: String,
    pub detail: String,
    pub at: Instant,
}

impl AttentionEvent {
    pub fn target(&self) -> Option<(String, String)> {
        if self.ws_id.is_empty() || self.pane_id.is_empty() {
            None
        } else {
            Some((self.ws_id.clone(), self.pane_id.clone()))
        }
    }
}

/// A live pane the monitor should watch. Holds a `Weak` so closing a pane frees its session immediately.
#[derive(Clone)]
pub struct WatchTarget {
    pub session: Weak<TerminalSession>,
    pub session_id: String,
    pub ws_id: String,
    pub pane_id: String,
    pub name: String,
    pub agent: AgentType,
    pub is_fallback_shell: bool,
    pub folder: String,
}

impl WatchTarget {
    /// Real coding agents get "finished" / "crashed" pings. Plain shells only get "needs input"
    /// (their y/n prompts are real blockers, but every finished `ls` is not news).
    fn is_coding_agent(&self) -> bool {
        self.agent != AgentType::Custom && !self.is_fallback_shell
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotifyConfig {
    pub desktop: bool,
    pub sound: bool,
    pub bubble: bool,
    pub on_done: bool,
    pub reduced_motion: bool,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            desktop: true,
            sound: true,
            bubble: true,
            on_done: true,
            reduced_motion: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeedsEntry {
    pub ws_id: String,
    pub pane_id: String,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveSummary {
    /// Live coding-agent sessions (plain shells excluded).
    pub agents: usize,
    pub working: usize,
    pub needs: Vec<NeedsEntry>,
}

pub struct AttentionShared {
    pub targets: Vec<WatchTarget>,
    pub app_active: bool,
    pub cfg: NotifyConfig,
    pub live: LiveSummary,
    pub events: VecDeque<AttentionEvent>,
    pub next_seq: u64,
    pub pending_jump: Option<(String, String)>,
    pub root_hwnd: isize,
    /// Latest bubble center (logical points, screen space) after the user dragged it.
    pub bubble_center: Option<[f32; 2]>,
    pub bubble_center_dirty: bool,
    /// Force the bubble visible (e.g. "Send test notification" from Settings) until this instant.
    pub preview_until: Option<Instant>,
    pub test_requested: bool,
}

impl AttentionShared {
    pub fn new(cfg: NotifyConfig, bubble_center: Option<[f32; 2]>) -> Self {
        Self {
            targets: Vec::new(),
            app_active: true,
            cfg,
            live: LiveSummary::default(),
            events: VecDeque::with_capacity(MAX_EVENTS),
            next_seq: 1,
            pending_jump: None,
            root_hwnd: 0,
            bubble_center,
            bubble_center_dirty: false,
            preview_until: None,
            test_requested: false,
        }
    }

    pub fn push_event(&mut self, mut ev: AttentionEvent) -> AttentionEvent {
        ev.seq = self.next_seq;
        self.next_seq += 1;
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(ev.clone());
        ev
    }

    pub fn latest_seq(&self) -> u64 {
        self.next_seq.saturating_sub(1)
    }
}

// ---------------------------------------------------------------------------------------------
// Pure, unit-testable transition tracker
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obs {
    Working,
    NeedsYou,
    Quiet,
    Exited(u32),
}

impl From<AgentActivityState> for Obs {
    fn from(s: AgentActivityState) -> Self {
        match s {
            AgentActivityState::Working => Obs::Working,
            AgentActivityState::NeedsYou => Obs::NeedsYou,
            AgentActivityState::Done | AgentActivityState::Idle => Obs::Quiet,
            AgentActivityState::Exited(c) => Obs::Exited(c),
        }
    }
}

/// Debounced per-session state machine. Raw PTY telemetry can flicker (spinner ticks, redraws),
/// so a new state must persist for a short debounce window before it counts as a transition.
#[derive(Clone, Debug)]
pub struct Tracker {
    stable: Obs,
    candidate: Obs,
    candidate_since: Instant,
    working_since: Option<Instant>,
    last_fired: [Option<Instant>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub fired: Option<AttentionKind>,
    /// The session just stopped needing input (prompt answered) — its toast can be withdrawn.
    pub left_needs: bool,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Self {
            stable: Obs::Quiet,
            candidate: Obs::Quiet,
            candidate_since: now,
            working_since: None,
            last_fired: [None; 3],
        }
    }

    pub fn stable(&self) -> Obs {
        self.stable
    }

    pub fn observe(&mut self, obs: Obs, now: Instant, coding_agent: bool) -> Transition {
        let mut out = Transition {
            fired: None,
            left_needs: false,
        };
        if obs != self.candidate {
            self.candidate = obs;
            self.candidate_since = now;
        }
        let debounce = match obs {
            Obs::NeedsYou => NEEDS_DEBOUNCE,
            Obs::Quiet => QUIET_DEBOUNCE,
            Obs::Working => WORK_DEBOUNCE,
            Obs::Exited(_) => Duration::ZERO,
        };
        if self.candidate == self.stable || now.duration_since(self.candidate_since) < debounce {
            return out;
        }

        let prev = self.stable;
        self.stable = obs;
        out.left_needs = prev == Obs::NeedsYou;
        let worked = self
            .working_since
            .map(|t| now.saturating_duration_since(t))
            .unwrap_or_default();

        let kind = match obs {
            Obs::NeedsYou => Some(AttentionKind::NeedsInput),
            Obs::Quiet if prev == Obs::Working && coding_agent && worked >= MIN_WORK_FOR_DONE => {
                Some(AttentionKind::Finished)
            }
            Obs::Exited(code) if code != 0 && coding_agent && !matches!(prev, Obs::Exited(_)) => {
                Some(AttentionKind::Crashed(code))
            }
            _ => None,
        };

        if obs == Obs::Working {
            if self.working_since.is_none() {
                self.working_since = Some(self.candidate_since);
            }
        } else {
            self.working_since = None;
        }

        if let Some(k) = kind {
            let slot = k.slot();
            let cooled = self.last_fired[slot]
                .is_none_or(|t| now.saturating_duration_since(t) >= k.cooldown());
            if cooled {
                self.last_fired[slot] = Some(now);
                out.fired = Some(k);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Prompt detail extraction (only runs when an event fires)
// ---------------------------------------------------------------------------------------------

fn is_tui_glyph(c: char) -> bool {
    matches!(c as u32,
        0x2500..=0x259F   // box drawing + block elements
        | 0x25A0..=0x25FF // geometric shapes (● ◯ ▶ …)
        | 0x2800..=0x28FF // braille spinners
        | 0x23BF..=0x23CF // ⎿ etc.
        | 0x2700..=0x27BF // dingbats (✻ ✶ ❯ …)
        | 0xE000..=0xF8FF // private use (nerd font icons)
    ) || matches!(c, '›' | '»' | '·' | '•')
}

/// Picks the most useful single line from the bottom of a terminal screen.
/// Prefers the last question (`?`), falls back to the last line with real words.
pub fn pick_detail_line(lines: &[String]) -> String {
    let cleaned: Vec<String> = lines
        .iter()
        .map(|l| {
            let s: String = l.chars().map(|c| if is_tui_glyph(c) { ' ' } else { c }).collect();
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            s.trim_start_matches(['>', '|', '-', '*', ' ']).trim().to_string()
        })
        .filter(|s| s.chars().filter(|c| c.is_alphanumeric()).count() >= 3)
        .collect();
    let tail = &cleaned[cleaned.len().saturating_sub(14)..];
    let pick = tail
        .iter()
        .rev()
        .find(|l| l.contains('?') && !l.to_ascii_lowercase().contains("for shortcuts"))
        .or_else(|| tail.last())
        .cloned()
        .unwrap_or_default();
    truncate_chars(&pick, 120)
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn screen_detail(sess: &TerminalSession) -> String {
    let lines: Vec<String> = {
        let Ok(mut p) = sess.parser.lock() else {
            return String::new();
        };
        let prev_sb = p.screen().scrollback();
        if prev_sb > 0 {
            p.set_scrollback(0);
        }
        let (_, cols) = p.screen().size();
        let rows: Vec<String> = p.screen().rows(0, cols).collect();
        if prev_sb > 0 {
            p.set_scrollback(prev_sb);
        }
        rows
    };
    pick_detail_line(&lines)
}

fn detail_for(kind: AttentionKind, sess: Option<&TerminalSession>) -> String {
    match kind {
        AttentionKind::NeedsInput => {
            let d = sess.map(screen_detail).unwrap_or_default();
            if d.is_empty() {
                "Waiting for your answer".to_string()
            } else {
                d
            }
        }
        AttentionKind::Finished => "Done — ready for your next prompt".to_string(),
        AttentionKind::Crashed(code) => format!("Session ended with exit code {code}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Background watcher
// ---------------------------------------------------------------------------------------------

pub struct Watcher {
    stop: Arc<AtomicBool>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub fn spawn_watcher(shared: Arc<Mutex<AttentionShared>>, ctx: egui::Context) -> Watcher {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_t = stop.clone();
    let demo = std::env::var("AQRO_NOTIFY_DEMO")
        .ok()
        .and_then(|v| match v.as_str() {
            "1" => Some(false),
            "steady" => Some(true),
            _ => None,
        });
    let _ = std::thread::Builder::new()
        .name("aqro-attention".into())
        .spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut state = WatcherState::new(demo);
                while !stop_t.load(Ordering::Acquire) {
                    std::thread::sleep(TICK);
                    state.tick(&shared, &ctx);
                }
            }));
        });
    Watcher { stop }
}

struct WatcherState {
    trackers: HashMap<String, Tracker>,
    toaster: toast::Toaster,
    last_sound: Option<Instant>,
    was_active: bool,
    demo: Option<DemoScript>,
}

impl WatcherState {
    fn new(demo: Option<bool>) -> Self {
        Self {
            trackers: HashMap::new(),
            toaster: toast::Toaster::new(),
            last_sound: None,
            was_active: true,
            demo: demo.map(DemoScript::new),
        }
    }

    fn tick(&mut self, shared: &Arc<Mutex<AttentionShared>>, ctx: &egui::Context) {
        let now = Instant::now();
        let (targets, cfg, app_active, test_requested, prev_needs) = {
            let Ok(mut s) = shared.lock() else { return };
            let t = std::mem::take(&mut s.test_requested);
            (s.targets.clone(), s.cfg, s.app_active, t, s.live.needs.clone())
        };

        // User came back to Aqro: withdraw our now-stale toasts from Action Center.
        if app_active && !self.was_active {
            self.toaster.clear_all();
        }
        self.was_active = app_active;

        let mut fired: Vec<AttentionEvent> = Vec::new();
        let mut withdrawn: Vec<String> = Vec::new();
        let mut live = LiveSummary::default();

        self.trackers
            .retain(|sid, _| targets.iter().any(|t| &t.session_id == sid));

        for t in &targets {
            let Some(sess) = t.session.upgrade() else { continue };
            let obs = Obs::from(sess.activity_state(false));
            let tracker = self
                .trackers
                .entry(t.session_id.clone())
                .or_insert_with(|| Tracker::new(now));
            let tr = tracker.observe(obs, now, t.is_coding_agent());
            if !matches!(tracker.stable(), Obs::Exited(_)) && t.is_coding_agent() {
                live.agents += 1;
            }
            if tracker.stable() == Obs::Working {
                live.working += 1;
            }
            if tr.left_needs {
                withdrawn.push(t.pane_id.clone());
            }
            let kind = tr.fired.filter(|k| *k != AttentionKind::Finished || cfg.on_done);
            let detail = match kind {
                Some(k) => detail_for(k, Some(&sess)),
                None => String::new(),
            };
            if tracker.stable() == Obs::NeedsYou {
                // Reuse the detail captured when the event fired, so we don't re-read the screen every tick.
                let prev_detail = prev_needs
                    .iter()
                    .find(|n| n.pane_id == t.pane_id)
                    .map(|n| n.detail.clone());
                live.needs.push(NeedsEntry {
                    ws_id: t.ws_id.clone(),
                    pane_id: t.pane_id.clone(),
                    name: t.name.clone(),
                    detail: if detail.is_empty() {
                        prev_detail.unwrap_or_else(|| "Waiting for your answer".into())
                    } else {
                        detail.clone()
                    },
                });
            }
            if let Some(k) = kind {
                fired.push(AttentionEvent {
                    seq: 0,
                    kind: k,
                    ws_id: t.ws_id.clone(),
                    pane_id: t.pane_id.clone(),
                    name: t.name.clone(),
                    agent: t.agent,
                    folder: t.folder.clone(),
                    detail,
                    at: now,
                });
            }
        }

        if let Some(demo) = self.demo.as_mut() {
            demo.step(now, &mut live, &mut fired);
        }

        let mut force_notify = false;
        if test_requested {
            force_notify = true;
            fired.push(AttentionEvent {
                seq: 0,
                kind: AttentionKind::NeedsInput,
                ws_id: String::new(),
                pane_id: String::new(),
                name: "Aqro".into(),
                agent: AgentType::Claude,
                folder: "Test notification".into(),
                detail: "This is how agents will ping you when they need you".into(),
                at: now,
            });
        }

        // Publish to shared state (bubble reads it), then do slow OS calls outside the lock.
        let (changed, root_hwnd, stored) = {
            let Ok(mut s) = shared.lock() else { return };
            let changed = s.live != live || !fired.is_empty();
            s.live = live;
            let stored: Vec<AttentionEvent> = fired.drain(..).map(|e| s.push_event(e)).collect();
            if test_requested {
                s.preview_until = Some(now + Duration::from_secs(7));
            }
            (changed, s.root_hwnd, stored)
        };

        if changed {
            ctx.request_repaint_of(bubble_viewport_id());
        }
        if test_requested {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }

        for pane_id in &withdrawn {
            self.toaster.withdraw(pane_id);
        }

        if stored.is_empty() || (app_active && !force_notify) {
            return;
        }

        if cfg.desktop {
            if stored.len() == 1 {
                self.toaster.show(&stored[0], shared, ctx, root_hwnd);
            } else {
                self.toaster.show_summary(&stored, shared, ctx, root_hwnd);
            }
        }
        if cfg.sound && self.last_sound.is_none_or(|t| now.duration_since(t) >= SOUND_GAP) {
            if let Some(top) = stored.iter().max_by_key(|e| e.kind.priority()) {
                chime::play(top.kind.chime());
                self.last_sound = Some(now);
            }
        }
    }
}

/// `AQRO_NOTIFY_DEMO=1`: scripted fake fleet activity for visual QA and RAM profiling
/// without needing real agents (Claude / AGY) running.
/// `AQRO_NOTIFY_DEMO=steady`: two agents working forever, no events (measures resting cost).
struct DemoScript {
    started: Instant,
    step: u32,
    steady: bool,
}

impl DemoScript {
    fn new(steady: bool) -> Self {
        Self {
            started: Instant::now(),
            step: 0,
            steady,
        }
    }

    fn step(&mut self, now: Instant, live: &mut LiveSummary, fired: &mut Vec<AttentionEvent>) {
        if self.steady {
            live.agents += 2;
            live.working += 2;
            return;
        }
        let t = now.duration_since(self.started).as_secs();
        live.agents += 3;
        live.working += if (t / 10) % 3 == 2 { 0 } else { 2 };
        let schedule: [(u64, AttentionKind, &str, &str); 3] = [
            (6, AttentionKind::NeedsInput, "Claude 1", "Do you want to proceed with `cargo build --release`?"),
            (16, AttentionKind::Finished, "AGY 1", "Done — ready for your next prompt"),
            (26, AttentionKind::NeedsInput, "AGY 2", "Allow edit to src/notify/bubble.rs?"),
        ];
        let cycle = t % 30;
        if let Some((_, kind, name, detail)) = schedule.iter().find(|(at, ..)| *at == cycle) {
            let key = (t / 30) as u32 * 10 + cycle as u32;
            if key != self.step {
                self.step = key;
                fired.push(AttentionEvent {
                    seq: 0,
                    kind: *kind,
                    ws_id: String::new(),
                    pane_id: String::new(),
                    name: (*name).into(),
                    agent: AgentType::Claude,
                    folder: "demo".into(),
                    detail: (*detail).into(),
                    at: now,
                });
            }
        }
        if (6..16).contains(&cycle) {
            live.needs.push(NeedsEntry {
                ws_id: String::new(),
                pane_id: String::new(),
                name: "Claude 1".into(),
                detail: "Do you want to proceed with `cargo build --release`?".into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(tr: &mut Tracker, t0: Instant, script: &[(u64, Obs)], coding: bool) -> Vec<(u64, AttentionKind)> {
        // Feed observations every 250ms between script keyframes (like the real watcher).
        let mut out = Vec::new();
        for w in script.windows(2) {
            let (start, obs) = w[0];
            let end = w[1].0;
            let mut ms = start;
            while ms < end {
                if let Some(k) = tr.observe(obs, t0 + Duration::from_millis(ms), coding).fired {
                    out.push((ms, k));
                }
                ms += 250;
            }
        }
        out
    }

    #[test]
    fn needs_input_fires_once_after_debounce() {
        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let ev = run(
            &mut tr,
            t0,
            &[(0, Obs::Working), (2000, Obs::NeedsYou), (6000, Obs::NeedsYou)],
            true,
        );
        assert_eq!(ev.len(), 1, "{ev:?}");
        assert_eq!(ev[0].1, AttentionKind::NeedsInput);
        assert!(ev[0].0 >= 2000 + 600, "debounced: {ev:?}");
    }

    #[test]
    fn brief_needs_flicker_is_ignored() {
        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let ev = run(
            &mut tr,
            t0,
            &[(0, Obs::Working), (1000, Obs::NeedsYou), (1250, Obs::Working), (3000, Obs::Working)],
            true,
        );
        assert!(ev.is_empty(), "{ev:?}");
    }

    #[test]
    fn finished_requires_real_work_and_coding_agent() {
        let t0 = Instant::now();
        // Long turn -> finished
        let mut tr = Tracker::new(t0);
        let ev = run(&mut tr, t0, &[(0, Obs::Working), (6000, Obs::Quiet), (9000, Obs::Quiet)], true);
        assert_eq!(ev.iter().map(|e| e.1).collect::<Vec<_>>(), vec![AttentionKind::Finished]);

        // Short echo burst -> nothing
        let mut tr = Tracker::new(t0);
        let ev = run(&mut tr, t0, &[(0, Obs::Working), (1500, Obs::Quiet), (5000, Obs::Quiet)], true);
        assert!(ev.is_empty(), "{ev:?}");

        // Plain shell long output -> nothing
        let mut tr = Tracker::new(t0);
        let ev = run(&mut tr, t0, &[(0, Obs::Working), (8000, Obs::Quiet), (11000, Obs::Quiet)], false);
        assert!(ev.is_empty(), "{ev:?}");
    }

    #[test]
    fn needs_input_cooldown_suppresses_rapid_repeat() {
        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let ev = run(
            &mut tr,
            t0,
            &[
                (0, Obs::NeedsYou),
                (1500, Obs::Working),
                (2500, Obs::NeedsYou),
                (4000, Obs::Working),
                (12000, Obs::NeedsYou),
                (14000, Obs::NeedsYou),
            ],
            true,
        );
        let kinds: Vec<_> = ev.iter().map(|e| e.0).collect();
        assert_eq!(kinds.len(), 2, "first + post-cooldown only: {ev:?}");
    }

    #[test]
    fn crash_fires_for_nonzero_exit_only() {
        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let ev = run(&mut tr, t0, &[(0, Obs::Working), (1000, Obs::Exited(1)), (3000, Obs::Exited(1))], true);
        assert_eq!(ev.iter().map(|e| e.1).collect::<Vec<_>>(), vec![AttentionKind::Crashed(1)]);

        let mut tr = Tracker::new(t0);
        let ev = run(&mut tr, t0, &[(0, Obs::Working), (1000, Obs::Exited(0)), (3000, Obs::Exited(0))], true);
        assert!(ev.is_empty());
    }

    #[test]
    fn left_needs_reported_when_prompt_answered() {
        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let mut left = false;
        for i in 0..40u64 {
            let obs = if i < 12 { Obs::NeedsYou } else { Obs::Working };
            left |= tr.observe(obs, t0 + Duration::from_millis(i * 250), true).left_needs;
        }
        assert!(left);
    }

    #[test]
    fn detail_picks_question_and_strips_tui_chrome() {
        let lines: Vec<String> = [
            "╭──────────────────────────────╮",
            "│ Bash command                 │",
            "│   rm -rf target              │",
            "│ Do you want to proceed?      │",
            "│ ❯ 1. Yes                     │",
            "│   2. No                      │",
            "╰──────────────────────────────╯",
            "  ? for shortcuts",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(pick_detail_line(&lines), "Do you want to proceed?");

        let plain: Vec<String> = vec!["building...".into(), "Overwrite file? (y/n)".into(), "".into()];
        assert_eq!(pick_detail_line(&plain), "Overwrite file? (y/n)");

        let none: Vec<String> = vec!["──────".into(), "  ".into()];
        assert_eq!(pick_detail_line(&none), "");
    }

    #[test]
    fn real_conpty_prompt_is_detected_end_to_end() {
        // Spawns a real ConPTY shell that prints a y/n prompt and verifies the watcher tracker
        // turns it into a NeedsInput event with a meaningful detail line.
        let ctx = egui::Context::default();
        let mut mgr = crate::managers::pty::PtyManager::new(ctx);
        let cwd = std::env::current_dir().unwrap().to_string_lossy().to_string();
        let Ok(sess) = mgr.spawn(AgentType::Custom, &cwd, &[], HashMap::new(), 100, 30) else {
            return; // no ConPTY available on this machine (CI sandbox)
        };
        std::thread::sleep(Duration::from_millis(1500));
        sess.paste_and_submit("Write-Host 'Overwrite existing config? (y/n)'", true);

        let t0 = Instant::now();
        let mut tr = Tracker::new(t0);
        let mut fired = None;
        while t0.elapsed() < Duration::from_secs(10) && fired.is_none() {
            let obs = Obs::from(sess.activity_state(false));
            fired = tr.observe(obs, Instant::now(), false).fired;
            std::thread::sleep(TICK);
        }
        let detail = detail_for(AttentionKind::NeedsInput, Some(&sess));
        mgr.kill_all();
        assert_eq!(fired, Some(AttentionKind::NeedsInput), "y/n prompt must raise NeedsInput");
        assert!(detail.contains("(y/n)"), "detail should quote the prompt, got {detail:?}");
    }
}
