//! Aqro v3.2 End-to-End Upgrade QA & Integration Test Suite.
//!
//! Covers all 10 Aqro v3.2 upgrade pillars deterministically with isolated
//! temporary directories (`std::env::temp_dir()`) and RAII ConPTY/cleanup
//! guards so `C:\Users\nambu\.aqro` and Windows Credential Manager remain untouched.

use crate::app::AqroApp;
use crate::managers::agents::{agent_spec, AgentDetector};
use crate::managers::audit::{redact_secrets, verify_chain, AuditEventKind, AuditLogger};
use crate::managers::git::{
    build_partial_hunk_patch, provision_git_worktree_from, scan_fleet_collisions, GitRequest,
};
use crate::managers::policy::evaluate_command_risk;
use crate::managers::profiles::ProfileManager;
use crate::managers::prompts::{
    estimate_tokens as prompt_estimate_tokens, parse_placeholders, render_template, PromptContext,
    PromptVaultManager,
};
use crate::managers::session_store::{
    resolve_native_resume_args, PersistedStudioState, SessionStore, MAX_SNAPSHOT_LINES,
    SESSION_STATE_VERSION,
};
use crate::managers::skills::{
    ecosystem_root_for_agent, estimate_tokens as skill_estimate_tokens, SkillLibrary,
    SKILL_ECOSYSTEMS,
};
use crate::managers::tasks::TaskBoardManager;
use crate::theme::{
    active_theme_preset, paint_focus_ring, palette, set_active_theme_preset, wcag_contrast_ratio,
};
use crate::tiling::WorkspaceManager;
use crate::types::{
    AcceptanceItem, AgentType, CardinalDir, ExecutionPolicy, KanbanStatus, PaneLifecycle,
    RiskLevel, SplitDirection, TaskPriority, ThemePreset, WorkspaceMode,
};
use crate::ui::diff_viewer::{
    format_review_payload, parse_unified_diff, render_diff_studio, DiffViewMode, InlineComment,
};
use crate::ui::drawers::DiffModalState;
use crate::ui::keyboard_encoder::{encode_special_key, key_to_ctrl_byte};
use crate::ui::link_detector::{
    resolve_link_file, scan_line_links, validate_safe_external_url, TerminalLinkKind,
};
use crate::ui::modals::SkillModalTab;
use crate::ui::syntax::{detect_lang_from_path, highlight_line_spans, highlight_line_to_job};
use crate::ui::terminal_view::terminal_canvas_id;
use crate::ui::thread_parser::{parse_transcript_blocks, ThreadBlock};
use eframe::egui::{
    self, Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Concurrency, Isolation & Git Helpers
// ---------------------------------------------------------------------------

const MAX_CONPTY_SLOTS: usize = 2;
static V32_CONPTY_ACTIVE: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
static V32_TEMP_SEQ: AtomicUsize = AtomicUsize::new(1);
static V32_THEME_LOCK: Mutex<()> = Mutex::new(());

struct ConPtySlot;

impl ConPtySlot {
    fn acquire() -> Self {
        let (lock, cv) = &V32_CONPTY_ACTIVE;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= MAX_CONPTY_SLOTS {
            active = cv.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        Self
    }
}

impl Drop for ConPtySlot {
    fn drop(&mut self) {
        let (lock, cv) = &V32_CONPTY_ACTIVE;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        cv.notify_one();
    }
}

struct ThemeGlobalGuard {
    _lock: MutexGuard<'static, ()>,
    restore: ThemePreset,
}

impl ThemeGlobalGuard {
    fn acquire() -> Self {
        let lock = V32_THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Self {
            _lock: lock,
            restore: active_theme_preset(),
        }
    }
}

impl Drop for ThemeGlobalGuard {
    fn drop(&mut self) {
        set_active_theme_preset(self.restore);
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = V32_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "aqro_qa_v32_{tag}_{}_{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create isolated temp dir");
        Self { path: dir }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn str_path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
        if meta.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    clear_readonly_recursive(&entry.path());
                }
            }
        }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        for _ in 0..8 {
            clear_readonly_recursive(&self.path);
            if std::fs::remove_dir_all(&self.path).is_ok() || !self.path.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

fn run_git_cli(dir: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().expect("execute git");
    assert!(
        out.status.success(),
        "git {:?} in {:?} failed:\nstdout: {}\nstderr: {}",
        args,
        dir,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_temp_git_repo(dir: &TempDirGuard, files: &[(&str, &str)]) -> PathBuf {
    let root = dir.path().join("repo");
    std::fs::create_dir_all(&root).expect("mkdir repo");
    run_git_cli(&root, &["init"]);
    run_git_cli(&root, &["config", "user.name", "Aqro QA"]);
    run_git_cli(&root, &["config", "user.email", "qa@aqro.local"]);
    run_git_cli(&root, &["checkout", "-B", "main"]);
    for (rel, body) in files {
        let target = root.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("mkdir parent");
        }
        std::fs::write(&target, body).expect("write initial repo file");
    }
    run_git_cli(&root, &["add", "."]);
    run_git_cli(&root, &["commit", "-m", "initial commit"]);
    root
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    pred()
}

fn scan_shape_text(
    shape: &egui::epaint::Shape,
    clip: Rect,
    needle: &str,
    exact: bool,
    region: Option<Rect>,
    out: &mut Option<Rect>,
) {
    match shape {
        egui::epaint::Shape::Text(ts) => {
            let txt = ts.galley.text();
            let matched = if exact {
                txt.trim() == needle
            } else {
                txt.contains(needle)
            };
            if matched {
                let r = Rect::from_min_size(ts.pos, ts.galley.size()).intersect(clip);
                if r.is_positive() && region.is_none_or(|reg| reg.intersects(r)) {
                    *out = Some(r);
                }
            }
        }
        egui::epaint::Shape::Vec(shapes) => {
            for s in shapes {
                scan_shape_text(s, clip, needle, exact, region, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Headless Egui Harness (AqroApp::new_with_ctx_and_home)
// ---------------------------------------------------------------------------

struct V32UiHarness {
    ctx: Context,
    app: AqroApp,
    _owned_dir: Option<TempDirGuard>,
    last_shapes: Vec<egui::epaint::ClippedShape>,
    size: Vec2,
    now_sec: f64,
}

impl V32UiHarness {
    fn new(tag: &str, width: f32, height: f32) -> Self {
        let guard = TempDirGuard::new(tag);
        let home = guard.path().join("aqro_home");
        std::fs::create_dir_all(&home).expect("create aqro home");
        let mut h = Self::new_at_home(home, width, height);
        h._owned_dir = Some(guard);
        h
    }

    fn new_at_home(home: PathBuf, width: f32, height: f32) -> Self {
        let ctx = Context::default();
        ctx.set_fonts(egui::FontDefinitions::default());
        let app = AqroApp::new_with_ctx_and_home(ctx.clone(), home);
        let mut h = Self {
            ctx,
            app,
            _owned_dir: None,
            last_shapes: Vec::new(),
            size: Vec2::new(width, height),
            now_sec: 1.0,
        };
        h.settle(3);
        h
    }

    fn step_with(&mut self, dt: f64, events: Vec<Event>, modifiers: Modifiers) {
        self.now_sec += dt;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.now_sec),
            predicted_dt: dt as f32,
            modifiers,
            events,
            ..Default::default()
        };
        let out = self.ctx.run(raw, |ctx| {
            self.app.render_ui_frame(ctx);
        });
        self.last_shapes = out.shapes;
    }

    fn step(&mut self, events: Vec<Event>) {
        self.step_with(1.0 / 60.0, events, Modifiers::NONE);
    }

    fn settle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.step(vec![]);
        }
    }

    fn header_region(&self) -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(self.size.x, 96.0))
    }

    fn find_text_rect_in(&self, needle: &str, exact: bool, region: Option<Rect>) -> Option<Rect> {
        let mut found = None;
        for cs in &self.last_shapes {
            scan_shape_text(&cs.shape, cs.clip_rect, needle, exact, region, &mut found);
        }
        found
    }

    fn click_pos(&mut self, pos: Pos2, modifiers: Modifiers) {
        // Pre-hover one frame so egui's prev_pass hit-test & hover state see `pos` before click.
        self.step_with(1.0 / 60.0, vec![Event::PointerMoved(pos)], modifiers);
        self.step_with(
            1.0 / 60.0,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
            modifiers,
        );
        self.step_with(
            1.0 / 60.0,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                },
            ],
            modifiers,
        );
        self.settle(2);
    }

    fn click_text(&mut self, needle: &str, exact: bool, region: Option<Rect>) {
        let rect = self
            .find_text_rect_in(needle, exact, region)
            .unwrap_or_else(|| {
                panic!("expected clickable widget matching {needle:?} (exact={exact})")
            });
        self.click_pos(rect.center(), Modifiers::NONE);
    }

    fn drag_with_mods(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
        self.step_with(
            1.0 / 60.0,
            vec![
                Event::PointerMoved(from),
                Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
            modifiers,
        );
        let steps = 8usize;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = Pos2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            self.step_with(1.0 / 60.0, vec![Event::PointerMoved(p)], modifiers);
        }
        self.step_with(
            1.0 / 60.0,
            vec![Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers,
            }],
            modifiers,
        );
        self.settle(2);
    }

    fn press_key(&mut self, key: Key, modifiers: Modifiers) {
        self.step_with(
            1.0 / 60.0,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
        self.step_with(
            1.0 / 60.0,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
        self.settle(2);
    }

    fn type_text(&mut self, text: &str) {
        self.step(vec![Event::Text(text.to_string())]);
        self.settle(1);
    }

    fn spawn_ready_powershell(&mut self, cwd: &str) -> (String, String) {
        let target = self.app.ws_mgr.active().active_pane_id.clone();
        let (pid, sid) = self
            .app
            .spawn_pane_in_workspace(
                None,
                AgentType::Custom,
                None,
                cwd,
                target,
                vec![],
                SplitDirection::Horizontal,
            )
            .expect("spawn Custom PowerShell pane");
        self.settle(2);
        let sess = self.app.pty_mgr.get(&sid).expect("pty session");
        let mut ready = false;
        for _ in 0..5 {
            sess.paste_and_submit("echo AQRO_V32_PS_READY", true);
            if wait_until(Duration::from_secs(3), || {
                sess.extract_clean_transcript(30)
                    .iter()
                    .any(|l| l.contains("AQRO_V32_PS_READY"))
            }) {
                ready = true;
                break;
            }
        }
        assert!(
            ready,
            "PowerShell PTY did not echo readiness marker:\n{}",
            sess.extract_clean_transcript(30).join("\n")
        );
        self.settle(2);
        (pid, sid)
    }

    fn wait_for_git_events(
        &mut self,
        max_wait: Duration,
        mut done: impl FnMut(&Self) -> bool,
    ) -> bool {
        let start = Instant::now();
        while start.elapsed() < max_wait {
            self.step(vec![]);
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.step(vec![]);
        done(self)
    }
}

impl Drop for V32UiHarness {
    fn drop(&mut self) {
        self.app.pty_mgr.kill_all();
    }
}

// ===========================================================================
// UPGRADE 1: Session Persistence & Dormant Wake
// ===========================================================================

#[test]
fn p1_session_store_roundtrip_corrupt_backup_stale_prune_and_resume_args() {
    let dir = TempDirGuard::new("p1_store");
    let store = SessionStore::with_dir(dir.path().to_path_buf());

    // Build snapshots respecting MAX_SNAPSHOT_LINES cap + stale pruning
    let mut snap_lines = Vec::new();
    for i in 0..(MAX_SNAPSHOT_LINES + 25) {
        snap_lines.push(format!("snapshot line {i:04}"));
    }

    // Build valid 2-workspace split PersistedStudioState via WorkspaceManager
    let mut wm = WorkspaceManager::new();
    let p1 = wm.insert_pane_into_workspace(
        None,
        "s-1".into(),
        AgentType::Claude,
        "Claude One".into(),
        Some("feat/p1".into()),
        None,
        dir.str_path(),
        vec![],
        SplitDirection::Horizontal,
    );
    let ws2 = wm.create_workspace(Some("Secondary"));
    let p2 = wm.insert_pane_into_workspace(
        Some(&ws2),
        "s-2".into(),
        AgentType::Codex,
        "Codex Two".into(),
        None,
        None,
        dir.str_path(),
        vec![],
        SplitDirection::Vertical,
    );
    let p3 = wm.insert_pane_into_workspace(
        Some(&ws2),
        "s-3".into(),
        AgentType::Custom,
        "Shell Three".into(),
        None,
        None,
        dir.str_path(),
        vec![],
        SplitDirection::Vertical,
    );
    wm.focus_pane(&p3);

    store.save_pane_snapshot(&p1, &snap_lines);
    store.save_pane_snapshot("pane-stale-99", &[String::from("stale data")]);

    let loaded_snap = store.load_pane_snapshot(&p1);
    assert_eq!(loaded_snap.len(), MAX_SNAPSHOT_LINES);
    assert_eq!(
        loaded_snap.last().unwrap(),
        &format!("snapshot line {:04}", MAX_SNAPSHOT_LINES + 24)
    );

    let state: PersistedStudioState = wm.to_persisted(WorkspaceMode::Thread, 1_700_000_000);
    assert_eq!(state.version, SESSION_STATE_VERSION);
    store.save_state(&state).expect("save session state");

    // Stale snapshot pruning: save_state / explicit prune keeps p1 while removing pane-stale-99
    assert!(!store.load_pane_snapshot(&p1).is_empty());
    assert!(
        store.load_pane_snapshot("pane-stale-99").is_empty(),
        "stale snapshot must be pruned on save_state"
    );
    store.save_pane_snapshot("pane-stale-100", &[String::from("stale 2")]);
    let removed = store.prune_stale_snapshots(&[p1.clone(), p2.clone(), p3.clone()]);
    assert!(removed >= 1);
    assert!(store.load_pane_snapshot("pane-stale-100").is_empty());

    let reloaded = store
        .load_state()
        .expect("persisted state should exist");
    assert_eq!(reloaded.version, SESSION_STATE_VERSION);
    assert_eq!(reloaded.mode, WorkspaceMode::Thread);
    assert_eq!(reloaded.active_workspace_id, ws2);
    assert_eq!(reloaded.workspaces.len(), 2);

    let restored_wm = WorkspaceManager::from_persisted(reloaded);
    assert_eq!(restored_wm.active_workspace_id, ws2);
    assert_eq!(restored_wm.active().active_pane_id.as_deref(), Some(p3.as_str()));
    for (pid, pane) in &restored_wm.active().panes {
        assert!(
            matches!(pane.lifecycle, PaneLifecycle::Dormant { .. }),
            "restored pane {pid} must be Dormant"
        );
        assert!(pane.session_id.is_empty());
    }

    // Corrupt JSON backup & clean recovery.
    let state_path = dir.path().join("session_state.json");
    assert!(state_path.exists());
    std::fs::write(&state_path, "{broken json!!!").expect("corrupt session_state.json");
    let loaded_corrupt = store.load_state();
    assert!(loaded_corrupt.is_none(), "corrupt state should return None");
    let has_backup = std::fs::read_dir(dir.path())
        .expect("read dir")
        .flatten()
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .contains("corrupt")
        });
    assert!(has_backup, "corrupt state file must be backed up");

    // Native resume args across CLIs.
    let claude_args = resolve_native_resume_args(AgentType::Claude, &dir.str_path());
    assert_eq!(claude_args, vec!["--continue"]);
    let codex_args = resolve_native_resume_args(AgentType::Codex, &dir.str_path());
    assert_eq!(codex_args, vec!["resume", "--last"]);
    let gemini_args = resolve_native_resume_args(AgentType::Gemini, &dir.str_path());
    assert_eq!(gemini_args, vec!["--resume"]);
    let aider_args = resolve_native_resume_args(AgentType::Aider, &dir.str_path());
    assert_eq!(aider_args, vec!["--restore-chat-history"]);
    assert!(resolve_native_resume_args(AgentType::Custom, &dir.str_path()).is_empty());
}

#[test]
fn p1_app_restart_restores_dormant_panes_and_all_three_wake_strategies_plus_wake_all() {
    let _slot = ConPtySlot::acquire();
    let dir = TempDirGuard::new("p1_wake");
    let home = dir.path().join("aqro_home");
    std::fs::create_dir_all(&home).expect("mkdir aqro home");
    let work = dir.path().join("workspace");
    std::fs::create_dir_all(&work).expect("mkdir work");
    let work_str = work.to_string_lossy().into_owned();

    // Phase 1: create 3 live panes across splits, save via on_exit, then tear down.
    let (p1, p2, p3);
    {
        let mut h1 = V32UiHarness::new_at_home(home.clone(), 1380.0, 860.0);
        let (a, _sa) = h1.spawn_ready_powershell(&work_str);
        let b = h1
            .app
            .spawn_pane_in_workspace(
                None,
                AgentType::Custom,
                None,
                &work_str,
                Some(a.clone()),
                vec![],
                SplitDirection::Vertical,
            )
            .expect("spawn pane b")
            .0;
        let c = h1
            .app
            .spawn_pane_in_workspace(
                None,
                AgentType::Custom,
                None,
                &work_str,
                Some(b.clone()),
                vec![],
                SplitDirection::Horizontal,
            )
            .expect("spawn pane c")
            .0;
        h1.settle(3);
        (p1, p2, p3) = (a, b, c);
        eframe::App::on_exit(&mut h1.app, None);
    }

    assert!(home.join("session_state.json").exists());

    // Phase 2: restart -> 0 auto-spawned PTYs, all 3 Dormant, test all 3 wake strategies
    {
        let mut h2 = V32UiHarness::new_at_home(home.clone(), 1380.0, 860.0);
        let live_count = |h: &V32UiHarness| -> usize {
            h.app
                .ws_mgr
                .active()
                .panes
                .values()
                .filter(|p| !p.session_id.is_empty() && h.app.pty_mgr.get(&p.session_id).is_some())
                .count()
        };
        assert_eq!(
            live_count(&h2),
            0,
            "restart must NOT auto-spawn PTYs for Dormant panes"
        );
        assert!(
            h2.app.resume_dialog.open,
            "Ask startup_resume default must open Welcome-back dialog when dormant panes exist"
        );
        h2.click_text("Keep dormant", true, None);
        assert!(!h2.app.resume_dialog.open);
        let ws = h2.app.ws_mgr.active();
        assert_eq!(ws.panes.len(), 3, "all 3 panes must restore across splits");
        for pid in [&p1, &p2, &p3] {
            let pane = ws.panes.get(pid).expect("restored pane");
            assert!(
                matches!(pane.lifecycle, PaneLifecycle::Dormant { .. }),
                "pane {pid} must start Dormant"
            );
            assert!(pane.session_id.is_empty());
        }

        // Strategy 1: click "▶ Resume Session" on first dormant pane
        let r_resume = h2
            .find_text_rect_in("▶ Resume Session", false, None)
            .expect("Resume Session wake button visible");
        h2.click_pos(r_resume.center(), Modifiers::NONE);
        assert_eq!(live_count(&h2), 1);

        // Strategy 2: click "↻ Fresh" on next dormant pane
        let r_fresh = h2
            .find_text_rect_in("↻ Fresh", false, None)
            .expect("Fresh wake button visible");
        h2.click_pos(r_fresh.center(), Modifiers::NONE);
        assert_eq!(live_count(&h2), 2);

        // Strategy 3: click "🐚 Shell" on third dormant pane
        let r_shell = h2
            .find_text_rect_in("🐚 Shell", false, None)
            .expect("Shell wake button visible");
        h2.click_pos(r_shell.center(), Modifiers::NONE);
        assert_eq!(live_count(&h2), 3);

        for pid in [&p1, &p2, &p3] {
            let pane = h2.app.ws_mgr.active().panes.get(pid).unwrap();
            assert!(
                matches!(pane.lifecycle, PaneLifecycle::Live),
                "pane {pid} should now be Live"
            );
            assert!(h2.app.pty_mgr.get(&pane.session_id).is_some());
        }
        eframe::App::on_exit(&mut h2.app, None);
    }

    // Phase 3: restart again and click Workspace Bar "▶ Wake All"
    {
        let mut h3 = V32UiHarness::new_at_home(home, 1380.0, 860.0);
        let live3 = |h: &V32UiHarness| -> usize {
            h.app
                .ws_mgr
                .active()
                .panes
                .values()
                .filter(|p| !p.session_id.is_empty() && h.app.pty_mgr.get(&p.session_id).is_some())
                .count()
        };
        assert_eq!(live3(&h3), 0);
        assert!(h3.app.resume_dialog.open);
        h3.click_text("Keep dormant", true, None);
        assert!(!h3.app.resume_dialog.open);
        h3.click_text("▶ Wake All", false, Some(h3.header_region()));
        assert!(
            wait_until(Duration::from_secs(3), || {
                h3.step(vec![]);
                live3(&h3) == 3
            }),
            "WakeAllDormant should wake all 3 dormant panes in active workspace (live={})",
            live3(&h3)
        );
    }
}

// ===========================================================================
// UPGRADE 2: 7-CLI Parity, Telemetry & Performance
// ===========================================================================

#[test]
fn p2_seven_cli_parity_telemetry_summary_and_visibility_generation_pacing() {
    let _slot = ConPtySlot::acquire();

    // 1. All 7 AI CLIs + Custom Shell metadata & CliAgentSpec parity
    assert_eq!(AgentType::ALL_AGENTS.len(), 7);
    let mut seen_ids = HashSet::new();
    for &agent in &AgentType::ALL_AGENTS {
        assert!(!agent.display_name().is_empty());
        assert!(!agent.short_badge().is_empty());
        assert!(!agent.as_str().is_empty());
        let spec = agent_spec(agent);
        assert!(!spec.command.is_empty());
        seen_ids.insert(agent.as_str());
    }
    assert_eq!(seen_ids.len(), 7);
    let _detector = AgentDetector::new();

    // 2. Launcher UI renders all 7 AI CLIs + Custom Shell cleanly
    let mut h = V32UiHarness::new("p2_7cli", 1360.0, 840.0);
    h.press_key(Key::N, Modifiers::ALT);
    assert!(h.app.launcher.open);
    for &agent in &AgentType::ALL_AGENTS {
        assert!(
            h.find_text_rect_in(agent.short_badge(), false, None).is_some()
                || h.find_text_rect_in(agent.display_name(), false, None).is_some(),
            "Launcher should display {:?}",
            agent
        );
    }
    assert!(
        h.find_text_rect_in(AgentType::Custom.short_badge(), false, None).is_some()
            || h.find_text_rect_in(AgentType::Custom.display_name(), false, None).is_some(),
        "Launcher should display System Shell"
    );
    h.press_key(Key::Escape, Modifiers::NONE);

    // 3. Real ConPTY telemetry_summary, extract_scrollback_tail, prompt_preview_snippet, set_visible & grid_generation
    let work = h._owned_dir.as_ref().unwrap().str_path();
    let (_pid, sid) = h.spawn_ready_powershell(&work);
    let sess = h.app.pty_mgr.get(&sid).expect("session");

    sess.paste_and_submit(
        "Write-Output ('Tokens: 12k sent, 1.5k ' + 'received'); Write-Output ('Cost: $0.42 ' + 'session'); Write-Output ('Line Alpha' + ' for tail'); Write-Output ('Line Omega' + ' for tail')",
        true,
    );
    assert!(
        wait_until(Duration::from_secs(6), || {
            sess.extract_clean_transcript(40)
                .iter()
                .any(|l| l.trim() == "Line Omega for tail")
        }),
        "expected script output in transcript:\n{}",
        sess.extract_clean_transcript(40).join("\n")
    );
    h.settle(2);

    // Verify telemetry_summary parsed Aider decimal tokens ("12k sent, 1.5k received") & cost ($0.42)
    // Allow >350ms telemetry_hints throttle window to expire if an intermediate frame scanned early
    let mut summary = sess.telemetry_summary();
    if summary.tokens_hint.is_none() {
        assert!(wait_until(Duration::from_secs(2), || {
            summary = sess.telemetry_summary();
            summary.tokens_hint.is_some()
        }));
    }
    assert!(
        summary
            .tokens_hint
            .as_deref()
            .is_some_and(|t| t.contains("12k") && t.contains("1.5k")),
        "expected decimal tokens hint, got {:?}",
        summary.tokens_hint
    );
    assert!(
        summary
            .estimated_cost_usd
            .is_some_and(|c| (c - 0.42).abs() < 0.01),
        "expected cost ~0.42, got {:?}",
        summary.estimated_cost_usd
    );

    // Scrollback tail & prompt preview snippet
    let tail = sess.extract_scrollback_tail(5);
    assert!(tail.iter().any(|l| l.contains("Line Omega for tail")));
    let snippet = sess.prompt_preview_snippet();
    assert!(!snippet.is_empty());

    // Visibility pacing + grid_generation monotonic increments
    let gen0 = sess.grid_generation();
    sess.set_visible(false);
    sess.set_visible(true);
    sess.paste_and_submit("Write-Output 'GEN_TICK_CHECK'", true);
    assert!(wait_until(Duration::from_secs(4), || {
        sess.grid_generation() > gen0
    }));
}

// ===========================================================================
// UPGRADE 3: Keyboard, SGR 1006 Mouse, Links & Full-Scrollback Search
// ===========================================================================

#[test]
fn p3_keyboard_encoder_and_sgr1006_mouse_with_shift_bypass() {
    let _slot = ConPtySlot::acquire();

    // 1. keyboard_encoder unit verification across DECCKM, Shift, Ctrl, Alt, Backtab
    assert_eq!(encode_special_key(Key::ArrowUp, Modifiers::NONE, false), Some(b"\x1b[A".to_vec()));
    assert_eq!(encode_special_key(Key::ArrowUp, Modifiers::NONE, true), Some(b"\x1bOA".to_vec()));
    assert_eq!(encode_special_key(Key::ArrowDown, Modifiers::NONE, true), Some(b"\x1bOB".to_vec()));
    assert_eq!(encode_special_key(Key::Home, Modifiers::NONE, true), Some(b"\x1b[H".to_vec()));
    assert_eq!(
        encode_special_key(Key::ArrowUp, Modifiers::SHIFT, false),
        Some(b"\x1b[1;2A".to_vec())
    );
    assert_eq!(
        encode_special_key(Key::ArrowUp, Modifiers::CTRL, false),
        Some(b"\x1b[1;5A".to_vec())
    );
    assert_eq!(
        encode_special_key(Key::ArrowUp, Modifiers::ALT, false),
        Some(b"\x1b[1;3A".to_vec())
    );
    assert_eq!(
        encode_special_key(Key::Tab, Modifiers::SHIFT, false),
        Some(b"\x1b[Z".to_vec())
    );
    assert_eq!(encode_special_key(Key::F5, Modifiers::NONE, false), Some(b"\x1b[15~".to_vec()));
    assert_eq!(key_to_ctrl_byte(Key::C), Some(0x03));
    assert_eq!(key_to_ctrl_byte(Key::Space), Some(0x00));
    assert_eq!(key_to_ctrl_byte(Key::OpenBracket), Some(0x1b));

    // 2. Normal drag without SGR vs SGR 1006 Mouse reporting vs Shift selection bypass in UI
    let mut h = V32UiHarness::new("p3_sgr", 1280.0, 820.0);
    let work = h._owned_dir.as_ref().unwrap().str_path();
    let (pid, sid) = h.spawn_ready_powershell(&work);
    let sess = h.app.pty_mgr.get(&sid).expect("session");
    // Hold PowerShell silent at ReadLine so async PS> prompts cannot race VT100 cell layout
    sess.paste_and_submit("Write-Host 'SGR_QUIET'; $null = [Console]::ReadLine()", true);
    assert!(wait_until(Duration::from_secs(5), || {
        sess.extract_clean_transcript(15)
            .iter()
            .any(|l| l.trim() == "SGR_QUIET")
    }));
    std::thread::sleep(Duration::from_millis(50));

    {
        let mut p = sess.parser.lock().unwrap();
        p.process(b"\x1b[2J\x1b[HSELECTABLE TERMINAL LINE ONE\r\nLINE TWO\r\n");
    }
    h.settle(3);

    let canvas_rect = h
        .ctx
        .viewport(|vp| vp.prev_pass.widgets.get(terminal_canvas_id(&pid)).map(|w| w.rect))
        .expect("terminal canvas rect");
    let p_start = Pos2::new(canvas_rect.left() + 24.0, canvas_rect.top() + 18.0);
    let p_end = Pos2::new(canvas_rect.left() + 140.0, canvas_rect.top() + 18.0);

    // Baseline drag without SGR mouse mode creates local selection
    h.drag_with_mods(p_start, p_end, Modifiers::NONE);
    let sel_baseline = h
        .app
        .pane_ui
        .get(&pid)
        .map(|u| (u.selection_start, u.selection_end))
        .unwrap_or((None, None));
    assert!(
        sel_baseline.0.is_some() && sel_baseline.1.is_some(),
        "baseline drag without SGR must select text (canvas={canvas_rect:?}, p_start={p_start:?})"
    );
    if let Some(u) = h.app.pane_ui.get_mut(&pid) {
        u.selection_start = None;
        u.selection_end = None;
    }

    // Now enable SGR 1006 + PressRelease mouse protocol on VT100 screen
    {
        let mut p = sess.parser.lock().unwrap();
        p.process(b"\x1b[?1000h\x1b[?1006h");
    }
    h.settle(2);

    // Drag WITHOUT Shift: SGR 1006 forwards mouse events instead of local text selection!
    h.drag_with_mods(p_start, p_end, Modifiers::NONE);
    let sel_no_shift = h
        .app
        .pane_ui
        .get(&pid)
        .map(|u| (u.selection_start, u.selection_end))
        .unwrap_or((None, None));
    assert!(
        sel_no_shift.0.is_none() && sel_no_shift.1.is_none(),
        "unmodified drag in SGR 1006 mode must NOT create local text selection: {:?}",
        sel_no_shift
    );

    // Drag WITH Shift: bypasses SGR mouse forwarding and performs local text selection!
    h.step_with(
        1.0 / 60.0,
        vec![
            Event::PointerMoved(p_start),
            Event::PointerButton {
                pos: p_start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::SHIFT,
            },
        ],
        Modifiers::SHIFT,
    );
    for i in 1..=8usize {
        let t = i as f32 / 8.0;
        let p = Pos2::new(
            p_start.x + (p_end.x - p_start.x) * t,
            p_start.y + (p_end.y - p_start.y) * t,
        );
        h.step_with(1.0 / 60.0, vec![Event::PointerMoved(p)], Modifiers::SHIFT);
    }
    h.step_with(
        1.0 / 60.0,
        vec![Event::PointerButton {
            pos: p_end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::SHIFT,
        }],
        Modifiers::SHIFT,
    );
    let sel_while_shift = h
        .app
        .pane_ui
        .get(&pid)
        .map(|u| (u.selection_start, u.selection_end))
        .unwrap_or((None, None));
    assert!(
        sel_while_shift.0.is_some() && sel_while_shift.1.is_some(),
        "Shift+drag must create local selection while Shift is held"
    );
    // Releasing Shift on subsequent frames must preserve the completed selection
    h.settle(2);
    let sel_shift = h
        .app
        .pane_ui
        .get(&pid)
        .map(|u| (u.selection_start, u.selection_end))
        .unwrap_or((None, None));
    assert!(
        sel_shift.0.is_some() && sel_shift.1.is_some(),
        "Shift+drag local selection must survive releasing Shift in SGR 1006 mode (was {sel_while_shift:?}, after settle {sel_shift:?})"
    );
}

#[test]
fn p3_f6_landmark_cycle_link_detector_file_preview_and_ctrl_f_full_scrollback_search() {
    let _slot = ConPtySlot::acquire();

    // 1. URL safety & file:line detection + path traversal confinement
    assert!(validate_safe_external_url("https://docs.rs/egui").is_ok());
    assert!(validate_safe_external_url("http://localhost:8080/health").is_ok());
    assert!(validate_safe_external_url("javascript:alert(1)").is_err());
    assert!(validate_safe_external_url("file:///C:/Windows/win.ini").is_err());
    assert!(validate_safe_external_url("ms-msdt:/id").is_err());
    assert!(validate_safe_external_url("https://bad.test/a\nb").is_err());

    let dir = TempDirGuard::new("p3_links");
    let repo = init_temp_git_repo(
        &dir,
        &[(
            "src/demo_target.rs",
            &(1..=25)
                .map(|i| format!("pub fn line_{i}() -> i32 {{ {i} }}"))
                .collect::<Vec<_>>()
                .join("\n"),
        )],
    );
    let repo_str = repo.to_string_lossy().into_owned();

    let links =
        scan_line_links("Compile error at src/demo_target.rs:14:5 and https://example.org/docs");
    assert!(links.iter().any(|l| matches!(
        &l.kind,
        TerminalLinkKind::FileLine { path, line: 14, col: Some(5) } if path == "src/demo_target.rs"
    )));
    assert!(links
        .iter()
        .any(|l| matches!(&l.kind, TerminalLinkKind::Url(u) if u == "https://example.org/docs")));
    assert!(resolve_link_file(&repo_str, "src/demo_target.rs").is_some());
    assert!(
        resolve_link_file(&repo_str, "../../../etc/passwd").is_none(),
        "path traversal outside workspace must be blocked"
    );

    // 2. Ctrl+Click link -> FilePreview modal jump & Ctrl+F Full-Scrollback Search
    let mut h = V32UiHarness::new("p3_nav", 1360.0, 840.0);
    let (pid, sid) = h.spawn_ready_powershell(&repo_str);
    let pane_rect = *h.app.drag_state.last_pane_rects.get(&pid).expect("pane rect");

    // Feed 60 lines into VT100 while holding PowerShell quiet at ReadLine so async PS> prompts
    // never shift row coordinates under parallel load. Keep scrollback depth <= vis_rows.
    let sess = h.app.pty_mgr.get(&sid).expect("session");
    sess.paste_and_submit("Write-Host 'NAV_QUIET'; $null = [Console]::ReadLine()", true);
    assert!(wait_until(Duration::from_secs(5), || {
        sess.extract_clean_transcript(15)
            .iter()
            .any(|l| l.trim() == "NAV_QUIET")
    }));
    std::thread::sleep(Duration::from_millis(50));
    {
        let mut parser = sess.parser.lock().unwrap();
        parser.process(b"\x1b[2J\x1b[H");
        parser.process(b"00_TOP_SCROLLBACK_NEEDLE\r\n");
        for i in 1..=58 {
            parser.process(format!("filler output row {i:02}\r\n").as_bytes());
        }
        parser.process(b"src/demo_target.rs:14 for symbol\r\n");
    }
    h.settle(3);

    // Ctrl+Click rendered file:line link -> opens FilePreview modal at line 14!
    let link_rect = h
        .find_text_rect_in("src/demo_target.rs:14", false, Some(pane_rect))
        .expect("file:line text rendered in terminal pane");
    // Target col ~5 inside `src/demo_target.rs:14` regardless of trailing row width
    let link_pt = Pos2::new((link_rect.left() + 45.0).min(link_rect.right() - 4.0), link_rect.center().y);
    h.step_with(1.0 / 60.0, vec![Event::PointerMoved(link_pt)], Modifiers::CTRL);
    let link_tip_seen = h.find_text_rect_in("Preview/Diff", false, None).is_some();
    h.click_pos(link_pt, Modifiers::CTRL);

    let modal = h
        .app
        .git_ui
        .diff_modal
        .as_ref()
        .unwrap_or_else(|| {
            panic!(
                "Ctrl+Click on file:line link should open FilePreview modal; link_tip_seen={link_tip_seen}, link_rect={link_rect:?}, pane_rect={pane_rect:?}, toast={:?}",
                h.app.toast
            )
        });
    assert!(modal.is_file_preview);
    assert_eq!(modal.target_line, Some(14));
    assert!(
        h.find_text_rect_in("pub fn line_14()", false, None).is_some(),
        "FilePreview modal should display line 14"
    );
    h.press_key(Key::Escape, Modifiers::NONE);
    assert!(h.app.git_ui.diff_modal.is_none());

    // 3. Ctrl+F Full-Scrollback Search beyond viewport rows
    h.click_pos(
        Pos2::new(pane_rect.center().x, pane_rect.bottom() - 30.0),
        Modifiers::NONE,
    );
    h.press_key(Key::F, Modifiers::CTRL);
    assert!(
        h.app.pane_ui.get(&pid).is_some_and(|u| u.search_open),
        "Ctrl+F must open search bar"
    );
    assert_eq!(sess.parser.lock().unwrap().screen().scrollback(), 0);
    h.type_text("00_TOP_SCROLLBACK_NEEDLE");
    let has_1_of_1 = h.find_text_rect_in("1/1", false, None).is_some();
    h.press_key(Key::Enter, Modifiers::NONE);
    let sb_after_enter = sess.parser.lock().unwrap().screen().scrollback();
    let dbg_ui = h.app.pane_ui.get(&pid).map(|u| {
        (
            u.search_query.clone(),
            u.current_match_idx,
            u.search_was_focused,
            has_1_of_1,
        )
    });
    assert!(
        sb_after_enter > 0,
        "Ctrl+F Enter must jump viewport into scrollback beyond active rows; sb_after_enter={sb_after_enter}, ui={dbg_ui:?}"
    );
    h.press_key(Key::Escape, Modifiers::NONE);

    // 4. F6 / Shift+F6 landmark focus cycling out of focused terminal canvas
    let canvas_rect = h
        .ctx
        .viewport(|vp| vp.prev_pass.widgets.get(terminal_canvas_id(&pid)).map(|w| w.rect))
        .expect("canvas rect");
    h.click_pos(canvas_rect.center(), Modifiers::NONE);
    let foc_before = h.ctx.memory(|m| m.focused());
    assert!(h.app.pane_ui.get(&pid).is_some_and(|u| u.terminal_was_focused));
    let mut f6_trace = Vec::new();
    for step in 0..4 {
        h.press_key(Key::F6, Modifiers::NONE);
        f6_trace.push((
            step,
            h.ctx.memory(|m| m.focused()),
            h.app.pane_ui.get(&pid).map(|u| u.terminal_was_focused),
        ));
    }
    assert!(
        f6_trace.iter().any(|(_, fid, tf)| *fid != foc_before || *tf == Some(false)),
        "F6 must cycle landmark focus out of terminal: foc_before={foc_before:?}, trace={f6_trace:?}"
    );
    h.press_key(Key::F6, Modifiers::SHIFT);
}

// ===========================================================================
// UPGRADE 4: Thread Mode & Semantic Blocks
// ===========================================================================

#[test]
fn p4_thread_parser_syntax_highlighting_and_thread_ui_draft_collapse_and_handoff() {
    let _slot = ConPtySlot::acquire();

    // 1. thread_parser semantic block parsing
    let lines: Vec<String> = vec![
        "Investigating workspace files now.".into(),
        "● Read(src/main.rs)".into(),
        "  12: fn main() {}".into(),
        "```rust".into(),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }".into(),
        "```".into(),
        "@@ -1,2 +1,2 @@".into(),
        "-old_val".into(),
        "+new_val".into(),
        "```python".into(),
        "def unclosed_tail(): pass".into(),
    ];
    let blocks = parse_transcript_blocks(&lines);
    assert!(
        blocks.iter().any(|b| matches!(b, ThreadBlock::ToolCall { .. })),
        "expected ToolCall block in {blocks:?}"
    );
    assert!(blocks
        .iter()
        .any(|b| matches!(b, ThreadBlock::CodeFence { lang, .. } if lang == "rust")));
    assert!(blocks.iter().any(|b| matches!(b, ThreadBlock::DiffBlock { .. })));
    assert!(blocks
        .iter()
        .any(|b| matches!(b, ThreadBlock::CodeFence { lang, .. } if lang == "python")));

    // 2. syntax highlighting across languages & edge cases
    let p = palette();
    assert_eq!(detect_lang_from_path("lib.rs"), "rust");
    assert_eq!(detect_lang_from_path("app.tsx"), "typescript");
    assert_eq!(detect_lang_from_path("script.py"), "python");
    let rs_spans = highlight_line_spans(r#"let s = "esc\"quote"; // comment 42"#, "rust", &p);
    assert!(!rs_spans.is_empty());
    let font = egui::FontId::monospace(13.0);
    let job = highlight_line_to_job("   ", "unknown", &p, font.clone());
    assert_eq!(job.text, "   ");
    let huge = "x".repeat(4096);
    let _long_job = highlight_line_to_job(&huge, "rust", &p, font);

    // 3. Thread UI workflow: collapsible tool card, per-pane draft preservation, OpenHandoff
    let mut h = V32UiHarness::new("p4_thread", 1360.0, 860.0);
    let work = h._owned_dir.as_ref().unwrap().str_path();
    let (p1, s1) = h.spawn_ready_powershell(&work);
    let (p2, _s2) = h
        .app
        .spawn_pane_in_workspace(
            None,
            AgentType::Custom,
            None,
            &work,
            Some(p1.clone()),
            vec![],
            SplitDirection::Vertical,
        )
        .expect("spawn p2");
    h.settle(2);

    {
        let sess1 = h.app.pty_mgr.get(&s1).unwrap();
        sess1.paste_and_submit(
            "Write-Output ([char]0x25CF + ' Read(Cargo.toml)'); Write-Output '  name = \"Aqro\"'; Write-Output '```rust'; Write-Output 'let demo = 7;'; Write-Output '```'; Write-Output 'THREAD_BLOCK_DONE'",
            true,
        );
        assert!(wait_until(Duration::from_secs(6), || {
            sess1
                .extract_clean_transcript(40)
                .iter()
                .any(|l| l.trim() == "THREAD_BLOCK_DONE")
        }));
    }
    h.click_text("Thread", true, Some(h.header_region()));
    assert_eq!(h.app.mode, WorkspaceMode::Thread);
    h.app.ws_mgr.focus_pane(&p1);
    h.settle(3);

    // Collapsible tool card toggle
    assert!(
        h.find_text_rect_in("Read", false, None).is_some(),
        "tool call block should render in Thread view"
    );
    h.click_text("Cargo.toml", false, None);
    assert!(
        !h.app.thread_ui.collapsed_tools.is_empty(),
        "clicking tool card header must toggle collapsed_tools"
    );

    // Per-session draft preservation across pane switches (p1 -> p2 -> p1)
    h.app.thread_ui.composer_input = "Draft for pane ONE".into();
    h.settle(1);
    h.app.ws_mgr.focus_pane(&p2);
    h.settle(2);
    assert!(
        h.app.thread_ui.composer_input.is_empty(),
        "switching to p2 should clear p1's draft from active composer"
    );
    h.app.thread_ui.composer_input = "Draft for pane TWO".into();
    h.settle(1);
    h.app.ws_mgr.focus_pane(&p1);
    h.settle(2);
    assert_eq!(
        h.app.thread_ui.composer_input, "Draft for pane ONE",
        "returning to p1 must restore p1's preserved draft"
    );

    // OpenHandoff button in Thread view
    h.click_text("Hand Off", false, None);
    assert!(h.app.handoff_modal.open, "Hand Off button must open Handoff modal");
}

// ===========================================================================
// UPGRADE 5: Omni-Spotlight Launcher & Frecency
// ===========================================================================

#[test]
fn p5_omni_spotlight_nucleo_fuzzy_frecency_persistence_and_dispatch() {
    let dir = TempDirGuard::new("p5_frecency");
    {
        let mut tm = TaskBoardManager::with_dir(dir.path().to_path_buf());
        for _ in 0..5 {
            tm.record_frecency("cmd:audit");
        }
        tm.record_frecency("cmd:theme");
        assert!(tm.frecency_bonus("cmd:audit") > tm.frecency_bonus("cmd:theme"));
    }
    let tm_reloaded = TaskBoardManager::with_dir(dir.path().to_path_buf());
    assert!(
        tm_reloaded.frecency_bonus("cmd:audit") > tm_reloaded.frecency_bonus("cmd:theme"),
        "frecency scores must persist across TaskBoardManager restarts"
    );

    let mut h = V32UiHarness::new("p5_spotlight", 1320.0, 820.0);
    h.press_key(Key::K, Modifiers::CTRL);
    assert!(h.app.palette_ui.open);
    h.press_key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.palette_ui.open);

    h.press_key(Key::P, Modifiers::CTRL | Modifiers::SHIFT);
    assert!(h.app.palette_ui.open, "Ctrl+Shift+P must open Omni-Spotlight");

    // Fuzzy query -> Audit Log -> Enter dispatches & opens Audit modal
    h.type_text("Audit Log");
    let before_frec = h.app.task_mgr.frecency_bonus("cmd:Open Security Audit Log");
    h.press_key(Key::Enter, Modifiers::NONE);
    assert!(h.app.audit_modal.open, "Spotlight dispatch should open Audit Log modal");
    assert!(
        h.app.task_mgr.frecency_bonus("cmd:Open Security Audit Log") >= before_frec,
        "dispatched command should record frecency"
    );
    h.press_key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.audit_modal.open);

    // Dispatch navigation into Board mode
    h.press_key(Key::F1, Modifiers::NONE);
    assert!(h.app.palette_ui.open);
    h.type_text("Kanban Board");
    h.press_key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.app.mode, WorkspaceMode::Board);
}

// ===========================================================================
// UPGRADE 6: Kanban Workflow Engine & Board Upgrades
// ===========================================================================

#[test]
fn p6_kanban_dnd_click_preservation_drawer_thread_and_shipped_safety_prompt() {
    let _slot = ConPtySlot::acquire();
    let mut h = V32UiHarness::new("p6_kanban", 1380.0, 860.0);
    let repo = init_temp_git_repo(
        h._owned_dir.as_ref().unwrap(),
        &[("lib.rs", "pub fn init() {}\n")],
    );
    let repo_str = repo.to_string_lossy().into_owned();

    let (wt_path, wt_branch) =
        provision_git_worktree_from(&repo_str, "feat/dirty-ship", Some("main"))
            .expect("provision worktree");
    std::fs::write(Path::new(&wt_path).join("lib.rs"), "pub fn init() { let x = 1; }\n")
        .expect("modify worktree file");

    let (_pid, _sid) = h.spawn_ready_powershell(&repo_str);

    // Clear starter tasks so only our test card exists on the Board
    h.app.task_mgr.tasks.clear();
    let task = h.app.task_mgr.add_task(
        "Implement Dirty Worktree Guard",
        "Verify shipped modal",
        AgentType::Claude,
        true,
    );
    let tid = task.id.clone();
    let checklist = vec![AcceptanceItem {
        text: "Verify uncommitted safety check".into(),
        done: false,
    }];
    h.app.task_mgr.update_task_details(
        &tid,
        "Implement Dirty Worktree Guard",
        "Verify shipped modal",
        AgentType::Claude,
        true,
        TaskPriority::Normal,
        vec!["qa".into()],
        checklist,
        Some("main".into()),
    );
    if let Some(t) = h.app.task_mgr.tasks.iter_mut().find(|t| t.id == tid) {
        t.worktree_path = Some(wt_path.clone());
        t.worktree_branch = Some(wt_branch);
    }

    h.click_text("Board", true, Some(h.header_region()));
    assert_eq!(h.app.mode, WorkspaceMode::Board);
    h.settle(3);

    // 1. Click preservation on card "✎" edit button AND card body -> Card Detail Drawer
    h.click_text("✎", true, None);
    assert_eq!(
        h.app.board_ui.editing_task_id.as_deref(),
        Some(tid.as_str()),
        "clicking ✎ on draggable card must open Edit Task modal"
    );
    h.click_text("Cancel", true, None);
    h.click_text("Implement Dirty Worktree Guard", false, None);
    assert_eq!(
        h.app.board_ui.selected_task_id.as_deref(),
        Some(tid.as_str()),
        "clicking card body must open Card Detail Drawer"
    );

    let cur = h.app.task_mgr.tasks.iter().find(|t| t.id == tid).unwrap().clone();
    h.app.task_mgr.update_task_details(
        &tid,
        &cur.title,
        &cur.brief,
        cur.agent,
        cur.isolate_worktree,
        TaskPriority::Urgent,
        vec!["qa".into(), "security".into()],
        cur.checklist,
        cur.base_branch,
    );
    h.app.task_mgr.toggle_checklist_item(&tid, 0);
    h.app.board_ui.selected_task_id = None;
    h.settle(2);
    let updated = h.app.task_mgr.tasks.iter().find(|t| t.id == tid).unwrap();
    assert_eq!(updated.priority, TaskPriority::Urgent);
    assert!(updated.checklist[0].done);
    assert_eq!(updated.tags, vec!["qa", "security"]);

    // 2. Drag & Drop card from BACKLOG to IN PROGRESS
    let card_rect = h
        .find_text_rect_in("Implement Dirty Worktree Guard", false, None)
        .expect("card rect in BACKLOG");
    let in_prog_hdr = h
        .find_text_rect_in("IN PROGRESS", false, None)
        .expect("IN PROGRESS column header");
    h.drag_with_mods(
        card_rect.center(),
        Pos2::new(in_prog_hdr.center().x, in_prog_hdr.bottom() + 90.0),
        Modifiers::NONE,
    );
    assert_eq!(
        h.app.task_mgr.tasks.iter().find(|t| t.id == tid).unwrap().status,
        KanbanStatus::InProgress,
        "DnD must move card from BACKLOG to IN PROGRESS"
    );

    // 3. Advance card IN PROGRESS -> NEEDS REVIEW -> SHIPPED and verify dirty worktree safety prompt!
    h.click_text("→", true, None);
    assert_eq!(
        h.app.task_mgr.tasks.iter().find(|t| t.id == tid).unwrap().status,
        KanbanStatus::Review
    );
    h.click_text("→", true, None);
    assert_eq!(
        h.app.task_mgr.tasks.iter().find(|t| t.id == tid).unwrap().status,
        KanbanStatus::Done
    );

    let prompted = h.wait_for_git_events(Duration::from_secs(6), |harness| {
        harness.app.shipped_cleanup_confirm.is_some()
    });
    assert!(
        prompted,
        "moving dirty-worktree task into SHIPPED must trigger InspectWorktreeSafety modal"
    );
    h.settle(2);
    let confirm = h.app.shipped_cleanup_confirm.as_ref().unwrap();
    assert!(confirm.dirty_count > 0, "expected dirty_count > 0 for modified worktree");
    assert!(
        h.find_text_rect_in("Keep Worktree", false, None).is_some()
            || h.find_text_rect_in("Uncommitted", false, None).is_some()
            || h.find_text_rect_in("Remove Worktree", false, None).is_some(),
        "safety confirmation modal must render action buttons"
    );
    assert!(
        Path::new(&wt_path).exists(),
        "dirty worktree must NOT be deleted before confirmation"
    );
}

// ===========================================================================
// UPGRADE 7: Diff Studio & Git Lifecycle
// ===========================================================================

#[test]
fn p7_diff_studio_split_partial_hunk_review_worktree_merge_and_collisions() {
    let dir = TempDirGuard::new("p7_diff_git");
    let mut initial_lines = Vec::new();
    for i in 1..=45 {
        initial_lines.push(format!("fn step_{i}() {{ let val_{i} = {i}; }}"));
    }
    let repo = init_temp_git_repo(
        &dir,
        &[
            ("alpha.rs", &(initial_lines.join("\n") + "\n")),
            ("shared.rs", "pub fn shared() -> i32 { 1 }\n"),
        ],
    );
    let repo_str = repo.to_string_lossy().into_owned();

    // Modify alpha.rs at TWO widely separated locations -> 2 distinct hunks
    let mut modified = initial_lines;
    modified[2] = "fn step_3() { let val_3 = 333; }".into();
    modified[39] = "fn step_40() { let val_40 = 4040; }".into();
    std::fs::write(repo.join("alpha.rs"), modified.join("\n") + "\n")
        .expect("write modified alpha.rs");

    let raw_diff = run_git_cli(&repo, &["diff", "--", "alpha.rs"]);
    let parsed_doc = parse_unified_diff(&raw_diff, Some("alpha.rs"));
    assert_eq!(parsed_doc.files.len(), 1);
    let file_diff = &parsed_doc.files[0];
    assert_eq!(file_diff.hunks.len(), 2, "expected 2 hunks in alpha.rs diff");

    // 1. Partial hunk staging via build_partial_hunk_patch + git apply --cached
    let hunk0 = &file_diff.hunks[0];
    let patch_hunk_0 = build_partial_hunk_patch(
        &file_diff.file_header,
        &hunk0.header,
        &hunk0.raw_lines,
        false,
    )
    .expect("patch for hunk 0");
    let patch_file = dir.path().join("hunk0.patch");
    std::fs::write(&patch_file, &patch_hunk_0).expect("write patch");
    run_git_cli(
        &repo,
        &["apply", "--unidiff-zero", "--cached", patch_file.to_str().expect("patch utf8")],
    );

    let staged_diff = run_git_cli(&repo, &["diff", "--cached", "--", "alpha.rs"]);
    let unstaged_diff = run_git_cli(&repo, &["diff", "--", "alpha.rs"]);
    assert!(staged_diff.contains("val_3 = 333") && !staged_diff.contains("val_40 = 4040"));
    assert!(unstaged_diff.contains("val_40 = 4040") && !unstaged_diff.contains("val_3 = 333"));

    run_git_cli(&repo, &["reset", "HEAD", "--", "alpha.rs"]);
    run_git_cli(&repo, &["checkout", "--", "alpha.rs"]);

    // 2. UI DiffStudio Split vs Unified toggle, Inline Comments + SendReview formatting
    let mut modal = DiffModalState::from_diff(
        repo_str.clone(),
        "alpha.rs".into(),
        Some("alpha.rs".into()),
        raw_diff.clone(),
        false,
    );
    modal.view_mode = DiffViewMode::Split;
    modal.comments.push(InlineComment {
        id: "c1".into(),
        file_path: "alpha.rs".into(),
        line_no: 40,
        excerpt: "let val_40 = 4040;".into(),
        body: "Use named constant instead of 4040".into(),
    });
    let review_payload = format_review_payload("Review alpha.rs", &modal.comments);
    assert!(
        review_payload.contains("alpha.rs") && review_payload.contains("40"),
        "unexpected review_payload: {review_payload}"
    );
    assert!(review_payload.contains("Use named constant instead of 4040"));

    let ctx = Context::default();
    ctx.set_fonts(egui::FontDefinitions::default());
    let mut git_ui = crate::ui::drawers::GitUiState {
        diff_modal: Some(modal),
        ..Default::default()
    };
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            ..Default::default()
        },
        |c| {
            let _ = render_diff_studio(c, &repo_str, &mut git_ui);
        },
    );

    // 3. Two worktrees colliding on shared.rs + WorktreeDiffVsBase + MergeWorktree
    let (wt_a, branch_a) = provision_git_worktree_from(&repo_str, "feat/wt-a", Some("main")).expect("wt-a");
    let (wt_b, _branch_b) = provision_git_worktree_from(&repo_str, "feat/wt-b", Some("main")).expect("wt-b");
    std::fs::write(Path::new(&wt_a).join("shared.rs"), "pub fn shared() -> i32 { 10 }\n").unwrap();
    std::fs::write(Path::new(&wt_b).join("shared.rs"), "pub fn shared() -> i32 { 20 }\n").unwrap();

    let report = scan_fleet_collisions(&[wt_a.clone(), wt_b.clone()]);
    assert!(
        !report.shared_cwds.is_empty() || !report.collisions_by_cwd.is_empty(),
        "ScanFleetCollisions must flag shared.rs modified across both worktrees"
    );

    // Clean wt-b so merge from wt-a into main applies cleanly via AqroApp's GitWorker
    std::fs::write(Path::new(&wt_b).join("shared.rs"), "pub fn shared() -> i32 { 1 }\n").unwrap();
    run_git_cli(Path::new(&wt_a), &["add", "shared.rs"]);
    run_git_cli(Path::new(&wt_a), &["commit", "-m", "update shared from wt-a"]);

    let mut h_git = V32UiHarness::new("p7_git_worker", 1280.0, 820.0);
    h_git.app.git_worker.send(GitRequest::WorktreeDiffVsBase {
        cwd: wt_a.clone(),
        base_branch: "main".into(),
    });
    let got_base_diff = h_git.wait_for_git_events(Duration::from_secs(6), |harness| {
        harness
            .app
            .git_ui
            .diff_modal
            .as_ref()
            .is_some_and(|m| m.diff.contains("10"))
    });
    assert!(got_base_diff, "WorktreeDiffVsBase must open diff vs main");
    h_git.app.git_ui.diff_modal = None;

    h_git.app.git_worker.send(GitRequest::MergeWorktree {
        cwd: repo_str.clone(),
        worktree_path: wt_a.clone(),
        branch: branch_a.clone(),
        base_branch: "main".into(),
        squash: false,
    });
    let merged = h_git.wait_for_git_events(Duration::from_secs(6), |harness| {
        harness
            .app
            .toast
            .as_ref()
            .is_some_and(|(m, is_err, _)| !*is_err && m.contains(&branch_a))
            || std::fs::read_to_string(repo.join("shared.rs"))
                .map(|s| s.contains("10"))
                .unwrap_or(false)
    });
    assert!(merged, "MergeWorktree must cleanly merge feat/wt-a into main");
    assert!(
        std::fs::read_to_string(repo.join("shared.rs"))
            .unwrap()
            .contains("10"),
        "main repo must now contain merged shared.rs change"
    );
}

// ===========================================================================
// UPGRADE 8: Security Guardrails & Hash-Chained Audit
// ===========================================================================

#[test]
fn p8_security_guardrails_risk_matrix_two_step_ui_approve_and_audit_hash_chain() {
    let _slot = ConPtySlot::acquire();

    // 1. evaluate_command_risk across Low, Medium, High, Critical + policy enforcement
    let low = evaluate_command_risk("git status", ExecutionPolicy::Guarded);
    assert_eq!(low.level, RiskLevel::Low);
    assert!(!low.should_block(ExecutionPolicy::Guarded));

    let med = evaluate_command_risk("git push origin main", ExecutionPolicy::Guarded);
    assert_eq!(med.level, RiskLevel::Medium);
    assert!(med.requires_confirmation(ExecutionPolicy::Guarded));
    assert!(!med.should_block(ExecutionPolicy::Guarded));

    let high = evaluate_command_risk("git push --force origin main", ExecutionPolicy::Guarded);
    assert_eq!(high.level, RiskLevel::High);
    assert!(high.should_block(ExecutionPolicy::Guarded));
    assert!(!high.should_block(ExecutionPolicy::Unrestricted));

    let crit = evaluate_command_risk("rm -rf /", ExecutionPolicy::Unrestricted);
    assert_eq!(crit.level, RiskLevel::Critical);
    assert!(crit.should_block(ExecutionPolicy::Guarded));
    assert!(crit.should_block(ExecutionPolicy::Unrestricted));

    // 2. AuditLogger SHA-256 hash chain, secret redaction, tamper detection
    let dir = TempDirGuard::new("p8_audit");
    let raw_secret = "sk-proj-secret1234567890abcdefghijklmnop";
    let ghp_secret = "ghp_abcdefghijklmnopqrstuvwxyz12345678";
    let redacted = redact_secrets(&format!("token={raw_secret} pat={ghp_secret}"));
    assert!(!redacted.contains(raw_secret));
    assert!(!redacted.contains(ghp_secret));

    let logger = AuditLogger::with_dir(dir.path().to_path_buf());
    logger.log(
        AuditEventKind::PromptDispatch,
        "Claude",
        dir.str_path(),
        RiskLevel::Low,
        ExecutionPolicy::Guarded,
        format!("Sent token {raw_secret}"),
    );
    logger.log(
        AuditEventKind::PolicyBlock,
        "Codex",
        dir.str_path(),
        RiskLevel::Critical,
        ExecutionPolicy::Guarded,
        format!("Blocked rm -rf / with {ghp_secret}"),
    );
    logger.flush();
    assert!(logger.verify_integrity(), "fresh hash chain must verify cleanly");
    let jsonl = logger.export_jsonl().expect("export jsonl");
    assert!(!jsonl.contains(raw_secret), "raw sk secret must be redacted");
    assert!(!jsonl.contains(ghp_secret), "raw ghp secret must be redacted");

    // load_recent returns newest-first; reverse to verify chronological hash chain
    let mut recent_chrono = logger.load_recent(10);
    recent_chrono.reverse();
    assert!(verify_chain(&recent_chrono));

    let jsonl_file = std::fs::read_dir(logger.audit_dir())
        .unwrap()
        .flatten()
        .find(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .expect("jsonl audit file")
        .path();
    let orig = std::fs::read_to_string(&jsonl_file).unwrap();
    let tampered = orig.replacen("Sent token", "Evil token", 1);
    assert_ne!(orig, tampered, "tamper edit must modify JSONL file");
    std::fs::write(&jsonl_file, tampered).unwrap();
    assert!(
        !logger.verify_integrity(),
        "AuditLogger::verify_integrity must detect JSONL tampering"
    );

    // 3. UI 2-step risky approve confirmation + Alt+A Audit Log modal filtering (no OS FileDialog!)
    // Use a High-risk command (`git push --force`) because tiling_grid's 2-step "⚠ Risky Approve"
    // arms for High | Critical; under Unrestricted High passes confirm -> QuickApprove, and under Guarded logs PolicyBlock.
    let risky_cmd = "git push --force origin feat";
    assert_eq!(
        evaluate_command_risk(risky_cmd, ExecutionPolicy::Guarded).level,
        RiskLevel::High
    );
    let mut h = V32UiHarness::new("p8_ui", 1360.0, 840.0);
    let work = h._owned_dir.as_ref().unwrap().str_path();
    let (pid, sid) = h.spawn_ready_powershell(&work);
    // Test under Unrestricted so Step 2 confirms and sends `y\r` + logs QuickApprove
    if let Some(pn) = h.app.ws_mgr.active_mut().panes.get_mut(&pid) {
        pn.policy = ExecutionPolicy::Unrestricted;
    }
    {
        let sess = h.app.pty_mgr.get(&sid).unwrap();
        sess.paste_and_submit(
            &format!("Write-Host '{risky_cmd}'; Write-Host 'Allow? (y/n)'; $ans = [Console]::ReadLine(); Write-Host ('P8_REPLY:' + $ans)"),
            true,
        );
        assert!(wait_until(Duration::from_secs(6), || {
            sess.activity_state(false) == crate::types::AgentActivityState::NeedsYou
                && sess.prompt_preview_snippet().contains(risky_cmd)
        }));
    }
    h.settle(3);
    let risky_rect = h
        .find_text_rect_in("Risky Approve", false, None)
        .or_else(|| h.find_text_rect_in("⚠ y", false, None))
        .expect("NeedsYou risky prompt must display 2-step Risky Approve button");
    let mut hits = Vec::new();
    let rpt = risky_rect.center();
    h.ctx.viewport(|vp| {
        for (l, rects) in vp.prev_pass.widgets.layers() {
            for w in rects {
                if w.interact_rect.contains(rpt) {
                    hits.push(format!("{:?}:{:?}:{:?}:en={}", l.order, w.id, w.interact_rect, w.enabled));
                }
            }
        }
    });
    h.click_pos(rpt, Modifiers::NONE);
    let act_after = h.app.pty_mgr.get(&sid).unwrap().activity_state(false);
    let p_ui_dbg = h.app.pane_ui.get(&pid).map(|u| u.risky_approve_armed_sig.clone());
    let has_confirm = h.find_text_rect_in("Confirm", false, None).is_some();
    assert!(
        p_ui_dbg.as_ref().is_some_and(|x| x.is_some()),
        "Step 1 click must arm risky_approve_armed_sig: rect={risky_rect:?}, layer_at={:?}, hits={hits:?}, act={act_after:?}, armed={p_ui_dbg:?}, has_confirm={has_confirm}, snippet={:?}",
        h.ctx.layer_id_at(rpt),
        h.app.pty_mgr.get(&sid).unwrap().prompt_preview_snippet()
    );
    assert!(
        h.find_text_rect_in("Confirm", false, None).is_some(),
        "Step 2 Confirm button must appear after Step 1"
    );
    h.click_text("Confirm", false, None);
    assert!(
        wait_until(Duration::from_secs(5), || {
            h.app
                .pty_mgr
                .get(&sid)
                .unwrap()
                .extract_clean_transcript(30)
                .iter()
                .any(|l| l.contains("P8_REPLY:y"))
        }),
        "Step 2 Confirm must send y\\r to session"
    );

    h.press_key(Key::A, Modifiers::ALT);
    assert!(h.app.audit_modal.open);
    h.app.audit_modal.search_query = "QuickApprove".into();
    h.settle(2);
    h.press_key(Key::Escape, Modifiers::NONE);
    assert!(!h.app.audit_modal.open);
}

// ===========================================================================
// UPGRADE 9: Ecosystem Depth (Prompts, Profiles, Skills, Handoff)
// ===========================================================================

#[test]
fn p9_prompts_profiles_isolation_skills_project_sync_and_handoff_modal() {
    let _slot = ConPtySlot::acquire();
    let dir = TempDirGuard::new("p9_eco");
    let home = dir.path().join("home");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/secret.txt"), "ALLOWED_CONTENT").unwrap();
    std::fs::write(dir.path().join("outside.txt"), "FORBIDDEN_OUTSIDE").unwrap();

    // 1. PromptTemplateEngine: placeholders, single-pass non-recursive, path confinement, tokens
    let tokens = parse_placeholders("Branch={{branch}} Cwd={{cwd}} File={{file:src/secret.txt}}");
    let tokens_dbg = format!("{tokens:?}");
    assert!(tokens_dbg.contains("Branch"));
    assert!(tokens_dbg.contains("src/secret.txt"));

    let ctx = PromptContext {
        cwd: project.to_string_lossy().into_owned(),
        // Non-recursive: branch value embeds another placeholder that must NOT be expanded
        branch: "feat/{{file:src/secret.txt}}".into(),
        ..Default::default()
    };
    let rendered = render_template(
        "B={{branch}} F={{file:src/secret.txt}} ESC={{file:../outside.txt}}",
        &ctx,
    );
    assert!(
        rendered.contains("B=feat/{{file:src/secret.txt}}"),
        "substitution MUST be single-pass and non-recursive: {rendered}"
    );
    assert!(rendered.contains("ALLOWED_CONTENT"));
    assert!(
        !rendered.contains("FORBIDDEN_OUTSIDE"),
        "path escape {{file:../outside.txt}} must stay confined inside cwd"
    );
    assert!(prompt_estimate_tokens("hello world test prompt") >= 4);
    let _pm_vault = PromptVaultManager::with_dir(home.clone());

    // 2. ProfileManager::update + isolated credential scrubbing (NEVER OS keyring!)
    let mut prof_mgr = ProfileManager::with_dir(home.clone());
    assert!(!prof_mgr.uses_keyring(), "tests with_dir must disable OS keyring");
    let created = prof_mgr
        .create(AgentType::Claude, "work-profile", "Work Profile", "desc", HashMap::new())
        .expect("create profile");
    let mut secrets = HashMap::new();
    secrets.insert("CUSTOM_API_TOKEN".into(), "supersecret999".into());
    let updated = prof_mgr
        .update(
            &created.id,
            "Work-Updated",
            HashMap::from([("MODEL_ENV".into(), "1".into())]),
            secrets,
            Some("claude-sonnet-4-5".into()),
            vec!["--verbose".into()],
            true,
        )
        .expect("update profile");
    assert_eq!(updated.name, "Work-Updated");
    assert_eq!(
        prof_mgr.resolved_launch_args(Some(&updated.id)),
        vec![
            "--model".to_string(),
            "claude-sonnet-4-5".to_string(),
            "--verbose".to_string()
        ]
    );
    let redacted_env = prof_mgr.inspect_resolved_env_redacted(Some(&updated.id));
    let secret_entry = redacted_env
        .iter()
        .find(|(k, _, _)| k == "CUSTOM_API_TOKEN")
        .expect("redacted secret entry");
    assert!(!secret_entry.1.contains("supersecret999"), "secret must be masked");
    assert!(secret_entry.2, "secret entry must be flagged as secret");

    let host_env = HashMap::from([
        ("ANTHROPIC_API_KEY".into(), "host-anthropic-secret".into()),
        ("GITHUB_TOKEN".into(), "host-gh-secret".into()),
        ("PATH".into(), "C:\\Windows\\System32".into()),
    ]);
    let scoped = prof_mgr.scoped_env_with_base(Some(&updated.id), host_env);
    assert!(!scoped.contains_key("ANTHROPIC_API_KEY"), "host key must be scrubbed");
    assert!(!scoped.contains_key("GITHUB_TOKEN"), "host token must be scrubbed");
    assert_eq!(scoped.get("CUSTOM_API_TOKEN").map(String::as_str), Some("supersecret999"));
    assert!(
        scoped.contains_key("CLAUDE_CONFIG_DIR"),
        "Claude isolated profile must scope CLAUDE_CONFIG_DIR, got keys: {:?}",
        scoped.keys().collect::<Vec<_>>()
    );

    // 3. SkillLibrary ecosystem scan across .codex, .gemini, .aider + ProjectSync UI
    assert!(SKILL_ECOSYSTEMS.len() >= 6);
    assert_eq!(ecosystem_root_for_agent(AgentType::Codex), ".codex");
    assert_eq!(ecosystem_root_for_agent(AgentType::Gemini), ".gemini");
    assert_eq!(ecosystem_root_for_agent(AgentType::Aider), ".aider");
    assert!(skill_estimate_tokens("# Skill title\nFollow rules.") >= 4);

    let codex_skill = project.join(".codex/skills/review-checklist/SKILL.md");
    std::fs::create_dir_all(codex_skill.parent().unwrap()).unwrap();
    std::fs::write(&codex_skill, "# Review Checklist\nAlways check diff hunks.\n").unwrap();

    let mut lib = SkillLibrary::with_dir(home.clone());
    let records = lib.scan_project_skills(&project.to_string_lossy());
    assert!(records.iter().any(|r| r.slug == "review-checklist"));
    lib.import_project_skill_to_vault(&project.to_string_lossy(), "review-checklist")
        .expect("import project skill to vault");
    lib.sync_skill_across_ecosystems(
        &project.to_string_lossy(),
        "review-checklist",
        &[AgentType::Gemini, AgentType::Aider],
    )
    .expect("sync across Gemini and Aider");
    assert!(project.join(".gemini/skills/review-checklist/SKILL.md").exists());
    assert!(project.join(".aider/skills/review-checklist/SKILL.md").exists());

    // 4. UI Skill Modal ProjectSync tab & Cross-Agent Handoff Modal spawn
    let mut h = V32UiHarness::new_at_home(home, 1360.0, 860.0);
    let proj_str = project.to_string_lossy().into_owned();
    let (_p1, _s1) = h.spawn_ready_powershell(&proj_str);

    h.press_key(Key::S, Modifiers::ALT);
    assert!(h.app.skill_modal.open);
    h.click_text("Project Sync", false, None);
    assert!(matches!(h.app.skill_modal.tab, SkillModalTab::ProjectSync));
    h.press_key(Key::Escape, Modifiers::NONE);

    // Open Cross-Agent Context Handoff modal via Thread view button & spawn target pane
    h.click_text("Thread", true, Some(h.header_region()));
    h.click_text("Hand Off", false, None);
    assert!(h.app.handoff_modal.open);
    h.click_text("Spawn Isolated Teammate", false, None);
    // Uncheck worktree isolation if enabled so non-git temp project spawns synchronously
    if h.app.handoff_modal.isolate_worktree {
        h.click_text("Isolate teammate in dedicated Git Worktree", false, None);
    }
    let pane_count_before = h.app.ws_mgr.active().panes.len();
    h.click_text("↪ Send Handoff", false, None);
    assert!(!h.app.handoff_modal.open);
    assert_eq!(
        h.app.ws_mgr.active().panes.len(),
        pane_count_before + 1,
        "Handoff spawn must create target pane (toast={:?})",
        h.app.toast
    );
}

// ===========================================================================
// UPGRADE 10: Accessibility, 5-Theme Parity & 2D Spatial Tiling
// ===========================================================================

#[test]
fn p10_accessibility_five_themes_wcag_and_2d_spatial_tiling() {
    let _theme_guard = ThemeGlobalGuard::acquire();
    let _slot = ConPtySlot::acquire();

    // 1. All 5 themes WCAG contrast verification
    assert_eq!(ThemePreset::ALL.len(), 5);
    for preset in ThemePreset::ALL {
        assert!(!preset.label().is_empty());
        set_active_theme_preset(preset);
        let p = palette();
        let fg_bg = wcag_contrast_ratio(p.fg_primary, p.bg_base);
        let sec_surf = wcag_contrast_ratio(p.fg_secondary, p.bg_surface);
        assert!(
            fg_bg >= 4.5,
            "Theme {:?} primary text contrast {fg_bg:.2} must meet WCAG AA >= 4.5",
            preset
        );
        assert!(
            sec_surf >= 3.0,
            "Theme {:?} secondary contrast {sec_surf:.2} must be legible",
            preset
        );
        if preset == ThemePreset::HighContrastDark {
            assert!(
                fg_bg >= 7.0,
                "HighContrastDark must meet WCAG AAA >= 7.0, got {fg_bg:.2}"
            );
        }
    }
    set_active_theme_preset(ThemePreset::AqroReserve);

    // Cycle all 5 themes in UI via Alt+T cleanly + exercise paint_focus_ring
    let mut h = V32UiHarness::new("p10_theme_tiling", 1360.0, 860.0);
    let mut visited = vec![h.app.theme];
    for _ in 0..5 {
        h.press_key(Key::T, Modifiers::ALT);
        visited.push(h.app.theme);
    }
    assert_eq!(visited.first(), visited.last(), "5 Alt+T presses must wrap cleanly");
    for preset in ThemePreset::ALL {
        assert!(visited.contains(&preset), "theme cycling missed {:?}", preset);
    }

    let ctx_probe = Context::default();
    let _ = ctx_probe.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            ..Default::default()
        },
        |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let resp = ui.button("Focus Target");
                paint_focus_ring(ui, resp.rect, 6, &resp);
            });
        },
    );

    // 2. 2D Geometric Tiling: navigate_focus_dir, swap_active_dir, resize_active_split clamping
    let mut wm = WorkspaceManager::new();
    let dir = TempDirGuard::new("p10_wm");
    let cwd = dir.str_path();
    let p_tl = wm.insert_pane_into_workspace(
        None,
        "s-tl".into(),
        AgentType::Custom,
        "TL".into(),
        None,
        None,
        cwd.clone(),
        vec![],
        SplitDirection::Vertical,
    );
    let p_tr = wm.insert_pane_into_workspace(
        None,
        "s-tr".into(),
        AgentType::Custom,
        "TR".into(),
        None,
        None,
        cwd.clone(),
        vec![],
        SplitDirection::Vertical,
    );
    let p_bl = wm.insert_pane_into_workspace(
        None,
        "s-bl".into(),
        AgentType::Custom,
        "BL".into(),
        None,
        None,
        cwd.clone(),
        vec![],
        SplitDirection::Horizontal,
    );
    let p_br = wm.insert_pane_into_workspace(
        None,
        "s-br".into(),
        AgentType::Custom,
        "BR".into(),
        None,
        None,
        cwd,
        vec![],
        SplitDirection::Horizontal,
    );

    wm.last_pane_rects.insert(
        p_tl.clone(),
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(500.0, 400.0)),
    );
    wm.last_pane_rects.insert(
        p_tr.clone(),
        Rect::from_min_max(Pos2::new(500.0, 0.0), Pos2::new(1000.0, 400.0)),
    );
    wm.last_pane_rects.insert(
        p_bl.clone(),
        Rect::from_min_max(Pos2::new(0.0, 400.0), Pos2::new(500.0, 800.0)),
    );
    wm.last_pane_rects.insert(
        p_br.clone(),
        Rect::from_min_max(Pos2::new(500.0, 400.0), Pos2::new(1000.0, 800.0)),
    );

    wm.focus_pane(&p_tl);
    assert_eq!(wm.navigate_focus_dir(CardinalDir::Right).as_deref(), Some(p_tr.as_str()));
    assert_eq!(wm.navigate_focus_dir(CardinalDir::Down).as_deref(), Some(p_br.as_str()));
    assert_eq!(wm.navigate_focus_dir(CardinalDir::Left).as_deref(), Some(p_bl.as_str()));
    assert_eq!(wm.navigate_focus_dir(CardinalDir::Up).as_deref(), Some(p_tl.as_str()));

    assert!(wm.swap_active_dir(CardinalDir::Right));

    // Split resize clamping via Alt+Ctrl+Right in real UI harness
    let work = h._owned_dir.as_ref().unwrap().str_path();
    let (ui_p1, _s1) = h.spawn_ready_powershell(&work);
    let _ui_p2 = h
        .app
        .spawn_pane_in_workspace(
            None,
            AgentType::Custom,
            None,
            &work,
            Some(ui_p1),
            vec![],
            SplitDirection::Vertical,
        )
        .expect("spawn split pane")
        .0;
    h.settle(2);
    for _ in 0..25 {
        h.press_key(Key::ArrowRight, Modifiers::ALT | Modifiers::CTRL);
    }
    let persisted = h.app.ws_mgr.to_persisted(WorkspaceMode::Code, 0);
    let layout_json = serde_json::to_value(&persisted.workspaces[0].layout).expect("serialize layout");
    fn check_clamped(v: &serde_json::Value) {
        match v {
            serde_json::Value::Object(map) => {
                if let Some(r) = map.get("ratio").and_then(|x| x.as_f64()) {
                    assert!(
                        (0.10..=0.90).contains(&r),
                        "split ratio {r} must stay clamped"
                    );
                }
                for val in map.values() {
                    check_clamped(val);
                }
            }
            serde_json::Value::Array(arr) => {
                for item in arr {
                    check_clamped(item);
                }
            }
            _ => {}
        }
    }
    check_clamped(&layout_json);
}
