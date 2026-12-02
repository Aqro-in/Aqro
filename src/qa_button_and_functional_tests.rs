use egui::{
    epaint::{ClippedShape, Shape},
    Context, Event, Key, LayerId, Modifiers, Order, PointerButton, Pos2, RawInput, Rect, Vec2,
    ViewportCommand, ViewportId, WidgetRect,
};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::app::AqroApp;
use crate::managers::git::{
    is_safe_branch_name, is_valid_git_oid, provision_git_worktree, resolve_safe_repo_file,
    GitEvent, GitRequest, GitWorker,
};
use crate::managers::profiles::ProfileManager;
use crate::managers::projects::{normalize_key, ProjectManager};
use crate::managers::prompts::PromptVaultManager;
use crate::managers::pty::PtyManager;
use crate::managers::skills::SkillLibrary;
use crate::managers::tasks::TaskBoardManager;
use crate::managers::{
    atomic_write, is_non_public_ip, validate_public_https_url, validate_socket_addr_public,
};
use crate::types::{
    AgentActivityState, AgentType, KanbanStatus, SkillSource, SplitDirection, TemplateType,
    WorkspaceMode,
};
use crate::ui::modals::SkillModalTab;
use crate::ui::terminal_view::terminal_canvas_id;

static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());
// Limit concurrent ConPTY/Git-heavy tests in this module so full `cargo test`
// does not stampede Windows ConPTY creation alongside `live_20_agent`.
const MAX_CONCURRENT_CONPTY_TESTS: usize = 2;
static CONPTY_TEST_GATE: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

struct ConPtyTestSlot;

impl ConPtyTestSlot {
    fn acquire() -> Self {
        let (lock, cvar) = &CONPTY_TEST_GATE;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= MAX_CONCURRENT_CONPTY_TESTS {
            active = cvar.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        Self
    }
}

impl Drop for ConPtyTestSlot {
    fn drop(&mut self) {
        let (lock, cvar) = &CONPTY_TEST_GATE;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        cvar.notify_one();
    }
}

const CTRL_MOD: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

const CTRL_SHIFT_MOD: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};

const ALT_SHIFT_MOD: Modifiers = Modifiers {
    alt: true,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: false,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aqro_qa_bf_{prefix}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = std::fs::symlink_metadata(&p) {
                let mut perm = meta.permissions();
                if perm.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perm.set_readonly(false);
                    let _ = std::fs::set_permissions(&p, perm);
                }
                if meta.is_dir() {
                    clear_readonly_recursive(&p);
                }
            }
        }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        for attempt in 0..8 {
            clear_readonly_recursive(&self.0);
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                break;
            }
            if attempt < 7 {
                std::thread::sleep(Duration::from_millis(60));
            }
        }
    }
}

fn run_git_cli(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output().expect("execute git command")
}

fn init_temp_git_repo(dir: &Path, with_initial_commit: bool) {
    std::fs::create_dir_all(dir).expect("mkdir repo");
    let init = run_git_cli(dir, &["init", "-b", "main"]);
    assert!(
        init.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    assert!(run_git_cli(dir, &["config", "user.name", "QA Engineer"]).status.success());
    assert!(run_git_cli(dir, &["config", "user.email", "qa@aqro.local"]).status.success());
    assert!(run_git_cli(dir, &["config", "core.quotepath", "true"]).status.success());

    if with_initial_commit {
        std::fs::write(dir.join("README.md"), "# QA Repo\nline 2\n").expect("write README");
        std::fs::write(dir.join("tracked.txt"), "base-one\nbase-two\n").expect("write tracked");
        assert!(run_git_cli(dir, &["add", "-A"]).status.success());
        let ci = run_git_cli(dir, &["commit", "-m", "initial commit"]);
        assert!(
            ci.status.success(),
            "initial commit failed: {}",
            String::from_utf8_lossy(&ci.stderr)
        );
    }
}

fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(35));
    }
    pred()
}

fn wait_for_transcript_contains(
    app: &AqroApp,
    session_id: &str,
    needle: &str,
    timeout: Duration,
) -> bool {
    wait_until(timeout, || {
        app.pty_mgr
            .get(session_id)
            .map(|s| s.extract_clean_transcript(120).join("\n").contains(needle))
            .unwrap_or(false)
    })
}

struct UiHarness {
    app: AqroApp,
    ctx: Context,
    width: f32,
    height: f32,
    sim_time: f64,
    last_shapes: Vec<ClippedShape>,
    last_viewport_cmds: Vec<ViewportCommand>,
    space_dir: PathBuf,
    _tmp_home: TempDirGuard,
}

impl Drop for UiHarness {
    fn drop(&mut self) {
        self.app.pending_briefs.clear();
        self.app.task_mgr.clear_all_runtime_links();
        self.app.pty_mgr.kill_all();
    }
}

impl UiHarness {
    fn new(prefix: &str, width: f32, height: f32) -> Self {
        let tmp_home = TempDirGuard::new(prefix);
        let space_dir = tmp_home.path().join("space");
        std::fs::create_dir_all(&space_dir).expect("create isolated space dir");

        let ctx = Context::default();
        let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), tmp_home.path().to_path_buf());
        let space_str = space_dir.to_string_lossy().to_string();
        app.fallback_cwd = space_str.clone();
        app.last_git_cwd = space_str.clone();
        app.git_ui.scoped_cwd = space_str;

        let mut h = Self {
            app,
            ctx,
            width,
            height,
            sim_time: 10.0,
            last_shapes: Vec::new(),
            last_viewport_cmds: Vec::new(),
            space_dir,
            _tmp_home: tmp_home,
        };
        h.step(vec![]);
        h
    }

    fn new_with_git_repo(prefix: &str, width: f32, height: f32) -> Self {
        let mut h = Self::new(prefix, width, height);
        init_temp_git_repo(&h.space_dir, true);
        let space_str = h.space_dir.to_string_lossy().to_string();
        h.app.project_mgr.register(
            Some("qa-space"),
            &space_str,
            AgentType::Custom,
            Vec::new(),
        );
        h.app.git_worker.send(GitRequest::Refresh { cwd: space_str });
        assert!(
            wait_until(Duration::from_secs(12), || {
                h.step(vec![]);
                h.app.git_status.repo_root.is_some()
            }),
            "GitWorker failed to snapshot isolated temp repo"
        );
        h
    }

    fn set_size(&mut self, width: f32, height: f32) {
        self.width = width;
        self.height = height;
        self.step(vec![]);
    }

    fn step(&mut self, events: Vec<Event>) {
        self.sim_time += 0.016;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(self.width, self.height),
            )),
            time: Some(self.sim_time),
            events,
            ..Default::default()
        };
        let out = self.ctx.run(raw, |ctx| {
            self.app.render_ui_frame(ctx);
        });
        self.last_shapes = out.shapes;
        self.last_viewport_cmds = out
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
    }

    fn step_after(&mut self, dt_secs: f64, events: Vec<Event>) {
        self.sim_time += dt_secs;
        self.step(events);
    }

    fn settle(&mut self, count: usize) {
        for _ in 0..count {
            self.step(vec![]);
        }
    }

    fn screen_rect(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(self.width, self.height))
    }

    fn header_region(&self) -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(self.width, 46.0))
    }

    fn workspace_bar_region(&self) -> Rect {
        Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(self.width, 84.0))
    }

    fn sidebar_region(&self) -> Rect {
        let max_x = if self.app.sidebar_collapsed { 60.0 } else { 260.0 };
        Rect::from_min_max(Pos2::new(0.0, 44.0), Pos2::new(max_x, self.height))
    }

    fn collect_texts(&self) -> Vec<(String, Rect, Rect)> {
        fn walk(shape: &Shape, clip_rect: Rect, out: &mut Vec<(String, Rect, Rect)>) {
            match shape {
                Shape::Vec(items) => {
                    for item in items {
                        walk(item, clip_rect, out);
                    }
                }
                Shape::Text(ts) => {
                    let txt = ts.galley.text().to_string();
                    if !txt.is_empty() {
                        let vis = ts.visual_bounding_rect();
                        let fallback = Rect::from_min_size(ts.pos, ts.galley.size());
                        let r = if vis.is_positive() { vis } else { fallback };
                        out.push((txt, r, clip_rect));
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for ClippedShape { clip_rect, shape } in &self.last_shapes {
            walk(shape, *clip_rect, &mut out);
        }
        out
    }

    fn all_clickable_widgets(&self, only_enabled: bool) -> Vec<(LayerId, WidgetRect)> {
        let mut items = Vec::new();
        self.ctx.viewport(|vp| {
            for (layer_id, rects) in vp.prev_pass.widgets.layers() {
                for w in rects {
                    if w.sense.senses_click() && (!only_enabled || w.enabled) {
                        items.push((*layer_id, *w));
                    }
                }
            }
        });
        items.sort_by(|(la, wa), (lb, wb)| {
            lb.order
                .cmp(&la.order)
                .then_with(|| wa.interact_rect.area().total_cmp(&wb.interact_rect.area()))
        });
        items
    }

    fn find_text_rect_in(
        &self,
        needle: &str,
        exact: bool,
        region: Option<Rect>,
    ) -> Option<Rect> {
        let texts = self.collect_texts();
        let mut matches: Vec<(Rect, Rect)> = texts
            .into_iter()
            .filter(|(txt, r, clip)| {
                let text_ok = if exact {
                    txt.trim() == needle
                } else {
                    txt.contains(needle)
                };
                let visible_rect = r.intersect(*clip);
                let in_region = region
                    .map(|reg| reg.contains(r.center()) || reg.intersects(visible_rect))
                    .unwrap_or(true);
                text_ok && visible_rect.width() > 0.5 && visible_rect.height() > 0.5 && in_region
            })
            .map(|(_, r, clip)| (r, clip))
            .collect();
        // Prefer topmost painted shape (last in paint order)
        matches.pop().map(|(r, clip)| r.intersect(clip))
    }

    fn find_clickable_for_text(
        &self,
        needle: &str,
        exact: bool,
        region: Option<Rect>,
        only_enabled: bool,
    ) -> Option<WidgetRect> {
        let text_rect = self.find_text_rect_in(needle, exact, region)?;
        let center = text_rect.center();
        let screen = self.screen_rect();
        for (_layer, w) in self.all_clickable_widgets(only_enabled) {
            if !w.interact_rect.is_positive() {
                continue;
            }
            // Never mistake an enclosing modal Window/Area container for an inner button or TextEdit
            if w.interact_rect.width() > 450.0 && w.interact_rect.height() > 350.0 {
                continue;
            }
            if !screen.intersects(w.interact_rect) {
                continue;
            }
            if let Some(reg) = region {
                if !reg.intersects(w.interact_rect) {
                    continue;
                }
            }
            if w.interact_rect.contains(center) || w.rect.contains(center) {
                return Some(w);
            }
        }
        None
    }

    fn find_clickable_widgets_for_all_text_matches(
        &self,
        needle: &str,
        exact: bool,
        region: Option<Rect>,
    ) -> Vec<(String, WidgetRect)> {
        let texts = self.collect_texts();
        let clickables = self.all_clickable_widgets(true);
        let mut out = Vec::new();
        for (txt, r, clip) in texts {
            let ok = if exact {
                txt.trim() == needle
            } else {
                txt.contains(needle)
            };
            if !ok {
                continue;
            }
            let vis = r.intersect(clip);
            if !vis.is_positive() {
                continue;
            }
            if let Some(reg) = region {
                if !reg.contains(vis.center()) {
                    continue;
                }
            }
            if let Some((_, w)) = clickables.iter().find(|(_, w)| {
                w.interact_rect.is_positive()
                    && !(w.interact_rect.width() > 450.0 && w.interact_rect.height() > 350.0)
                    && w.interact_rect.contains(vis.center())
            }) {
                out.push((txt, *w));
            }
        }
        out
    }

    fn find_icon_button_by_tooltip_diag(
        &mut self,
        tooltip_substr: &str,
        region: Option<Rect>,
    ) -> Result<Rect, Vec<String>> {
        // Clear any post-click tooltip suppression (`response.rs` requires
        // `last_pointer_movement > last_click + 0.1s` and idle hover >= 0.5s).
        self.step_after(0.25, vec![Event::PointerMoved(Pos2::new(-50.0, -50.0))]);
        let baseline: std::collections::HashSet<String> =
            self.collect_texts().into_iter().map(|(s, _, _)| s).collect();

        let screen = self.screen_rect();
        let candidates: Vec<WidgetRect> = self
            .all_clickable_widgets(true)
            .into_iter()
            .filter(|(layer, w)| {
                let r = w.interact_rect;
                layer.order != Order::Tooltip
                    && r.is_positive()
                    && r.width() <= 145.0
                    && r.height() <= 54.0
                    && screen.contains(r.center())
                    && region.map(|reg| reg.contains(r.center())).unwrap_or(true)
            })
            .map(|(_, w)| w)
            .collect();

        let mut seen_tooltips = Vec::new();
        for w in candidates {
            let pos = w.interact_rect.center();
            // egui PointerState only updates `last_move_time` from -inf once `pos_history`
            // holds >=3 distinct samples spanning >0.01s with non-zero velocity; without
            // updating `last_move_time`, any earlier click leaves `time_since_last_click < inf`.
            self.step_after(0.02, vec![Event::PointerMoved(Pos2::new(pos.x - 4.0, pos.y))]);
            self.step_after(0.02, vec![Event::PointerMoved(Pos2::new(pos.x - 2.0, pos.y))]);
            self.step_after(0.02, vec![Event::PointerMoved(pos)]);
            self.step_after(0.35, vec![]);
            self.step_after(0.35, vec![]);
            let texts = self.collect_texts();
            let diff: Vec<String> = texts
                .into_iter()
                .map(|(s, _, _)| s)
                .filter(|s| !baseline.contains(s))
                .collect();
            if diff.iter().any(|txt| txt.contains(tooltip_substr)) {
                return Ok(w.interact_rect);
            }
            seen_tooltips.push(format!("@{:.0},{:.0}: {:?}", pos.x, pos.y, diff));
        }
        Err(seen_tooltips)
    }

    fn find_icon_button_by_tooltip(
        &mut self,
        tooltip_substr: &str,
        region: Option<Rect>,
    ) -> Option<Rect> {
        self.find_icon_button_by_tooltip_diag(tooltip_substr, region).ok()
    }

    fn click_pos(&mut self, pos: Pos2) {
        self.sim_time += 0.6;
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        self.step(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }]);
        let mut cmds = std::mem::take(&mut self.last_viewport_cmds);
        self.step(vec![]);
        cmds.extend(std::mem::take(&mut self.last_viewport_cmds));
        self.last_viewport_cmds = cmds;
    }

    fn double_click_pos(&mut self, pos: Pos2) {
        self.sim_time += 0.6;
        self.step(vec![Event::PointerMoved(pos)]);
        for _ in 0..2 {
            self.step(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }]);
            self.step(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.step(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2, steps: usize) {
        self.sim_time += 0.6;
        self.step(vec![Event::PointerMoved(from)]);
        self.step(vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        let steps = steps.max(2);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = Pos2::new(
                from.x + (to.x - from.x) * t,
                from.y + (to.y - from.y) * t,
            );
            self.step(vec![Event::PointerMoved(p)]);
        }
        self.step(vec![Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }]);
        self.step(vec![]);
    }

    fn click_text(&mut self, needle: &str, exact: bool, region: Option<Rect>) {
        let w = self
            .find_clickable_for_text(needle, exact, region, true)
            .unwrap_or_else(|| {
                let all_t: Vec<String> = self
                    .collect_texts()
                    .into_iter()
                    .map(|(s, r, _)| format!("{s:?}@{:.0},{:.0}", r.center().x, r.center().y))
                    .collect();
                panic!(
                    "Could not find enabled clickable text '{needle}' (exact={exact}, region={region:?}). Rendered texts: {all_t:?}"
                );
            });
        self.click_pos(w.interact_rect.center());
    }

    fn click_tooltip(&mut self, tooltip_substr: &str, region: Option<Rect>) {
        let rect = self
            .find_icon_button_by_tooltip_diag(tooltip_substr, region)
            .unwrap_or_else(|seen| {
                panic!(
                    "Could not find icon button with tooltip '{tooltip_substr}' in {region:?}. Hover diffs: {seen:?}"
                )
            });
        self.click_pos(rect.center());
    }

    fn click_text_near_y(&mut self, needle: &str, exact: bool, anchor_y: f32, region: Option<Rect>) {
        let matches = self.find_clickable_widgets_for_all_text_matches(needle, exact, region);
        let best = matches
            .into_iter()
            .min_by(|(_, wa), (_, wb)| {
                (wa.interact_rect.center().y - anchor_y)
                    .abs()
                    .total_cmp(&(wb.interact_rect.center().y - anchor_y).abs())
            })
            .unwrap_or_else(|| {
                panic!("Could not find clickable '{needle}' near y={anchor_y} in {region:?}")
            });
        self.click_pos(best.1.interact_rect.center());
    }

    fn type_into_field(&mut self, hint_or_value: &str, new_text: &str, region: Option<Rect>) {
        let w = self
            .find_clickable_for_text(hint_or_value, false, region, true)
            .unwrap_or_else(|| {
                let ts: Vec<String> = self
                    .collect_texts()
                    .into_iter()
                    .filter(|(_, r, _)| region.map(|reg| reg.intersects(*r)).unwrap_or(true))
                    .map(|(s, r, _)| format!("{s:?}@{:.0},{:.0}", r.center().x, r.center().y))
                    .collect();
                panic!("Could not find TextEdit containing '{hint_or_value}' in {region:?}. Texts: {ts:?}")
            });
        self.replace_text_in_widget(w, new_text);
    }

    fn type_into_topmost_field(&mut self, hint_or_value: &str, new_text: &str, region: Option<Rect>) {
        let matches = self.find_clickable_widgets_for_all_text_matches(hint_or_value, false, region);
        let (_, w) = matches
            .into_iter()
            .min_by(|(_, a), (_, b)| a.interact_rect.top().total_cmp(&b.interact_rect.top()))
            .unwrap_or_else(|| {
                panic!("Could not find topmost TextEdit containing '{hint_or_value}' in {region:?}")
            });
        self.replace_text_in_widget(w, new_text);
    }

    fn replace_text_in_widget(&mut self, w: WidgetRect, new_text: &str) {
        self.click_pos(w.interact_rect.center());
        self.step(vec![
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: CTRL_MOD,
            },
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: CTRL_MOD,
            },
            Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ]);
        if !new_text.is_empty() {
            self.step(vec![Event::Text(new_text.to_string())]);
        }
        // Let any conditional validation message / auto-sized modal Window settle cleanly
        self.settle(3);
    }

    fn press_key(&mut self, modifiers: Modifiers, key: Key) {
        self.step(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.step(vec![Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }]);
    }

    fn assert_no_clipped_controls(&self, context_label: &str) {
        let screen = self.screen_rect();
        for (_layer, w) in self.all_clickable_widgets(true) {
            let r = w.interact_rect;
            if !r.is_positive() {
                continue;
            }
            assert!(
                r.left() >= -1.0
                    && r.top() >= -1.0
                    && r.right() <= screen.right() + 1.0
                    && r.bottom() <= screen.bottom() + 1.0,
                "[{context_label}] Clipped interactive widget {r:?} outside viewport {screen:?}"
            );
        }
    }

    fn spawn_custom_shell_pane(&mut self) -> (String, String) {
        let cwd = self.space_dir.to_string_lossy().to_string();
        let (pid, sid) = self
            .app
            .spawn_pane_in_workspace(
                None,
                AgentType::Custom,
                None,
                &cwd,
                None,
                vec!["-NoProfile".into()],
                SplitDirection::Horizontal,
            )
            .expect("spawn Custom shell pane");
        self.settle(2);
        let sess = self.app.pty_mgr.get(&sid).expect("session");
        let start = Instant::now();
        let mut ready = false;
        for attempt in 0..5 {
            let _ = attempt;
            sess.paste_and_submit("echo AQRO_SHELL_READY", true);
            if wait_for_transcript_contains(&self.app, &sid, "AQRO_SHELL_READY", Duration::from_secs(3)) {
                ready = true;
                break;
            }
            if start.elapsed() > Duration::from_secs(15) {
                break;
            }
        }
        assert!(
            ready,
            "Custom shell did not become ready; transcript:\n{}",
            sess.extract_clean_transcript(30).join("\n")
        );
        self.step(vec![]);
        (pid, sid)
    }

    fn foreground_modal_rect(&self) -> Option<Rect> {
        let mut best: Option<Rect> = None;
        self.ctx.viewport(|vp| {
            for (layer, rects) in vp.prev_pass.widgets.layers() {
                if layer.order == Order::Foreground
                    && layer.id != egui::Id::new("aqro_toast_banner")
                    && layer.id != egui::Id::new("frameless_resize_perimeter")
                    && layer.id != egui::Id::new("frameless_outer_stroke")
                {
                    for w in rects {
                        if w.rect.is_positive() {
                            best = Some(match best {
                                Some(prev) => prev.union(w.rect),
                                None => w.rect,
                            });
                        }
                    }
                }
            }
        });
        best
    }
}

#[cfg(test)]
mod pillar_a_ui_tests {
    use super::*;

    #[test]
    fn ui_header_workspace_bar_controls_and_rename_escape_no_pty_leak() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("hdr_ws", 1360.0, 840.0);

        // Verify all 3 themes & both resolutions render Header + Workspace Bar with zero clipping
        for theme_idx in 0..3 {
            let _ = theme_idx;
            for (w, ht) in [(1360.0, 840.0), (860.0, 560.0)] {
                h.set_size(w, ht);
                h.assert_no_clipped_controls(&format!("Header {:?} {w}x{ht}", h.app.theme));
            }
            let prev_theme = h.app.theme;
            h.click_tooltip("Switch Studio Theme", Some(h.header_region()));
            assert_eq!(h.app.theme, prev_theme.next());
        }

        h.set_size(1360.0, 840.0);

        // Sidebar toggle button
        let sb0 = h.app.sidebar_collapsed;
        h.click_tooltip("Toggle Fleet & Spaces Sidebar", Some(h.header_region()));
        assert_ne!(h.app.sidebar_collapsed, sb0);
        h.click_tooltip("Toggle Fleet & Spaces Sidebar", Some(h.header_region()));
        assert_eq!(h.app.sidebar_collapsed, sb0);

        // Mode pills: Code -> Board -> Thread -> Code (and verify Equalize/Rotate hide in Board/Thread!)
        h.click_text("Board", true, Some(h.header_region()));
        assert_eq!(h.app.mode, WorkspaceMode::Board);
        assert!(
            h.find_icon_button_by_tooltip("Equalize Splits", Some(h.header_region())).is_none(),
            "Equalize Splits button must be hidden in Board mode"
        );
        h.click_text("Thread", true, Some(h.header_region()));
        assert_eq!(h.app.mode, WorkspaceMode::Thread);
        assert!(
            h.find_icon_button_by_tooltip("Rotate Splits", Some(h.header_region())).is_none(),
            "Rotate Splits button must be hidden in Thread mode"
        );
        h.click_text("Code", true, Some(h.header_region()));
        assert_eq!(h.app.mode, WorkspaceMode::Code);

        // Space dropdown -> New Project Wizard item (NEVER click Open Existing Folder!)
        h.click_text("▾", false, Some(h.header_region()));
        assert!(h.find_text_rect_in("Open Existing Folder...", false, None).is_some());
        h.click_text("New Project Wizard...", false, None);
        assert!(h.app.wizard_open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.wizard_open);

        // Spotlight button
        h.click_tooltip("Open Command Palette", Some(h.header_region()));
        assert!(h.app.palette_ui.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.palette_ui.open);

        // Git, Scratchpad, Skills, Profiles, Broadcast, Shortcuts, +Session buttons
        h.click_tooltip("Alt+G", Some(h.header_region()));
        assert!(h.app.is_git_open);
        h.click_tooltip("Alt+G", Some(h.header_region()));
        assert!(!h.app.is_git_open);

        h.click_tooltip("Shared Scratchpad", Some(h.header_region()));
        assert!(h.app.is_scratchpad_open);
        let sc_btn_rect = h
            .find_icon_button_by_tooltip_diag("Shared Scratchpad", Some(h.header_region()))
            .expect("Shared Scratchpad button while open");
        let layer_at_sc = h.ctx.layer_id_at(sc_btn_rect.center());
        h.click_pos(sc_btn_rect.center());
        assert!(
            !h.app.is_scratchpad_open,
            "Second click on Shared Scratchpad at {:?} (layer_at={layer_at_sc:?}) failed to close drawer!",
            sc_btn_rect.center()
        );

        h.click_tooltip("Skill Library", Some(h.header_region()));
        assert!(h.app.skill_modal.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.skill_modal.open);

        h.click_tooltip("Isolated Account Profiles", Some(h.header_region()));
        assert!(h.app.profiles_modal.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.profiles_modal.open);

        h.click_tooltip("Multi-Cast Broadcast", Some(h.header_region()));
        assert!(h.app.broadcast_modal.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.broadcast_modal.open);

        h.click_tooltip("Keyboard Shortcuts", Some(h.header_region()));
        assert!(h.app.shortcuts_open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.shortcuts_open);

        h.click_tooltip("Launch New Agent Session", Some(h.header_region()));
        assert!(h.app.launcher.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.launcher.open);

        // Equalize & Rotate buttons in Code mode with 2 panes
        let (p1, s1) = h.spawn_custom_shell_pane();
        let (_p2, _s2) = h.spawn_custom_shell_pane();
        h.app.ws_mgr.resize_split("split-3", 0.25);
        h.click_tooltip("Equalize Splits", Some(h.header_region()));
        if let Some(crate::types::LayoutNode::Split { ratio, direction, .. }) =
            h.app.ws_mgr.active().layout.as_ref()
        {
            assert!((*ratio - 0.5).abs() < 0.05, "Equalize button should reset split ratio to ~0.5, got {ratio}");
            let orig_dir = *direction;
            h.click_tooltip("Rotate Splits", Some(h.header_region()));
            if let Some(crate::types::LayoutNode::Split { direction: new_dir, .. }) =
                h.app.ws_mgr.active().layout.as_ref()
            {
                assert_ne!(*new_dir, orig_dir, "Rotate button must flip split direction");
            }
        }

        // Window Minimize & Maximize & Close (idle vs busy)
        h.click_tooltip("Minimize Window", Some(h.header_region()));
        assert!(h.last_viewport_cmds.contains(&ViewportCommand::Minimized(true)));
        h.click_tooltip("Maximize / Restore Window", Some(h.header_region()));
        assert!(h.last_viewport_cmds.contains(&ViewportCommand::Maximized(true)));

        // Wait for any Equalize/Rotate resize burst on p1/p2 to settle back to Idle before testing idle Close
        assert!(wait_until(Duration::from_secs(3), || {
            h.step(vec![]);
            h.app.ws_mgr.active().panes.values().all(|p| {
                h.app
                    .pty_mgr
                    .get(&p.session_id)
                    .map(|s| {
                        !matches!(
                            s.activity_state(false),
                            AgentActivityState::Working | AgentActivityState::NeedsYou
                        )
                    })
                    .unwrap_or(true)
            })
        }));
        // Close idle -> ViewportCommand::Close
        h.click_tooltip("Close Aqro", Some(h.header_region()));
        assert!(
            h.last_viewport_cmds.contains(&ViewportCommand::Close),
            "Expected Close cmd when idle (quit_confirm_open={})",
            h.app.quit_confirm_open
        );
        h.app.allow_immediate_quit = false;

        // Workspace Bar: + New Tab, switch tab, double-click rename Enter & Escape without \x1b PTY leak, delete tab
        let ws1_id = h.app.ws_mgr.active_workspace_id.clone();
        if let Some(plus_w) = h.find_clickable_for_text("+", true, Some(h.workspace_bar_region()), true) {
            h.click_pos(plus_w.interact_rect.center());
        } else {
            let tab_right = h
                .find_text_rect_in("1: Main", true, Some(h.workspace_bar_region()))
                .map(|r| r.right())
                .unwrap_or(310.0);
            let plus_btn = h
                .all_clickable_widgets(true)
                .into_iter()
                .filter(|(_, w)| {
                    h.workspace_bar_region().contains(w.interact_rect.center())
                        && w.interact_rect.center().x > tab_right + 16.0
                })
                .min_by(|(_, a), (_, b)| a.interact_rect.left().total_cmp(&b.interact_rect.left()))
                .expect("Workspace bar + button")
                .1;
            h.click_pos(plus_btn.interact_rect.center());
        }
        assert_eq!(h.app.ws_mgr.workspaces.len(), 2);
        let ws2_id = h.app.ws_mgr.active_workspace_id.clone();
        assert_ne!(ws1_id, ws2_id);

        // Switch back to ws-1 by clicking tab
        h.click_text("1: Main", true, Some(h.workspace_bar_region()));
        assert_eq!(h.app.ws_mgr.active_workspace_id, ws1_id);

        // Start a key-code logger inside p1 with dynamic warmup markers so echoed command never matches early!
        let sess1 = h.app.pty_mgr.get(&s1).unwrap();
        h.app.ws_mgr.focus_pane(&p1);
        h.step(vec![]);
        sess1.paste_and_submit(
            "Write-Host ('K' + '_WARM'); [void][Console]::ReadKey($true); Write-Host ('K' + '_READY'); while ($true) { $k = [Console]::ReadKey($true); Write-Host ('K:' + [int]$k.KeyChar); if ([int]$k.KeyChar -eq 113) { break } }",
            true,
        );
        assert!(wait_for_transcript_contains(&h.app, &s1, "K_WARM", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(80));
        sess1.write_bytes(b"x");
        assert!(wait_for_transcript_contains(&h.app, &s1, "K_READY", Duration::from_secs(5)));

        // Double-click "2: Workspace" tab -> rename + Enter commits
        let ws2_tab = h
            .find_clickable_for_text("2: Workspace", true, Some(h.workspace_bar_region()), true)
            .expect("ws2 tab");
        h.double_click_pos(ws2_tab.interact_rect.center());
        assert!(h.app.renaming_ws.is_some());
        h.step(vec![
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: CTRL_MOD,
            },
            Event::Text("RenamedTab".into()),
        ]);
        h.press_key(Modifiers::NONE, Key::Enter);
        assert!(h.app.renaming_ws.is_none());
        assert_eq!(h.app.ws_mgr.active().name, "RenamedTab");

        // Double-click "RenamedTab" -> type junk -> press Escape -> cancels AND zero K:27 in p1!
        let renamed_tab = h
            .find_clickable_for_text("RenamedTab", true, Some(h.workspace_bar_region()), true)
            .expect("renamed tab");
        h.double_click_pos(renamed_tab.interact_rect.center());
        assert!(h.app.renaming_ws.is_some());
        h.step(vec![Event::Text("ShouldCancel".into())]);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(h.app.renaming_ws.is_none());
        assert_eq!(h.app.ws_mgr.active().name, "RenamedTab");

        // Exit ReadKey loop with 'q' (113) and verify K:27 NEVER leaked!
        h.app.ws_mgr.switch_workspace(&ws1_id);
        h.app.ws_mgr.focus_pane(&p1);
        h.step(vec![]);
        sess1.write_bytes(b"q");
        assert!(wait_for_transcript_contains(&h.app, &s1, "K:113", Duration::from_secs(4)));
        let tx = sess1.extract_clean_transcript(100).join("\n");
        assert!(!tx.contains("K:27"), "Workspace rename Escape leaked \\x1b into ConPTY! Transcript:\n{tx}");

        // Delete RenamedTab via "×" button -> verify PTYs inside it are cleaned up
        h.app.ws_mgr.switch_workspace(&ws2_id);
        let (ws2_p, ws2_s) = h.spawn_custom_shell_pane();
        let _ = ws2_p;
        h.step(vec![]);
        let close_btns = h.find_clickable_widgets_for_all_text_matches(
            "×",
            true,
            Some(h.workspace_bar_region()),
        );
        assert!(close_btns.len() >= 2);
        h.click_pos(close_btns[1].1.interact_rect.center());
        assert_eq!(h.app.ws_mgr.workspaces.len(), 1);
        assert!(
            h.app.pty_mgr.get(&ws2_s).is_none(),
            "Deleting workspace tab must kill its ConPTY session"
        );
    }

    #[test]
    fn ui_header_fleet_pills_jump_and_unmaximize_siblings() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("fleet_pills", 1360.0, 840.0);

        // Workspace 1: p_max (maximized) + p_done (will become Done while unfocused)
        let (p_max, _s_max) = h.spawn_custom_shell_pane();
        let (p_done, s_done) = h.spawn_custom_shell_pane();
        // Workspace 2: p_work (Working) + p_need (NeedsYou)
        let ws2 = h.app.ws_mgr.create_workspace(Some("2: Fleet"));
        let (p_work, s_work) = h.spawn_custom_shell_pane();
        let (p_need, s_need) = h.spawn_custom_shell_pane();

        // Wait until >950ms uptime on s_done & s_work so burst_bytes/last_output_ms activate
        std::thread::sleep(Duration::from_millis(1000));

        // Trigger Done on p_done (>180 bytes while p_done is NOT focused)
        h.app.ws_mgr.switch_workspace("ws-1");
        h.app.ws_mgr.focus_pane(&p_max);
        h.app.ws_mgr.toggle_maximize(&p_max);
        assert!(h.app.ws_mgr.active().panes[&p_max].is_maximized);
        h.step(vec![]);

        let sess_done = h.app.pty_mgr.get(&s_done).unwrap();
        let big = "Z".repeat(240);
        sess_done.paste_and_submit(&format!("Write-Host 'DONE_MARK_{big}'"), true);
        assert!(wait_for_transcript_contains(&h.app, &s_done, "DONE_MARK_", Duration::from_secs(5)));
        assert!(
            wait_until(Duration::from_secs(4), || {
                sess_done.activity_state(false) == AgentActivityState::Done
            }),
            "Expected s_done to reach Done state"
        );

        // Trigger NeedsYou on s_need
        let sess_need = h.app.pty_mgr.get(&s_need).unwrap();
        sess_need.paste_and_submit(
            "$p = 'Do you want to ' + 'proceed?'; Write-Host \"$p (y/n)\"",
            true,
        );
        assert!(
            wait_until(Duration::from_secs(5), || {
                sess_need.activity_state(false) == AgentActivityState::NeedsYou
            }),
            "Expected s_need to reach NeedsYou state"
        );

        // Trigger Working on s_work (4.8s stream so it stays Working while p_max resize burst settles)
        let sess_work = h.app.pty_mgr.get(&s_work).unwrap();
        sess_work.paste_and_submit(
            "1..80 | ForEach-Object { Write-Host \"TICK_$_\"; Start-Sleep -Milliseconds 60 }",
            true,
        );
        assert!(
            wait_until(Duration::from_secs(5), || {
                sess_work.activity_state(false) == AgentActivityState::Working
            }),
            "Expected s_work to reach Working state"
        );

        // Render Header while on ws-1 with p_max maximized -> all 3 pills must render!
        h.step(vec![]);
        assert!(h.find_text_rect_in("1 Needs", true, Some(h.header_region())).is_some());
        assert!(h.find_text_rect_in("1 Working", true, Some(h.header_region())).is_some());
        assert!(h.find_text_rect_in("1 Done", true, Some(h.header_region())).is_some());

        // Also verify compact labels at 860x560!
        h.set_size(860.0, 560.0);
        assert!(h.find_text_rect_in("1!", true, Some(h.header_region())).is_some());
        assert!(h.find_text_rect_in("1W", true, Some(h.header_region())).is_some());
        assert!(h.find_text_rect_in("1D", true, Some(h.header_region())).is_some());
        h.assert_no_clipped_controls("Header 3 fleet pills at 860x560");
        h.set_size(1360.0, 840.0);

        // Busy QuitConfirm test while NeedsYou/Working active
        h.click_tooltip("Close Aqro", Some(h.header_region()));
        assert!(h.app.quit_confirm_open, "Close with busy agents must trigger QuitConfirm");
        h.click_text("Stay in Aqro", true, None);
        assert!(!h.app.quit_confirm_open);

        // Click Done pill -> jumps to p_done AND unmaximizes p_max!
        h.click_text("1 Done", true, Some(h.header_region()));
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p_done.as_str()));
        assert!(!h.app.ws_mgr.active().panes[&p_max].is_maximized, "Done jump must unmaximize sibling");

        // Unmaximizing p_max emits a brief ConPTY resize burst; wait for s_max's 1.5s Working window to settle
        assert!(wait_until(Duration::from_secs(3), || {
            h.step(vec![]);
            h.find_text_rect_in("1 Working", true, Some(h.header_region())).is_some()
        }), "Expected header Working count to settle back to 1 Working");

        // Click Working pill -> jumps to ws2 / p_work
        h.click_text("1 Working", true, Some(h.header_region()));
        assert_eq!(h.app.ws_mgr.active_workspace_id, ws2);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p_work.as_str()));

        // Maximize p_work, then click NeedsYou pill -> jumps to p_need AND unmaximizes p_work!
        h.app.ws_mgr.toggle_maximize(&p_work);
        h.step(vec![]);
        h.click_text("1 Needs", true, Some(h.header_region()));
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p_need.as_str()));
        assert!(!h.app.ws_mgr.active().panes[&p_work].is_maximized, "NeedsYou jump must unmaximize sibling");
    }

    #[test]
    fn ui_sidebar_collapse_expand_fleet_jump_spaces_filter_delete_and_wizard() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("sidebar", 1360.0, 840.0);

        // Register 2 spaces first (`SPACES (3)` -> fits before Filter box squeezes `sidebar.rs` layout!)
        let mut dirs = Vec::new();
        for name in ["alpha-space", "beta-space"] {
            let d = h._tmp_home.path().join(name);
            std::fs::create_dir_all(&d).unwrap();
            h.app.project_mgr.register(
                Some(name),
                &d.to_string_lossy(),
                AgentType::Custom,
                Vec::new(),
            );
            dirs.push((name.to_string(), d));
        }
        h.step(vec![]);

        // Helper closure to scroll Spaces list until a target space button is actually clickable inside clip rect
        let scroll_to_space = |h: &mut UiHarness, label: &str| {
            for _ in 0..8 {
                if h.find_clickable_for_text(label, true, Some(h.sidebar_region()), true)
                    .is_some()
                {
                    return;
                }
                if let Some(sp_hdr) = h.find_text_rect_in("SPACES", false, Some(h.sidebar_region())) {
                    let p = Pos2::new(sp_hdr.center().x + 20.0, sp_hdr.bottom() + 18.0);
                    h.step(vec![
                        Event::PointerMoved(p),
                        Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, -24.0),
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                    h.settle(2);
                }
            }
        };

        // Selecting a space whose folder was removed on disk shows error toast
        std::fs::remove_dir_all(&dirs[0].1).unwrap();
        scroll_to_space(&mut h, "alpha-space");
        h.click_text("alpha-space", true, Some(h.sidebar_region()));
        assert!(
            h.app.toast.as_ref().is_some_and(|(m, err, _)| *err && m.contains("not found")),
            "Selecting missing space directory should display error toast"
        );

        // Delete alpha-space via "×" in sidebar
        let before_cnt = h.app.project_mgr.list().len();
        scroll_to_space(&mut h, "alpha-space");
        h.click_text_near_y(
            "×",
            true,
            h.find_text_rect_in("alpha-space", true, Some(h.sidebar_region())).unwrap().center().y,
            Some(h.sidebar_region()),
        );
        assert_eq!(h.app.project_mgr.list().len(), before_cnt - 1);

        // Select beta-space -> creates/switches workspace and opens pane in that dir
        let ws_before = h.app.ws_mgr.workspaces.len();
        scroll_to_space(&mut h, "beta-space");
        h.click_text("beta-space", true, Some(h.sidebar_region()));
        assert_eq!(h.app.ws_mgr.workspaces.len(), ws_before + 1);
        assert_eq!(normalize_key(&h.app.fallback_cwd), normalize_key(&dirs[1].1.to_string_lossy()));

        // Register additional spaces (> 3) -> verify "Filter spaces..." input updates sidebar_filter & clears
        for name in ["gamma-space", "delta-space", "epsilon-space"] {
            let d = h._tmp_home.path().join(name);
            std::fs::create_dir_all(&d).unwrap();
            h.app.project_mgr.register(
                Some(name),
                &d.to_string_lossy(),
                AgentType::Custom,
                Vec::new(),
            );
        }
        h.step(vec![]);
        h.type_into_field("Filter spaces...", "gamma", Some(h.sidebar_region()));
        assert_eq!(h.app.sidebar_filter, "gamma");
        assert!(h.find_text_rect_in("beta-space", true, Some(h.sidebar_region())).is_none());
        assert!(
            h.find_clickable_for_text("gamma-space", true, Some(h.sidebar_region()), true)
                .is_some(),
            "Filtered space 'gamma-space' must be visible & clickable (never 12px collapsed)"
        );
        h.type_into_topmost_field("gamma", "", Some(h.sidebar_region()));
        assert!(h.app.sidebar_filter.is_empty());

        // Now spawn 2 panes in ws-1 so Fleet list renders simultaneously with >3 Spaces + Filter + Wizard footer!
        h.app.ws_mgr.switch_workspace("ws-1");
        let (p1, _s1) = h.spawn_custom_shell_pane();
        let (p2, _s2) = h.spawn_custom_shell_pane();
        h.app.ws_mgr.focus_pane(&p1);
        h.app.ws_mgr.switch_workspace(&h.app.ws_mgr.workspaces[1].id.clone());
        h.step(vec![]);

        // Strict Round 2 non-overlap check: ACTIVE FLEET, SPACES, Filter spaces..., Spaces list & "+ New Space Wizard"
        // must be cleanly stacked with zero overlap at BOTH 1360x840 and 860x560!
        for (w, ht) in [(1360.0, 840.0), (860.0, 560.0)] {
            h.set_size(w, ht);
            let sb = h.sidebar_region();
            let fleet_hdr = h
                .find_text_rect_in("ACTIVE FLEET", false, Some(sb))
                .expect("ACTIVE FLEET header");
            let fleet_row = h
                .find_text_rect_in("1: Main", false, Some(sb))
                .expect("Fleet item 1: Main");
            let spaces_hdr = h
                .find_text_rect_in("SPACES", false, Some(sb))
                .expect("SPACES header");
            let filter_rect = h
                .find_text_rect_in("Filter spaces...", false, Some(sb))
                .expect("Filter spaces input");
            let wiz_btn = h
                .find_clickable_for_text("+ New Space Wizard", true, Some(sb), true)
                .expect("+ New Space Wizard button");

            assert!(!fleet_hdr.intersects(spaces_hdr), "[{w}x{ht}] ACTIVE FLEET header overlapped SPACES");
            assert!(!fleet_row.intersects(spaces_hdr), "[{w}x{ht}] Fleet row overlapped SPACES header");
            assert!(
                fleet_row.bottom() <= spaces_hdr.top() + 0.5,
                "[{w}x{ht}] Fleet row ({:?}) leaked past SPACES header ({:?})",
                fleet_row,
                spaces_hdr
            );
            assert!(
                spaces_hdr.bottom() <= filter_rect.top() + 0.5,
                "[{w}x{ht}] SPACES header ({:?}) overlapped Filter ({:?})",
                spaces_hdr,
                filter_rect
            );
            assert!(
                !filter_rect.intersects(wiz_btn.interact_rect),
                "[{w}x{ht}] Filter collided with + New Space Wizard"
            );
            let list_budget = wiz_btn.interact_rect.top() - filter_rect.bottom();
            assert!(
                list_budget >= 80.0,
                "[{w}x{ht}] Spaces scroll list squeezed to {list_budget}px (< 80px)"
            );
        }

        // Even at 860x560 WITH active Fleet items, filtering shows "gamma-space" cleanly above footer!
        h.type_into_field("Filter spaces...", "gamma", Some(h.sidebar_region()));
        let gamma_w = h
            .find_clickable_for_text("gamma-space", true, Some(h.sidebar_region()), true)
            .expect("Filtered 'gamma-space' clickable at 860x560 alongside Active Fleet");
        let wiz_r = h
            .find_clickable_for_text("+ New Space Wizard", true, Some(h.sidebar_region()), true)
            .expect("Wizard btn at 860x560")
            .interact_rect;
        assert!(
            !gamma_w.interact_rect.intersects(wiz_r) && gamma_w.interact_rect.bottom() <= wiz_r.top() + 0.5,
            "Filtered space row {:?} collided with Wizard footer {:?}",
            gamma_w.interact_rect,
            wiz_r
        );
        h.type_into_topmost_field("gamma", "", Some(h.sidebar_region()));
        h.set_size(1360.0, 840.0);

        // Click Fleet entry for p2 to jump back to ws-1 / p2
        h.click_text("1: Main", false, Some(h.sidebar_region()));
        assert_eq!(h.app.ws_mgr.active_workspace_id, "ws-1");
        assert!(h.app.ws_mgr.active().panes.contains_key(&p2));

        // Verify "+ New Space Wizard" footer button visible & unclipped even at 860x560!
        h.set_size(860.0, 560.0);
        h.assert_no_clipped_controls("Expanded sidebar at 860x560");
        h.click_text("+ New Space Wizard", true, Some(h.sidebar_region()));
        assert!(h.app.wizard_open);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.wizard_open);

        // Collapse sidebar and advance animation past 0.16s so collapsed rail renders
        h.click_tooltip("Toggle Fleet & Spaces Sidebar", Some(h.header_region()));
        assert!(h.app.sidebar_collapsed);
        h.step_after(0.25, vec![]);
        h.step_after(0.25, vec![]);
        h.assert_no_clipped_controls("Collapsed sidebar at 860x560");

        // Collapsed rail New Project button -> opens Wizard, Expand Sidebar button -> expands
        h.click_tooltip("New Project (Alt+O)", Some(h.sidebar_region()));
        assert!(h.app.wizard_open);
        h.press_key(Modifiers::NONE, Key::Escape);

        h.click_tooltip("Expand Sidebar", Some(h.sidebar_region()));
        assert!(!h.app.sidebar_collapsed);
        h.step_after(0.25, vec![]);
        h.step_after(0.25, vec![]);
    }

    #[test]
    fn ui_tiling_launchpad_squads_split_float_max_drag_close() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("tiling_ctrl", 1360.0, 840.0);

        // Empty Launchpad: verify 4 agent cards + 3 Squad presets + all 3 bottom CTAs WITHOUT scrolling at 1360x840,
        // and clean non-clipped layout at 860x560!
        h.set_size(860.0, 560.0);
        h.assert_no_clipped_controls("Launchpad at 860x560");
        assert!(h.find_text_rect_in("Command Your Agent Fleet", true, None).is_some());
        assert!(h.find_text_rect_in("Pair Squad (AGY + Claude)", true, None).is_some());
        assert!(h.find_text_rect_in("Full-Stack Triad (3 Agents)", true, None).is_some());
        assert!(h.find_text_rect_in("4× Parallel Swarm Grid", true, None).is_some());

        h.set_size(1360.0, 840.0);
        h.assert_no_clipped_controls("Launchpad at 1360x840");
        for agent_name in ["Antigravity", "Claude Code", "OpenCode", "Hermes"] {
            assert!(
                h.find_text_rect_in(agent_name, false, None).is_some(),
                "Agent card '{agent_name}' must be immediately visible at 1360x840"
            );
        }
        for bottom_cta in ["Custom Session", "Native Shell", "New Project Wizard"] {
            assert!(
                h.find_clickable_for_text(bottom_cta, false, None, true).is_some(),
                "Launchpad bottom CTA '{bottom_cta}' must be visible & clickable at 1360x840 WITHOUT scrolling"
            );
        }

        // Click "Native Shell" on Launchpad -> spawns 1 Custom pane (no scrolling required!)
        h.click_text("Native Shell", true, None);
        assert_eq!(h.app.ws_mgr.active().panes.len(), 1);
        let p1 = h.app.ws_mgr.active().active_pane_id.clone().unwrap();

        // Click Squad Presets in separate workspaces to verify Pair (2), Triad (3), Quad (4)
        for (preset_label, expected_panes) in [
            ("Pair Squad (AGY + Claude)", 2usize),
            ("Full-Stack Triad (3 Agents)", 3usize),
            ("4× Parallel Swarm Grid", 4usize),
        ] {
            let ws_sq = h.app.ws_mgr.create_workspace(Some(preset_label));
            h.step(vec![]);
            h.click_text(preset_label, true, None);
            assert_eq!(
                h.app.ws_mgr.active().panes.len(),
                expected_panes,
                "Preset '{preset_label}' should spawn {expected_panes} panes"
            );
            let sids = h.app.ws_mgr.delete_workspace(&ws_sq);
            h.app.pty_mgr.kill_batch(&sids);
            h.step(vec![]);
        }

        // Back on ws-1 with p1: test Split Right, Split Down, Float, Dock, Maximize, Drag-maximized, Close
        h.app.ws_mgr.switch_workspace("ws-1");
        h.app.ws_mgr.focus_pane(&p1);
        h.step(vec![]);

        let grid_region = Rect::from_min_max(Pos2::new(240.0, 70.0), Pos2::new(1360.0, 840.0));
        h.click_tooltip("Split This Pane Right", Some(grid_region));
        assert_eq!(h.app.ws_mgr.active().panes.len(), 2);

        h.click_tooltip("Split This Pane Down", Some(grid_region));
        assert_eq!(h.app.ws_mgr.active().panes.len(), 3);

        let active_id = h.app.ws_mgr.active().active_pane_id.clone().unwrap();
        let active_sid = h.app.ws_mgr.active_pane().unwrap().session_id.clone();
        if let Some(s3) = h.app.pty_mgr.get(&active_sid) {
            let mut p3_ready = false;
            let p3_start = Instant::now();
            while p3_start.elapsed() < Duration::from_secs(12) {
                s3.paste_and_submit("Write-Host ('P3' + '_RDY')", true);
                if wait_for_transcript_contains(&h.app, &active_sid, "P3_RDY", Duration::from_secs(2)) {
                    p3_ready = true;
                    break;
                }
            }
            assert!(
                p3_ready,
                "p3 shell did not echo P3_RDY; transcript:\n{}",
                s3.extract_clean_transcript(25).join("\n")
            );
        }
        let pane_hdr_region = {
            let pr = h
                .ctx
                .viewport(|vp| vp.prev_pass.widgets.get(terminal_canvas_id(&active_id)).map(|w| w.rect))
                .expect("active pane rect");
            Rect::from_min_max(Pos2::new(pr.left() - 6.0, pr.top() - 40.0), Pos2::new(pr.right() + 6.0, pr.top() + 8.0))
        };
        h.click_tooltip("Detach Floating Window", Some(pane_hdr_region));
        assert!(h.app.ws_mgr.active().panes[&active_id].is_floating);

        h.click_text("Dock", true, Some(grid_region));
        assert!(!h.app.ws_mgr.active().panes[&active_id].is_floating);
        h.settle(2);

        // Recompute header region of active_id AFTER Dock re-layout!
        let docked_hdr_region = {
            let pr = h
                .ctx
                .viewport(|vp| vp.prev_pass.widgets.get(terminal_canvas_id(&active_id)).map(|w| w.rect))
                .expect("docked active pane rect");
            Rect::from_min_max(Pos2::new(pr.left() - 6.0, pr.top() - 40.0), Pos2::new(pr.right() + 6.0, pr.top() + 8.0))
        };

        // Maximize active pane, then drag its header -> must NOT lock keyboard or engage drag_state!
        h.click_tooltip("Maximize / Restore (Alt+M)", Some(docked_hdr_region));
        assert!(h.app.ws_mgr.active().panes[&active_id].is_maximized);
        h.settle(2);

        let hdr_lbl = h
            .find_text_rect_in("System Shell", false, Some(grid_region))
            .expect("maximized pane header title");
        h.drag(
            hdr_lbl.center(),
            Pos2::new(hdr_lbl.center().x + 60.0, hdr_lbl.center().y + 40.0),
            5,
        );
        assert!(
            h.app.drag_state.dragged_pane_id.is_none() && !h.app.drag_state.is_dragging,
            "Dragging a maximized pane header must NOT enter drag_state"
        );
        // Verify keyboard is NOT locked after dragging maximized header
        h.step(vec![Event::Text("echo MAX_DRAG_OK".into())]);
        h.press_key(Modifiers::NONE, Key::Enter);
        assert!(wait_for_transcript_contains(
            &h.app,
            &active_sid,
            "MAX_DRAG_OK",
            Duration::from_secs(5)
        ));

        // Restore & Close pane (recompute header region again after Restore re-layout!)
        let max_hdr_region = Rect::from_min_max(Pos2::new(240.0, 70.0), Pos2::new(1360.0, 125.0));
        h.click_tooltip("Maximize / Restore (Alt+M)", Some(max_hdr_region));
        assert!(!h.app.ws_mgr.active().panes[&active_id].is_maximized);
        let close_hdr_region = {
            let pr = h
                .ctx
                .viewport(|vp| vp.prev_pass.widgets.get(terminal_canvas_id(&active_id)).map(|w| w.rect))
                .expect("restored active pane rect");
            Rect::from_min_max(Pos2::new(pr.left() - 6.0, pr.top() - 40.0), Pos2::new(pr.right() + 6.0, pr.top() + 8.0))
        };
        h.click_tooltip("Close Session (Alt+W)", Some(close_hdr_region));
        assert_eq!(h.app.ws_mgr.active().panes.len(), 2);
        assert!(h.app.pty_mgr.get(&active_sid).is_none());
    }

    #[test]
    fn ui_needs_you_quick_approve_non_occlusion_and_floating_snap_swap() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("quick_approve_snap", 1360.0, 840.0);

        let (p1, s1) = h.spawn_custom_shell_pane();
        let (p2, _s2) = h.spawn_custom_shell_pane();
        h.app.ws_mgr.focus_pane(&p1);
        h.step(vec![]);

        let sess1 = h.app.pty_mgr.get(&s1).unwrap();
        // Pre-warm [Console]::ReadLine() with dynamic marker so echoed command never matches prematurely!
        sess1.paste_and_submit(
            "Write-Host ('QA' + '_WARM'); $null = [Console]::ReadLine(); $p = 'Do you want to ' + 'proceed?'; Write-Host \"$p (y/n)\"; 1..3 | ForEach-Object { $r = [Console]::ReadLine(); Write-Host ('QA_GOT_' + $_ + '_' + $r) }",
            true,
        );
        assert!(wait_for_transcript_contains(&h.app, &s1, "QA_WARM", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(80));
        sess1.write_bytes(b"\r");
        assert!(
            wait_until(Duration::from_secs(5), || {
                sess1.activity_state(false) == AgentActivityState::NeedsYou
            }),
            "p1 must reach NeedsYou; transcript:\n{}",
            sess1.extract_clean_transcript(30).join("\n")
        );
        h.settle(3);

        // Open In-Pane Search on p1 simultaneously -> verify Quick-Approve does NOT occlude Search Bar!
        h.app.pane_ui.entry(p1.clone()).or_default().search_open = true;
        h.settle(3);
        let search_x_btn = h
            .find_clickable_for_text("✕", true, None, true)
            .expect("Search close button");
        let approve_btn = h
            .find_clickable_for_text("✓ Approve (y)", false, None, true)
            .or_else(|| h.find_clickable_for_text("✓ y", false, None, true))
            .expect("Quick-Approve button");
        assert!(
            approve_btn.interact_rect.top() >= search_x_btn.interact_rect.bottom(),
            "Quick-Approve ({:?}) occluded Search Bar ({:?})!",
            approve_btn.interact_rect,
            search_x_btn.interact_rect
        );
        h.app.pane_ui.entry(p1.clone()).or_default().search_open = false;
        h.settle(3);

        // Test Approve (y) on tiled pane -> sends "y\r"
        h.click_text("✓ Approve (y)", false, None);
        assert!(
            wait_for_transcript_contains(&h.app, &s1, "QA_GOT_1_y", Duration::from_secs(4)),
            "Missing QA_GOT_1_y; transcript:\n{}",
            sess1.extract_clean_transcript(30).join("\n")
        );

        // Drain lines 2 and 3 of the loop cleanly before floating test:
        sess1.write_bytes(b"n\r\r");
        assert!(wait_for_transcript_contains(&h.app, &s1, "QA_GOT_3_", Duration::from_secs(4)));

        h.app.ws_mgr.toggle_floating(&p1);
        h.settle(3);
        // Let ConPTY resize redraw settle before triggering NeedsYou on the narrower floating pane
        sess1.paste_and_submit("Write-Host ('FLT' + '_PING')", true);
        assert!(wait_for_transcript_contains(&h.app, &s1, "FLT_PING", Duration::from_secs(5)));
        sess1.paste_and_submit(
            "$p = 'Do you want to ' + 'proceed?'; Write-Host ($p + ' (y/n)'); $a = [Console]::ReadLine(); Write-Host ('FLOAT_N_' + $a); Start-Sleep -Milliseconds 300; Write-Host ($p + ' [y/n]'); $b = [Console]::ReadLine(); Write-Host ('FLOAT_ENT_[' + $b + ']')",
            true,
        );
        assert!(
            wait_until(Duration::from_secs(8), || {
                sess1.activity_state(false) == AgentActivityState::NeedsYou
            }),
            "Floating p1 must reach NeedsYou (1st); transcript:\n{}",
            sess1.extract_clean_transcript(30).join("\n")
        );
        h.settle(3);

        let deny_w = h.find_clickable_for_text("✕ n", true, None, true).expect("✕ n btn");
        let deny_center = deny_w.interact_rect.center();
        let before_widgets: Vec<String> = h
            .all_clickable_widgets(true)
            .into_iter()
            .filter(|(_, w)| w.interact_rect.contains(deny_center))
            .map(|(l, w)| format!("{:?}:{:?}:{:?}", l.order, w.id, w.interact_rect))
            .collect();
        h.click_pos(deny_center);
        assert!(
            wait_for_transcript_contains(&h.app, &s1, "FLOAT_N_n", Duration::from_secs(5)),
            "Missing FLOAT_N_n after clicking {:?} (act_t={:?}, act_f={:?}, still_btn={:?}, widgets_at={before_widgets:?}); transcript:\n{}",
            deny_w.interact_rect,
            sess1.activity_state(true),
            sess1.activity_state(false),
            h.find_clickable_for_text("✕ n", true, None, true).map(|w| w.interact_rect),
            sess1.extract_clean_transcript(35).join("\n")
        );
        assert!(
            wait_until(Duration::from_secs(6), || {
                sess1.activity_state(false) == AgentActivityState::NeedsYou
            }),
            "Floating p1 must reach NeedsYou (2nd); transcript:\n{}",
            sess1.extract_clean_transcript(30).join("\n")
        );
        h.settle(3);
        let enter_btn = h
            .find_clickable_for_text("↵", true, None, true)
            .expect("Quick-Approve Enter button on floating pane");
        h.click_pos(enter_btn.interact_rect.center());
        assert!(
            wait_for_transcript_contains(&h.app, &s1, "FLOAT_ENT_[]", Duration::from_secs(5)),
            "Missing FLOAT_ENT_[]; transcript:\n{}",
            sess1.extract_clean_transcript(35).join("\n")
        );

        // Now test Floating Snap -> Swap onto tiled p2 WITHOUT zombie eviction!
        let snap_rect = h
            .find_text_rect_in("Snap", true, None)
            .expect("Floating Snap handle");
        let p2_term_rect = h
            .ctx
            .viewport(|vp| {
                vp.prev_pass
                    .widgets
                    .get(terminal_canvas_id(&p2))
                    .map(|w| w.rect)
            })
            .expect("p2 canvas rect");
        assert!(h.app.ws_mgr.active().panes[&p1].is_floating);
        assert!(!h.app.ws_mgr.active().panes[&p2].is_floating);

        h.drag(snap_rect.center(), p2_term_rect.center(), 8);

        let panes = &h.app.ws_mgr.active().panes;
        assert_eq!(panes.len(), 2, "Floating Snap->Swap must NEVER evict target pane!");
        assert!(!panes[&p1].is_floating, "Floating source p1 should now be tiled");
        assert!(panes[&p2].is_floating, "Swapped target p2 must now be floating, not zombie!");
        assert!(h.app.pty_mgr.get(&panes[&p2].session_id).is_some());
    }

    #[test]
    fn ui_terminal_search_escape_no_leak_toolbar_scrollback_and_restart() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("term_ctrl", 1360.0, 840.0);
        let (p1, s1) = h.spawn_custom_shell_pane();
        let sess1 = h.app.pty_mgr.get(&s1).unwrap();

        // Populate text using [char]65/[char]97 so echoed command never duplicates 'Alpha'/'alpha' matches!
        sess1.paste_and_submit("Write-Host ('SEARCH_TARGET_' + [char]65 + 'lpha_123'); Write-Host ('search_target_' + [char]97 + 'lpha_123')", true);
        assert!(wait_for_transcript_contains(&h.app, &s1, "search_target_alpha_123", Duration::from_secs(8)));

        // Ctrl+F opens Search bar
        h.press_key(CTRL_MOD, Key::F);
        assert!(h.app.pane_ui[&p1].search_open);
        h.step(vec![Event::Text("Alpha".into())]);
        h.step(vec![]);
        assert_eq!(h.app.pane_ui[&p1].search_query, "Alpha");
        assert!(h.find_text_rect_in("1/2", false, None).is_some(), "Case-insensitive search should match 2 occurrences");

        // Toggle Match Case ("Aa") -> drops to 1 match
        h.click_text("Aa", true, None);
        assert!(h.app.pane_ui[&p1].match_case);
        assert!(h.find_text_rect_in("1/1", false, None).is_some());

        // Toggle Whole Word ("W") -> 0 matches for partial "Alpha"
        h.click_text("W", true, None);
        assert!(h.app.pane_ui[&p1].whole_word);
        assert!(h.find_text_rect_in("0", true, None).is_some());
        h.click_text("W", true, None);
        h.click_text("Aa", true, None);

        // Toggle Regex (".*") and test invalid regex error badge "ERR"
        h.click_text(".*", true, None);
        assert!(h.app.pane_ui[&p1].use_regex);
        h.type_into_field("Alpha", "[unclosed", None);
        assert!(h.find_text_rect_in("ERR", true, None).is_some());
        h.click_text(".*", true, None);

        // Close Search via "✕" button -> returns focus to terminal
        h.click_text("✕", true, None);
        assert!(!h.app.pane_ui[&p1].search_open);
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p1)));

        // Pre-warm [Console]::ReadKey($true) with dynamic markers so echoed command never matches prematurely!
        sess1.paste_and_submit(
            "Write-Host ('RK' + '_WARM'); [void][Console]::ReadKey($true); Write-Host ('RK' + '_READY'); while ($true) { $k = [Console]::ReadKey($true); Write-Host ('KEY:' + [int]$k.KeyChar); if ([int]$k.KeyChar -eq 113) { break } }",
            true,
        );
        assert!(wait_for_transcript_contains(&h.app, &s1, "RK_WARM", Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(80));
        sess1.write_bytes(b"x");
        assert!(wait_for_transcript_contains(&h.app, &s1, "RK_READY", Duration::from_secs(5)));
        h.press_key(CTRL_MOD, Key::F);
        assert!(h.app.pane_ui[&p1].search_open);
        h.settle(2);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.pane_ui[&p1].search_open);
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p1)));

        sess1.write_bytes(b"q");
        assert!(
            wait_for_transcript_contains(&h.app, &s1, "KEY:113", Duration::from_secs(5)),
            "Missing KEY:113 (exited={:?}); transcript:\n{}",
            sess1.is_exited(),
            sess1.extract_clean_transcript(40).join("\n")
        );
        let tx = sess1.extract_clean_transcript(100).join("\n");
        assert!(!tx.contains("KEY:27"), "Terminal Search Escape leaked \\x1b into ConPTY!\n{tx}");

        // Hover pointer inside pane so Quick Toolbar (🔍 / ⌫ / − / +) appears
        let pane_rect = h
            .ctx
            .viewport(|vp| {
                vp.prev_pass
                    .widgets
                    .get(terminal_canvas_id(&p1))
                    .map(|w| w.rect)
            })
            .expect("pane rect");
        h.step(vec![Event::PointerMoved(pane_rect.center())]);
        let orig_font = h.app.ws_mgr.active().panes[&p1].font_size;
        h.click_text("+", true, Some(pane_rect));
        assert!((h.app.ws_mgr.active().panes[&p1].font_size - (orig_font + 1.0)).abs() < 0.01);
        h.step(vec![Event::PointerMoved(pane_rect.center())]);
        h.click_text("−", true, Some(pane_rect));
        assert!((h.app.ws_mgr.active().panes[&p1].font_size - orig_font).abs() < 0.01);

        // Quick Toolbar 🔍 button toggles Search
        h.step(vec![Event::PointerMoved(pane_rect.center())]);
        h.click_text("🔍", true, Some(pane_rect));
        assert!(h.app.pane_ui[&p1].search_open);
        h.press_key(Modifiers::NONE, Key::Escape);

        // Generate scrollback lines, scroll up with mouse wheel -> Scrollback Pill -> click "Bottom"
        sess1.paste_and_submit(
            "1..60 | ForEach-Object { Write-Host \"SB_LINE_$_\" }",
            true,
        );
        assert!(wait_for_transcript_contains(&h.app, &s1, "SB_LINE_60", Duration::from_secs(10)));
        h.step(vec![
            Event::PointerMoved(pane_rect.center()),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 90.0),
                modifiers: Modifiers::NONE,
            },
        ]);
        h.step(vec![]);
        assert!(sess1.parser.lock().unwrap().screen().scrollback() > 0);
        assert!(h.find_text_rect_in("lines", false, Some(pane_rect)).is_some());
        h.click_text("Bottom", true, Some(pane_rect));
        assert_eq!(sess1.parser.lock().unwrap().screen().scrollback(), 0);

        // Quick Toolbar ⌫ clears display
        h.step(vec![Event::PointerMoved(pane_rect.center())]);
        h.click_text("⌫", true, Some(pane_rect));
        let post_clear = sess1.extract_clean_transcript(50).join("\n");
        assert!(!post_clear.contains("SB_LINE_60"), "Quick Toolbar clear must clear display");

        // Exit shell -> automatic ConPTY exit detection triggers "↺ Restart Session" banner -> click Restart -> new live session!
        std::thread::sleep(Duration::from_millis(200));
        sess1.write_bytes(b"\x03");
        std::thread::sleep(Duration::from_millis(200));
        sess1.write_bytes(b"Write-Host ('BYE' + '_NOW'); exit 0\r");
        assert!(
            wait_for_transcript_contains(&h.app, &s1, "BYE_NOW", Duration::from_secs(10)),
            "exit 0 command did not run; transcript:\n{}",
            sess1.extract_clean_transcript(25).join("\n")
        );
        assert!(
            wait_until(Duration::from_secs(6), || {
                h.step(vec![]);
                sess1.is_exited() == Some(0)
            }),
            "ConPTY exit 0 must automatically update sess1.is_exited() to Some(0)"
        );
        h.step(vec![]);
        assert!(
            h.find_clickable_for_text("Restart", false, Some(pane_rect), true).is_some(),
            "'↺ Restart Session' exit banner must appear automatically after ConPTY exit 0"
        );
        h.click_text("Restart", false, Some(pane_rect));
        let new_sid = h.app.ws_mgr.active().panes[&p1].session_id.clone();
        assert_ne!(new_sid, s1, "Restart must spawn a new ConPTY session ID");
        let new_sess = h.app.pty_mgr.get(&new_sid).unwrap();
        assert!(new_sess.is_exited().is_none());
    }
}

#[cfg(test)]
mod pillar_a_modes_drawers_modals_tests {
    use super::*;

    #[test]
    fn ui_board_mode_crud_dispatch_guard_jump_and_delete_confirm() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new_with_git_repo("board_mode", 1360.0, 840.0);
        // Keep starter tasks present to verify multi-card vertical stacking & all 4 Kanban columns cleanly!
        assert!(h.app.task_mgr.tasks.len() >= 2, "Expected starter tasks seeded");
        h.click_text("Board", true, Some(h.header_region()));
        assert_eq!(h.app.mode, WorkspaceMode::Board);

        // Verify all 4 column headers ("BACKLOG", "IN PROGRESS", "NEEDS REVIEW", "SHIPPED") and starter badges ("HERMES"/"SHELL") lay out cleanly at 1360x840
        let col_rects: Vec<Rect> = ["BACKLOG", "IN PROGRESS", "NEEDS REVIEW", "SHIPPED"]
            .into_iter()
            .map(|hdr| {
                h.find_text_rect_in(hdr, true, None)
                    .unwrap_or_else(|| panic!("Board column '{hdr}' missing at 1360x840"))
            })
            .collect();
        for pair in col_rects.windows(2) {
            assert!(
                pair[0].right() < pair[1].left(),
                "Kanban column headers overlapped/crushed: {:?} vs {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(
            h.find_text_rect_in("AGY", true, None).is_some()
                && h.find_text_rect_in("CLAUDE", true, None).is_some(),
            "Starter card badges 'AGY' & 'CLAUDE' must both render visibly at 1360x840"
        );
        h.assert_no_clipped_controls("Board mode 1360x840 initial");

        // Helper closures that pick the exact card header/footer widget for a named card title in its column!
        let card_col_bounds = |tr: Rect| -> (f32, f32) {
            let min_x = tr.left() - 26.0;
            let next_left = col_rects
                .iter()
                .map(|r| r.left())
                .find(|&lx| lx > tr.center().x + 40.0);
            let max_x = next_left.map(|lx| lx - 20.0).unwrap_or(tr.left() + 260.0);
            (min_x, max_x)
        };
        let card_footer_widget = |h: &UiHarness, card_title: &str, needle: &str| -> WidgetRect {
            let tr = h
                .find_text_rect_in(card_title, true, None)
                .unwrap_or_else(|| panic!("Card '{card_title}' title not found"));
            let (min_x, max_x) = card_col_bounds(tr);
            h.find_clickable_widgets_for_all_text_matches(needle, true, None)
                .into_iter()
                .filter(|(_, w)| {
                    let cx = w.interact_rect.center().x;
                    cx >= min_x && cx <= max_x && w.interact_rect.top() >= tr.top()
                })
                .min_by(|(_, a), (_, b)| a.interact_rect.top().total_cmp(&b.interact_rect.top()))
                .unwrap_or_else(|| panic!("Footer '{needle}' not found for card '{card_title}'"))
                .1
        };
        let card_header_widget = |h: &UiHarness, card_title: &str, needle: &str| -> WidgetRect {
            let tr = h
                .find_text_rect_in(card_title, true, None)
                .unwrap_or_else(|| panic!("Card '{card_title}' title not found"));
            let (min_x, max_x) = card_col_bounds(tr);
            h.find_clickable_widgets_for_all_text_matches(needle, true, None)
                .into_iter()
                .filter(|(_, w)| {
                    let cx = w.interact_rect.center().x;
                    cx >= min_x && cx <= max_x && w.interact_rect.center().y <= tr.center().y
                })
                .max_by(|(_, a), (_, b)| a.interact_rect.center().y.total_cmp(&b.interact_rect.center().y))
                .unwrap_or_else(|| panic!("Header '{needle}' not found for card '{card_title}'"))
                .1
        };

        // "+ New Agent Brief" / "Cancel"
        h.click_text("+ New Agent Brief", true, None);
        assert!(h.app.board_ui.creating);
        h.click_text("Cancel", true, None);
        assert!(!h.app.board_ui.creating);

        // Open form, verify "Add to Backlog" disabled when empty
        h.click_text("+ New Agent Brief", true, None);
        let add_disabled = h
            .find_clickable_for_text("Add to Backlog", true, None, false)
            .expect("Add to Backlog button");
        assert!(!add_disabled.enabled);

        // Fill form fields & Add to Backlog (without worktree first to test Backlog CRUD)
        h.type_into_field("Implement OAuth2", "QA Backlog Task", None);
        h.type_into_field("Structured Brief:", "Verify board CRUD & dispatch", None);
        h.click_text("HERMES", true, None);
        h.click_text("Isolate in Git Worktree", false, None); // uncheck
        h.click_text("Add to Backlog", true, None);
        assert!(!h.app.board_ui.creating);
        let created_id = h
            .app
            .task_mgr
            .tasks
            .iter()
            .find(|t| t.title == "QA Backlog Task")
            .expect("created task")
            .id
            .clone();

        // Scroll Backlog column down slightly if needed so newly appended bottom card is visible & clickable
        for _ in 0..6 {
            if h.find_clickable_for_text("QA Backlog Task", true, None, true).is_some()
                || h.find_text_rect_in("QA Backlog Task", true, None).is_some()
            {
                break;
            }
            if let Some(bl) = h.find_text_rect_in("BACKLOG", true, None) {
                h.step(vec![
                    Event::PointerMoved(Pos2::new(bl.center().x + 40.0, bl.bottom() + 120.0)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -140.0),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                h.settle(2);
            }
        }

        // Edit / Save (target exact card header "✎" above "QA Backlog Task")
        let edit_btn = card_header_widget(&h, "QA Backlog Task", "✎");
        h.click_pos(edit_btn.interact_rect.center());
        assert_eq!(h.app.board_ui.editing_task_id.as_deref(), Some(created_id.as_str()));
        h.type_into_topmost_field("QA Backlog Task", "QA Edited Task", None);
        h.click_text("💾 Save Task Changes", true, None);
        assert!(
            h.app.task_mgr.tasks.iter().any(|t| t.title == "QA Edited Task"),
            "Edit failed; board_ui.form_title={:?}",
            h.app.board_ui.form_title
        );

        // Strict Round 2 check: Backlog card "→" MUST NOT overlap "▶ Dispatch", and clicking "→" advances status!
        let arrow_btn = card_footer_widget(&h, "QA Edited Task", "→");
        let disp_btn = card_footer_widget(&h, "QA Edited Task", "▶ Dispatch");
        assert!(
            !arrow_btn.interact_rect.intersects(disp_btn.interact_rect),
            "Backlog '→' {:?} overlapped '▶ Dispatch' {:?}",
            arrow_btn.interact_rect,
            disp_btn.interact_rect
        );
        h.click_pos(arrow_btn.interact_rect.center());
        assert_eq!(
            h.app.task_mgr.tasks.iter().find(|t| t.id == created_id).unwrap().status,
            KanbanStatus::InProgress,
            "Clicking Backlog '→' must advance task to InProgress without hitting Dispatch!"
        );

        // Strict Round 2 check: InProgress card "←" MUST NOT overlap "▶ Dispatch", and clicking "←" returns to Backlog!
        let left_btn = card_footer_widget(&h, "QA Edited Task", "←");
        let inprog_disp = card_footer_widget(&h, "QA Edited Task", "▶ Dispatch");
        assert!(
            !left_btn.interact_rect.intersects(inprog_disp.interact_rect),
            "InProgress '←' {:?} overlapped '▶ Dispatch' {:?}",
            left_btn.interact_rect,
            inprog_disp.interact_rect
        );
        h.click_pos(left_btn.interact_rect.center());
        assert_eq!(
            h.app.task_mgr.tasks.iter().find(|t| t.id == created_id).unwrap().status,
            KanbanStatus::Backlog,
            "Clicking InProgress '←' must move task back to Backlog!"
        );

        // Advance back to InProgress via "→" UI click, then test Delete confirmation -> Cancel -> Delete!
        let arrow_again = card_footer_widget(&h, "QA Edited Task", "→");
        h.click_pos(arrow_again.interact_rect.center());
        assert_eq!(
            h.app.task_mgr.tasks.iter().find(|t| t.id == created_id).unwrap().status,
            KanbanStatus::InProgress
        );
        let del_btn = card_header_widget(&h, "QA Edited Task", "×");
        h.click_pos(del_btn.interact_rect.center());
        assert_eq!(h.app.board_ui.confirm_delete_id.as_deref(), Some(created_id.as_str()));
        h.click_text("Cancel", true, None);
        assert!(h.app.task_mgr.tasks.iter().any(|t| t.id == created_id));
        let del_btn2 = card_header_widget(&h, "QA Edited Task", "×");
        h.click_pos(del_btn2.interact_rect.center());
        h.click_text("Delete", true, None);
        assert!(!h.app.task_mgr.tasks.iter().any(|t| t.id == created_id));

        // Worktree Dispatch duplicate-guard: add Custom task with isolate_worktree=true
        let wt_task = h.app.task_mgr.add_task(
            "Worktree Guard Task",
            "Test worktree dispatch guard",
            AgentType::Custom,
            true,
        );
        h.step(vec![]);
        for _ in 0..6 {
            if h.find_text_rect_in("Worktree Guard Task", true, None).is_some() {
                let wt_r = h.find_text_rect_in("Worktree Guard Task", true, None).unwrap();
                if wt_r.bottom() < 740.0 {
                    break;
                }
            }
            if let Some(bl) = h.find_text_rect_in("BACKLOG", true, None) {
                h.step(vec![
                    Event::PointerMoved(Pos2::new(bl.center().x + 40.0, bl.bottom() + 120.0)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -140.0),
                        modifiers: Modifiers::NONE,
                    },
                ]);
                h.settle(2);
            }
        }
        let wt_disp = card_footer_widget(&h, "Worktree Guard Task", "▶ Dispatch");
        h.click_pos(wt_disp.interact_rect.center());
        assert!(
            h.app.board_ui.dispatching_ids.contains(&wt_task.id)
                || h.app.mode == WorkspaceMode::Code,
            "Dispatch must track dispatching_ids or complete spawn"
        );
        if h.app.board_ui.dispatching_ids.contains(&wt_task.id) {
            let prov_btn = h
                .find_clickable_for_text("⏳ Provisioning...", true, None, false)
                .expect("Provisioning button");
            assert!(!prov_btn.enabled, "Duplicate Dispatch must be disabled while provisioning");
        }
        assert!(
            wait_until(Duration::from_secs(12), || {
                h.step(vec![]);
                h.app.mode == WorkspaceMode::Code
                    && h.app
                        .task_mgr
                        .tasks
                        .iter()
                        .find(|t| t.id == wt_task.id)
                        .and_then(|t| t.linked_pane_id.as_ref())
                        .is_some()
            }),
            "Worktree task dispatch should complete and link pane"
        );
        let linked = h
            .app
            .task_mgr
            .tasks
            .iter()
            .find(|t| t.id == wt_task.id)
            .unwrap()
            .clone();
        assert!(linked.worktree_path.is_some());

        // Switch back to Board: verify 860x560 layout, non-clipping, SHELL card visibility, & horizontal scroll to SHIPPED!
        h.click_text("Board", true, Some(h.header_region()));
        h.set_size(860.0, 560.0);
        h.assert_no_clipped_controls("Board mode 860x560");
        assert!(
            h.find_text_rect_in("SHELL", true, None).is_some(),
            "SHELL badge in Backlog must fit cleanly within 860x560 card width"
        );
        let mut shipped_visible_at_860 = h.find_text_rect_in("SHIPPED", true, None).is_some();
        if !shipped_visible_at_860 {
            if let Some(bl) = h.find_text_rect_in("BACKLOG", true, None) {
                for _ in 0..10 {
                    h.step(vec![
                        Event::PointerMoved(Pos2::new(bl.center().x + 80.0, bl.bottom() + 80.0)),
                        Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(-180.0, 0.0),
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                    h.settle(2);
                    if h.find_text_rect_in("SHIPPED", true, None).is_some() {
                        shipped_visible_at_860 = true;
                        break;
                    }
                }
            }
        }
        assert!(shipped_visible_at_860, "SHIPPED column must scroll cleanly into view at 860x560");

        h.set_size(1360.0, 840.0);
        h.settle(2);
        h.click_text("↗ Terminal", true, None);
        assert_eq!(h.app.mode, WorkspaceMode::Code);
        assert_eq!(
            h.app.ws_mgr.active().active_pane_id.as_deref(),
            linked.linked_pane_id.as_deref()
        );

        // Also verify "▶ Create & Dispatch Now" (non-worktree Custom task routes brief to Scratchpad cleanly)
        h.click_text("Board", true, Some(h.header_region()));
        h.click_text("+ New Agent Brief", true, None);
        h.type_into_field("Implement OAuth2", "Direct Create Dispatch", None);
        h.type_into_field("Structured Brief:", "Brief payload for create & dispatch", None);
        h.click_text("Isolate in Git Worktree", false, None);
        h.click_text("▶ Create & Dispatch Now", true, None);
        assert_eq!(h.app.mode, WorkspaceMode::Code);
        assert_eq!(h.app.ws_mgr.active().panes.len(), 2);
    }

    #[test]
    fn ui_thread_mode_numeric_order_actions_exited_disabled_and_ctrl_enter() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("thread_mode", 1360.0, 840.0);

        // Insert 11 panes (pane-2..pane-12) so numeric pill order vs lexicographical ("pane-10" < "pane-2") is proven!
        let mut pane_ids = Vec::new();
        for idx in 0..10 {
            let pid = h.app.ws_mgr.insert_pane_into_workspace(
                None,
                format!("mock-thread-{idx}"),
                AgentType::Agy,
                format!("AGY-{idx}"),
                None,
                None,
                h.space_dir.to_string_lossy().to_string(),
                vec![],
                SplitDirection::Horizontal,
            );
            pane_ids.push(pid);
        }
        let (live_pid, live_sid) = h.spawn_custom_shell_pane();
        let sess = h.app.pty_mgr.get(&live_sid).unwrap();
        sess.paste_and_submit(
            "Write-Host ('THR' + '_WARM'); $null = [Console]::ReadLine(); Write-Host ('THREAD' + '_LINE_1'); $l = [Console]::ReadLine(); Write-Host ('THREAD_GOT:' + $l); $l2 = [Console]::ReadLine(); Write-Host ('THREAD_COMP:' + $l2)",
            true,
        );
        assert!(wait_for_transcript_contains(&h.app, &live_sid, "THR_WARM", Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(80));
        sess.write_bytes(b"\r");
        assert!(wait_for_transcript_contains(
            &h.app,
            &live_sid,
            "THREAD_LINE_1",
            Duration::from_secs(10)
        ));

        h.click_text("Thread", true, Some(h.header_region()));
        assert_eq!(h.app.mode, WorkspaceMode::Thread);

        // Verify numeric pill order left-to-right across #1..#10 (scrolling horizontal bar if overflowed):
        let pill_bar_pos = h
            .find_text_rect_in("Antigravity #1", true, None)
            .unwrap_or_else(|| {
                let ts: Vec<String> = h
                    .collect_texts()
                    .into_iter()
                    .filter(|(_, r, _)| r.center().y < 200.0)
                    .map(|(s, r, _)| format!("{s:?}@{:.0},{:.0}", r.center().x, r.center().y))
                    .collect();
                panic!("First Thread pill 'Antigravity #1' not found; top texts: {ts:?}");
            })
            .center();
        let mut prev_x = f32::NEG_INFINITY;
        for num in 1..=10usize {
            let label = format!("Antigravity #{num}");
            if h.find_text_rect_in(&label, true, None).is_none() {
                for _ in 0..4 {
                    h.step(vec![
                        Event::PointerMoved(pill_bar_pos),
                        Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(-160.0, 0.0),
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                }
                h.step(vec![]);
                prev_x = f32::NEG_INFINITY; // scrolled viewport, re-baseline relative X order
            }
            let r = h
                .find_text_rect_in(&label, true, None)
                .unwrap_or_else(|| panic!("Missing Thread pill {label}"));
            assert!(
                r.left() > prev_x,
                "Thread pills were not sorted numerically at {label} (left={} <= prev={prev_x})",
                r.left()
            );
            prev_x = r.left();
        }
        // Switch back to the live pane #11 (last pane added) if #1..#10 was focused earlier
        let _ = &pane_ids;

        // Save to Scratchpad -> must open Scratchpad and set tab_vault = false!
        h.app.scratchpad_ui.tab_vault = true;
        h.click_text("Save to Scratchpad", true, None);
        assert!(h.app.is_scratchpad_open);
        assert!(!h.app.scratchpad_ui.tab_vault, "Save to Scratchpad must switch to Scratchpad tab (tab_vault=false)");
        assert!(h.app.scratchpad_ui.scratchpad_text.contains("THREAD_LINE_1"));
        h.app.is_scratchpad_open = false;
        h.settle(3);

        // Copy Transcript (under CLIPBOARD_LOCK) -> Toast MUST NOT occlude "➤ Dispatch to Agent  (Ctrl+Enter)"!
        {
            let _guard = CLIPBOARD_LOCK.lock().unwrap();
            h.click_text("Copy Transcript", true, None);
            assert!(h.app.toast.is_some());
        }
        let disp_check = h
            .find_clickable_for_text("➤ Dispatch to Agent  (Ctrl+Enter)", true, None, false)
            .expect("Dispatch btn while toast active");
        assert_eq!(
            h.ctx.layer_id_at(disp_check.interact_rect.center()),
            Some(disp_check.layer_id),
            "aqro_toast_banner must not cover or steal hit-test from Dispatch to Agent"
        );

        // Approve (y) -> live session receives "y\r"
        let thr_ap = h.find_clickable_for_text("✓ Approve (y)", true, None, true).expect("Thread approve");
        h.click_pos(thr_ap.interact_rect.center());
        assert!(
            wait_for_transcript_contains(&h.app, &live_sid, "THREAD_GOT:y", Duration::from_secs(10)),
            "Missing THREAD_GOT:y (active_pane={:?}, live_pid={live_pid}); transcript:\n{}",
            h.app.ws_mgr.active().active_pane_id,
            sess.extract_clean_transcript(35).join("\n")
        );

        // Composer Ctrl+Enter & Dispatch button
        h.type_into_field("Compose a multi-step prompt", "HELLO_CTRL_ENTER", None);
        h.press_key(CTRL_MOD, Key::Enter);
        assert!(h.app.thread_ui.composer_input.is_empty());
        assert!(wait_for_transcript_contains(
            &h.app,
            &live_sid,
            "THREAD_COMP:HELLO_CTRL_ENTER",
            Duration::from_secs(10)
        ));

        // Composer Dispatch button clicked IMMEDIATELY after Copy Transcript while toast is STILL active!
        sess.paste_and_submit("Write-Host ('BTN' + '_READY'); $x = [Console]::ReadLine(); Write-Host ('BTN_COMP:' + $x)", true);
        assert!(wait_for_transcript_contains(&h.app, &live_sid, "BTN_READY", Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(120));
        h.type_into_field("Compose a multi-step prompt", "HELLO_BTN", None);
        {
            let _guard = CLIPBOARD_LOCK.lock().unwrap();
            h.click_text("Copy Transcript", true, None);
        }
        assert!(
            h.app.toast.is_some(),
            "Toast should be actively displayed right before clicking Dispatch to Agent"
        );
        let disp_w = h
            .find_clickable_for_text("➤ Dispatch to Agent  (Ctrl+Enter)", true, None, true)
            .expect("Dispatch to Agent btn");
        let disp_lat = h.ctx.layer_id_at(disp_w.interact_rect.center());
        assert_eq!(disp_lat, Some(disp_w.layer_id), "Toast overlapped Dispatch layer hit-test");
        h.click_pos(disp_w.interact_rect.center());
        assert!(
            h.app.thread_ui.composer_input.is_empty(),
            "Clicking Dispatch to Agent while toast active at {:?} (w.layer={:?}, lat={:?}, toast={:?}) did not clear composer_input={:?}",
            disp_w.interact_rect,
            disp_w.layer_id,
            disp_lat,
            h.app.toast,
            h.app.thread_ui.composer_input
        );
        assert!(
            wait_for_transcript_contains(&h.app, &live_sid, "BTN_COMP:HELLO_BTN", Duration::from_secs(10)),
            "Missing BTN_COMP:HELLO_BTN; transcript:\n{}",
            sess.extract_clean_transcript(35).join("\n")
        );

        // Test 860x560 layout zero clipping
        h.set_size(860.0, 560.0);
        h.assert_no_clipped_controls("Thread mode at 860x560");
        h.set_size(1360.0, 840.0);

        // Exited session: Approve / Reject / Interrupt buttons MUST be disabled!
        if let Ok(mut ex) = sess.exited.lock() {
            *ex = Some(0);
        }
        h.step(vec![]);
        for label in ["✓ Approve (y)", "✕ Reject (n)", "⏹ Interrupt"] {
            let w = h
                .find_clickable_for_text(label, true, None, false)
                .unwrap_or_else(|| panic!("Missing Thread button '{label}'"));
            assert!(!w.enabled, "Button '{label}' must be disabled when session exited!");
        }

        // "⫼ View in Tiled Grid" switches back to Code mode
        h.click_text("⫼ View in Tiled Grid", true, None);
        assert_eq!(h.app.mode, WorkspaceMode::Code);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(live_pid.as_str()));
    }

    #[test]
    fn ui_git_drawer_changes_worktrees_and_diff_modal() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new_with_git_repo("git_ui", 1360.0, 840.0);

        // Create second branch + linked worktree + stale prunable worktree + working changes
        assert!(run_git_cli(&h.space_dir, &["branch", "feat-b"]).status.success());
        let (wt_path, _wt_br) =
            provision_git_worktree(&h.space_dir.to_string_lossy(), "ui-wt").expect("wt1");
        let (stale_wt_path, stale_br) =
            provision_git_worktree(&h.space_dir.to_string_lossy(), "stale-wt").expect("wt2");
        std::fs::remove_dir_all(&stale_wt_path).unwrap();

        std::fs::write(h.space_dir.join("tracked.txt"), "base-one\nmodified-line\n").unwrap();
        std::fs::write(h.space_dir.join("untracked.txt"), "new untracked\n").unwrap();

        // Open Git drawer & refresh
        h.click_tooltip("Git Source Control", Some(h.header_region()));
        assert!(h.app.is_git_open);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.unstaged.iter().any(|f| f.path == "tracked.txt")
                && h.app.git_status.untracked.iter().any(|f| f.path == "untracked.txt")
        }));

        let drawer_reg = Rect::from_min_max(Pos2::new(980.0, 44.0), Pos2::new(1360.0, 840.0));

        // Click untracked.txt to open Diff Modal -> "+ Stage File" stages & closes
        h.click_text("untracked.txt", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.diff_modal.is_some()
        }));
        h.step(vec![]); // Render the newly arrived diff_modal frame
        h.click_text("+ Stage File", true, None);
        assert!(h.app.git_ui.diff_modal.is_none());
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.staged.iter().any(|f| f.path == "untracked.txt")
        }));

        // Click staged untracked.txt -> Diff Modal shows "− Unstage File" -> click it
        h.click_text("untracked.txt", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.diff_modal.is_some()
        }));
        h.step(vec![]); // Render diff_modal
        h.click_text("− Unstage File", true, None);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.untracked.iter().any(|f| f.path == "untracked.txt")
        }));

        // Open Diff Modal on tracked.txt -> test inline Discard confirm + Escape cancelling confirm before closing modal!
        h.click_text("tracked.txt", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.diff_modal.is_some()
        }));
        h.step(vec![]); // Render diff_modal
        h.click_text("↺ Discard Changes", true, None);
        assert!(h.app.git_ui.diff_confirm_discard);
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.git_ui.diff_confirm_discard);
        assert!(h.app.git_ui.diff_modal.is_some(), "First Escape must only close discard confirmation");
        h.click_text("↺ Discard Changes", true, None);
        h.click_text("Discard Permanently", true, None);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.unstaged.is_empty()
        }));
        assert_eq!(
            std::fs::read_to_string(h.space_dir.join("tracked.txt"))
                .unwrap()
                .replace("\r\n", "\n"),
            "base-one\nbase-two\n"
        );

        // Drawer Discard confirm -> Cancel preserves untracked.txt
        let discard_icon = h
            .find_clickable_for_text("↺", true, Some(drawer_reg), true)
            .expect("Discard icon in Git drawer");
        h.click_pos(discard_icon.interact_rect.center());
        assert_eq!(h.app.git_ui.confirm_discard_path.as_deref(), Some("untracked.txt"));
        h.click_text("Cancel", true, Some(drawer_reg));
        assert!(h.space_dir.join("untracked.txt").exists());

        // Stage All, type commit message, test Commit preserves message until CommitSucceeded!
        h.click_text("+ All", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            !h.app.git_status.staged.is_empty()
        }));
        h.type_into_field("Commit message...", "feat: ui git commit", Some(drawer_reg));
        h.click_text("✓ Commit", true, Some(drawer_reg));
        // Before polling worker's CommitSucceeded, commit_message is preserved; once CommitSucceeded arrives it clears!
        assert_eq!(h.app.git_ui.commit_message, "feat: ui git commit");
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.commit_message.is_empty()
                && h.app.git_commits.iter().any(|c| c.message == "feat: ui git commit")
        }));

        // Push confirmation -> Confirm Push (no remote -> error toast, no hang)
        h.click_tooltip("Push to remote", Some(drawer_reg));
        assert!(h.app.git_ui.confirm_push);
        h.click_text("Confirm Push", true, Some(drawer_reg));
        assert!(!h.app.git_ui.confirm_push);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.toast.as_ref().is_some_and(|(m, err, _)| *err && m.contains("Push failed"))
        }));

        // Branch switch via ComboBox (main -> feat-b) AND detached HEAD -> switch back to main
        h.click_text("main", true, Some(drawer_reg));
        h.click_text("feat-b", true, None);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.branch == "feat-b"
        }));

        assert!(run_git_cli(&h.space_dir, &["checkout", "--detach"]).status.success());
        h.click_tooltip("Refresh Git Status", Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.branch.contains("detached")
        }));
        h.click_text("(detached)", true, Some(drawer_reg));
        h.click_text("main", true, None);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.branch == "main"
        }));

        // Worktrees tab: RefreshWorktrees, Prune Stale, Remove linked worktree + detached HEAD worktree check
        h.click_text("Worktrees (", false, Some(drawer_reg));
        assert_eq!(h.app.git_ui.active_tab, 1);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.worktrees.len() >= 3
        }));
        h.click_text("🧹 Prune Stale", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.worktrees.len() == 2
        }));

        // Remove linked worktree
        let remove_btns = h.find_clickable_widgets_for_all_text_matches("Remove", true, Some(drawer_reg));
        assert_eq!(remove_btns.len(), 1, "Main worktree Remove must be disabled, leaving only 1 enabled");
        h.click_pos(remove_btns[0].1.interact_rect.center());
        assert!(h.app.git_ui.confirm_remove_worktree.is_some());
        h.click_text("Also delete branch", false, Some(drawer_reg));
        h.click_text("Remove Worktree", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.worktrees.len() == 1
        }));
        assert!(!Path::new(&wt_path).exists());

        // Strict Round 2 check (drawers.rs:293,880): detached worktree shows "(detached HEAD)" and removes cleanly without deleting branch
        let det_wt = h._tmp_home.path().join("space-wt").join("det-wt");
        assert!(
            run_git_cli(&h.space_dir, &["worktree", "add", "--detach", &det_wt.to_string_lossy()])
                .status
                .success()
        );
        h.click_text("↻ Refresh Worktrees", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.worktrees.len() == 2
        }));
        assert!(
            h.find_text_rect_in("(detached HEAD)", true, Some(drawer_reg)).is_some(),
            "Detached worktree must render '(detached HEAD)'"
        );
        let det_rm = h.find_clickable_widgets_for_all_text_matches("Remove", true, Some(drawer_reg));
        assert_eq!(det_rm.len(), 1);
        h.click_pos(det_rm[0].1.interact_rect.center());
        assert!(
            h.find_text_rect_in("Also delete branch", false, Some(drawer_reg)).is_none(),
            "Detached worktree remove must not offer branch deletion"
        );
        h.click_text("Remove Worktree", true, Some(drawer_reg));
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_ui.worktrees.len() == 1
        }));

        // Strict Round 2 check (drawers.rs:356): single-branch repo (ONLY 'main') in detached HEAD MUST still display Branch switcher ComboBox!
        h.click_text("Changes", true, Some(drawer_reg));
        assert!(run_git_cli(&h.space_dir, &["branch", "-D", "feat-b"]).status.success());
        assert!(run_git_cli(&h.space_dir, &["branch", "-D", &stale_br]).status.success());
        assert!(run_git_cli(&h.space_dir, &["checkout", "--detach"]).status.success());
        h.click_tooltip("Refresh Git Status", Some(drawer_reg));
        assert!(
            wait_until(Duration::from_secs(10), || {
                h.step(vec![]);
                h.app.git_branches.len() == 1 && h.app.git_status.branch == "(detached)"
            }),
            "Expected 1 branch + detached HEAD; got branches={:?}, branch={:?}",
            h.app.git_branches,
            h.app.git_status.branch
        );
        assert!(
            h.find_clickable_for_text("(detached)", true, Some(drawer_reg), true)
                .is_some(),
            "Single-branch detached-HEAD repo must still show Branch switcher ComboBox '(detached)'"
        );
        h.click_text("(detached)", true, Some(drawer_reg));
        h.click_text("main", true, None);
        assert!(wait_until(Duration::from_secs(10), || {
            h.step(vec![]);
            h.app.git_status.branch == "main"
        }));

        let wt_parent = h._tmp_home.path().join("space-wt");
        let _ = std::fs::remove_dir_all(&wt_parent);
    }

    #[test]
    fn ui_scratchpad_and_prompt_vault_crud_debounce_insert_send() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("scratchpad_vault", 1360.0, 840.0);
        let (_pid, sid) = h.spawn_custom_shell_pane();
        let sess = h.app.pty_mgr.get(&sid).unwrap();

        h.click_tooltip("Shared Scratchpad", Some(h.header_region()));
        assert!(h.app.is_scratchpad_open);
        let drawer_reg = Rect::from_min_max(Pos2::new(920.0, 44.0), Pos2::new(1360.0, 840.0));

        // Edit scratchpad with a PowerShell command (PSReadLine handles bracketed paste cleanly)
        let sc_cmd = "Write-Host ('SC_GOT_' + 'ECHO_FROM_SCRATCHPAD')";
        h.type_into_field("Type shared notes", sc_cmd, Some(drawer_reg));
        assert!(h.app.scratchpad_ui.dirty);
        std::thread::sleep(Duration::from_millis(550));
        h.step(vec![]);
        assert!(!h.app.scratchpad_ui.dirty, "Debounced scratchpad flush should save after >500ms");
        let saved_md = std::fs::read_to_string(h._tmp_home.path().join("scratchpad.md")).unwrap();
        assert!(saved_md.contains("ECHO_FROM_SCRATCHPAD"));

        // Copy button (under CLIPBOARD_LOCK)
        {
            let _guard = CLIPBOARD_LOCK.lock().unwrap();
            h.click_text("📋 Copy", true, Some(drawer_reg));
            assert!(h.app.toast.is_some());
        }

        // Send to active terminal via Paste & Submit
        assert!(h.find_clickable_for_text("Paste", true, Some(drawer_reg), true).is_some());
        let send_w = h
            .find_clickable_for_text("➤ Paste & Submit", true, Some(drawer_reg), true)
            .expect("Paste & Submit btn");
        let send_lat = h.ctx.layer_id_at(send_w.interact_rect.center());
        h.app.toast = None;
        h.click_pos(send_w.interact_rect.center());
        assert!(
            wait_for_transcript_contains(&h.app, &sid, "SC_GOT_ECHO_FROM_SCRATCHPAD", Duration::from_secs(5)),
            "Missing SC_GOT_ECHO_FROM_SCRATCHPAD (active_pane={:?}, btn={:?}, w.layer={:?}, lat={:?}, toast={:?}, sc_text={:?}); transcript:\n{}",
            h.app.ws_mgr.active().active_pane_id,
            send_w.interact_rect,
            send_w.layer_id,
            send_lat,
            h.app.toast,
            h.app.scratchpad_ui.scratchpad_text,
            sess.extract_clean_transcript(35).join("\n")
        );

        // Clear confirm -> Cancel keeps text -> Confirm Clear removes
        h.click_text("🗑 Clear", true, Some(drawer_reg));
        assert!(h.app.scratchpad_ui.confirm_clear);
        h.click_text("Cancel", true, Some(drawer_reg));
        assert!(!h.app.scratchpad_ui.scratchpad_text.is_empty());
        h.click_text("🗑 Clear", true, Some(drawer_reg));
        h.click_text("Confirm Clear", true, Some(drawer_reg));
        assert!(h.app.scratchpad_ui.scratchpad_text.is_empty());

        // Prompt Vault tab CRUD + Cancel + Delete confirm + Insert + Send
        h.click_text("✨ Prompt Vault", false, Some(drawer_reg));
        assert!(h.app.scratchpad_ui.tab_vault);

        // Verify Export & Import buttons are rendered & enabled without triggering OS file dialogs!
        assert!(h.find_clickable_for_text("Export", true, Some(drawer_reg), true).is_some());
        assert!(h.find_clickable_for_text("Import", true, Some(drawer_reg), true).is_some());

        // Import via manager -> appears in Vault UI immediately
        let exported = h.app.vault_mgr.export_json().unwrap();
        let custom_json = serde_json::json!([{
            "id": "qa-imp-1",
            "title": "Imported Vault Item",
            "category": "QA",
            "content": "VAULT_IMPORTED_LINE",
            "tags": ["qa"],
            "createdAt": 1,
            "updatedAt": 1
        }]).to_string();
        assert_eq!(h.app.vault_mgr.import_json(&custom_json).unwrap(), 1);
        let _ = exported;
        h.step(vec![]);
        assert!(h.find_text_rect_in("Imported Vault Item", true, Some(drawer_reg)).is_some());

        // "+ New Prompt" -> Cancel -> "+ New Prompt" -> Create -> Edit -> Delete Confirm
        h.click_text("+ New Prompt", true, Some(drawer_reg));
        assert!(h.app.scratchpad_ui.creating_new);
        h.click_text("Cancel", true, Some(drawer_reg));
        assert!(!h.app.scratchpad_ui.creating_new);

        h.click_text("+ New Prompt", true, Some(drawer_reg));
        h.type_into_field("Prompt Title", "QA Custom Prompt", Some(drawer_reg));
        h.type_into_field("Tags (comma-separated)...", "alpha, beta", Some(drawer_reg));
        h.type_into_field(
            "Prompt instructions",
            "Write-Host ('VL_GOT_' + 'VAULT_SEND_PAYLOAD')",
            Some(drawer_reg),
        );
        h.click_text("Save Prompt", true, Some(drawer_reg));
        let created_prm = h
            .app
            .vault_mgr
            .list_prompts()
            .into_iter()
            .find(|p| p.title == "QA Custom Prompt")
            .expect("created prompt");

        // Edit first item's Edit button
        let edit_btns = h.find_clickable_widgets_for_all_text_matches("Edit", true, Some(drawer_reg));
        h.click_pos(edit_btns[0].1.interact_rect.center());
        assert_eq!(h.app.scratchpad_ui.editing_prompt_id.as_deref(), Some(created_prm.id.as_str()));
        h.type_into_topmost_field("QA Custom Prompt", "QA Updated Prompt", Some(drawer_reg));
        h.click_text("Save Prompt", true, Some(drawer_reg));
        assert!(h.app.vault_mgr.list_prompts().iter().any(|p| p.title == "QA Updated Prompt"));

        // Send top prompt to active terminal
        let send_btns = h.find_clickable_widgets_for_all_text_matches("➤ Paste & Submit", true, Some(drawer_reg));
        h.click_pos(send_btns[0].1.interact_rect.center());
        assert!(wait_for_transcript_contains(
            &h.app,
            &sid,
            "VL_GOT_VAULT_SEND_PAYLOAD",
            Duration::from_secs(5)
        ));

        // Insert top prompt into Scratchpad -> switches tab_vault = false!
        let ins_btns = h.find_clickable_widgets_for_all_text_matches("Insert", true, Some(drawer_reg));
        h.click_pos(ins_btns[0].1.interact_rect.center());
        assert!(!h.app.scratchpad_ui.tab_vault, "Insert must switch back to Shared Scratchpad");
        assert!(h.app.scratchpad_ui.scratchpad_text.contains("VAULT_SEND_PAYLOAD"));

        // Switch back to Vault and test Delete -> Cancel -> Delete -> Confirm Delete
        h.click_text("✨ Prompt Vault", false, Some(drawer_reg));
        let del_btns = h.find_clickable_widgets_for_all_text_matches("Delete", true, Some(drawer_reg));
        h.click_pos(del_btns[0].1.interact_rect.center());
        assert_eq!(
            h.app.scratchpad_ui.confirm_delete_prompt_id.as_deref(),
            Some(created_prm.id.as_str())
        );
        h.click_text("Cancel", true, Some(drawer_reg));
        assert!(h.app.vault_mgr.list_prompts().iter().any(|p| p.id == created_prm.id));
        let del_btns2 = h.find_clickable_widgets_for_all_text_matches("Delete", true, Some(drawer_reg));
        h.click_pos(del_btns2[0].1.interact_rect.center());
        h.click_text("Confirm Delete", true, Some(drawer_reg));
        assert!(!h.app.vault_mgr.list_prompts().iter().any(|p| p.id == created_prm.id));
    }

    #[test]
    fn ui_all_8_modals_and_scrim_click_blocking() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("modals_8", 1360.0, 840.0);

        // 1. Modal Scrim Proof: open Shortcuts modal and click background Header Theme button -> NO-OP!
        h.click_tooltip("Keyboard Shortcuts", Some(h.header_region()));
        assert!(h.app.shortcuts_open);
        let theme_btn = h
            .find_text_rect_in("Code", true, Some(h.header_region()))
            .expect("Header Code pill rect");
        let modal_rect = h.foreground_modal_rect().expect("Shortcuts modal rect");
        assert!(!modal_rect.contains(theme_btn.center()), "Background Code pill must sit outside modal rect");
        let prev_mode = h.app.mode;
        h.app.mode = WorkspaceMode::Board; // temporarily set Board, click "Code" behind scrim -> must stay Board!
        h.step(vec![]);
        h.click_pos(theme_btn.center());
        assert_eq!(h.app.mode, WorkspaceMode::Board, "Modal scrim must block clicks to background header!");
        h.app.mode = prev_mode;

        // 2. Shortcuts modal scrollable at 860x560
        h.set_size(860.0, 560.0);
        h.assert_no_clipped_controls("Shortcuts modal at 860x560");
        let sc_rect = h.foreground_modal_rect().unwrap();
        let top_before = h
            .find_text_rect_in("Ctrl + O", true, None)
            .expect("Shortcuts first row before scroll")
            .top();
        let scroll_pt = Pos2::new(sc_rect.center().x, 300.0);
        for _ in 0..6 {
            h.step(vec![
                Event::PointerMoved(scroll_pt),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -3.0),
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        h.step(vec![]);
        let scrolled_up = h
            .find_text_rect_in("Ctrl + O", true, None)
            .map(|r| r.top() < top_before)
            .unwrap_or(true);
        assert!(
            scrolled_up || h.find_text_rect_in("Open Omni Command Palette", true, None).is_some(),
            "Shortcuts modal at 860x560 must scroll smoothly or fit all rows"
        );
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.shortcuts_open);
        h.set_size(1360.0, 840.0);
        h.settle(3);

        // 3. Profiles Modal: validation, CRUD, Set Default, Launch, Delete confirm
        h.press_key(Modifiers::ALT, Key::P);
        assert!(h.app.profiles_modal.open);
        h.settle(4); // Allow egui::Window/Area auto-size & centering to settle before reading widget rects
        let new_prof_w = h.find_clickable_for_text("+ New Profile", true, None, true).expect("+ New Profile btn");
        let new_prof_lat = h.ctx.layer_id_at(new_prof_w.interact_rect.center());
        h.click_pos(new_prof_w.interact_rect.center());
        assert!(
            h.app.profiles_modal.creating,
            "+ New Profile did not set creating=true! btn={:?} w.layer={:?} lat={:?}",
            new_prof_w.interact_rect,
            new_prof_w.layer_id,
            new_prof_lat
        );
        // Invalid reserved alias "CON" disables Save
        h.type_into_field("work / personal", "CON", None);
        assert!(h.find_text_rect_in("reserved Windows device name", false, None).is_some());
        let save_dis = h.find_clickable_for_text("Save Isolated Profile", true, None, false).unwrap();
        assert!(!save_dis.enabled);

        // Valid alias + invalid env line (missing '=') -> error message
        h.type_into_field("CON", "qa-iso", None);
        h.type_into_field("Enterprise Account", "QA Isolated", None);
        h.type_into_field("Scoped env vars", "BAD_ENV_NO_EQUALS", None);
        h.click_text("Save Isolated Profile", true, None);
        assert!(h.app.profiles_modal.error.is_some());

        // Blocked key PATH=... -> ProfileManager error
        h.type_into_field("BAD_ENV_NO_EQUALS", "PATH=C:\\evil", None);
        h.click_text("Save Isolated Profile", true, None);
        assert!(h.app.profiles_modal.error.as_ref().is_some_and(|e| e.contains("restricted")));

        // Valid env -> creates profile!
        h.type_into_field("PATH=C:\\evil", "AQRO_QA_FLAG=enabled", None);
        h.click_text("Save Isolated Profile", true, None);
        assert!(!h.app.profiles_modal.creating);
        let prof = h.app.profile_mgr.get("qa-iso").expect("created qa-iso profile");

        // Set Default on qa-iso, then Launch
        let set_defs = h.find_clickable_widgets_for_all_text_matches("Set Default", true, None);
        assert!(!set_defs.is_empty());
        h.click_pos(set_defs.last().unwrap().1.interact_rect.center());
        assert_eq!(h.app.profile_mgr.default_for(AgentType::Agy).unwrap().id, prof.id);

        let launches = h.find_clickable_widgets_for_all_text_matches("▶ Launch", true, None);
        h.click_pos(launches.last().unwrap().1.interact_rect.center());
        assert!(!h.app.profiles_modal.open);
        assert_eq!(
            h.app.ws_mgr.active_pane().unwrap().profile_id.as_deref(),
            Some(prof.id.as_str())
        );

        // Reopen Profiles and test Delete confirm -> Cancel -> Confirm Delete
        h.press_key(Modifiers::ALT, Key::P);
        h.settle(4);
        let trash_btns = h.find_clickable_widgets_for_all_text_matches("🗑", true, None);
        h.click_pos(trash_btns.last().unwrap().1.interact_rect.center());
        assert_eq!(h.app.profiles_modal.confirm_delete_id.as_deref(), Some(prof.id.as_str()));
        h.click_text("Cancel", true, None);
        assert!(h.app.profile_mgr.get(&prof.id).is_some());
        let trash_btns2 = h.find_clickable_widgets_for_all_text_matches("🗑", true, None);
        h.click_pos(trash_btns2.last().unwrap().1.interact_rect.center());
        h.click_text("Confirm Delete", true, None);
        assert!(h.app.profile_mgr.get(&prof.id).is_none());
        h.press_key(Modifiers::NONE, Key::Escape);

        // 4. Launcher Modal: preserve explicit System Default (None) even when default exists + quote-aware args!
        let def_p = h
            .app
            .profile_mgr
            .create(AgentType::Agy, "def-p", "Def P", "", HashMap::new())
            .unwrap();
        h.app.profile_mgr.set_default(&def_p.id);
        h.press_key(Modifiers::ALT, Key::N);
        assert!(h.app.launcher.open);
        h.settle(4);
        assert_eq!(h.app.launcher.profile_id, def_p.id);

        // Switch profile ComboBox explicitly to "System Default Environment" (empty profile_id)
        h.click_text("def-p (Def P)", false, None);
        h.settle(2);
        h.click_text("System Default Environment", true, None);
        assert!(h.app.launcher.profile_id.is_empty());

        // Enter unclosed quote -> error disables Launch; then valid quote-aware args!
        h.type_into_field("Optional extra CLI flags", "--bad \"unclosed", None);
        assert!(h.find_text_rect_in("Unclosed quote", false, None).is_some());
        let launch_dis = h.find_clickable_for_text("▸ Launch Session", true, None, false).unwrap();
        assert!(!launch_dis.enabled);

        let args_w = h.find_clickable_for_text("--bad", false, None, true).expect("--bad field");
        let lat_at_args = h.ctx.layer_id_at(args_w.interact_rect.center());
        h.click_pos(args_w.interact_rect.center());
        let focused_after_click = h.ctx.memory(|m| m.focused());
        h.step(vec![
            Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: CTRL_MOD },
            Event::Key { key: Key::A, physical_key: None, pressed: false, repeat: false, modifiers: CTRL_MOD },
            Event::Key { key: Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
            Event::Key { key: Key::Backspace, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE },
        ]);
        let args_after_bs = h.app.launcher.custom_args.clone();
        let focused_after_bs = h.ctx.memory(|m| m.focused());
        h.step(vec![Event::Text("--tag \"hello world\" --path 'C:\\My Dir\\a'".into())]);
        let args_after_text = h.app.launcher.custom_args.clone();
        h.settle(4);
        assert!(
            h.app.launcher.custom_args.contains("--tag"),
            "custom_args failed update: lat={lat_at_args:?}, w={:?}, foc_click={focused_after_click:?}, args_bs={args_after_bs:?}, foc_bs={focused_after_bs:?}, args_txt={args_after_text:?}, final={:?}, texts={:?}",
            args_w.interact_rect,
            h.app.launcher.custom_args,
            h.collect_texts().into_iter().filter(|(_, r, _)| r.center().y > 580.0).map(|(s, r, _)| format!("{s:?}@{:.0},{:.0}", r.center().x, r.center().y)).collect::<Vec<_>>()
        );
        let launch_w = h.find_clickable_for_text("▸ Launch Session", true, None, true).expect("Launch Session btn");
        let launch_lat = h.ctx.layer_id_at(launch_w.interact_rect.center());
        h.click_pos(launch_w.interact_rect.center());
        assert!(
            !h.app.launcher.open,
            "Launcher stayed open! custom_args={:?}, cwd={:?}, agent={:?}, toast={:?}, btn={:?}, w.layer={:?}, lat={:?}",
            h.app.launcher.custom_args,
            h.app.launcher.cwd,
            h.app.launcher.agent,
            h.app.toast,
            launch_w.interact_rect,
            launch_w.layer_id,
            launch_lat
        );
        let launched = h.app.ws_mgr.active_pane().unwrap();
        assert_eq!(
            launched.profile_id, None,
            "Explicit System Default Environment must preserve None even when default profile exists!"
        );
        assert!(launched.args.contains(&"--tag".to_string()));
        assert!(launched.args.contains(&"hello world".to_string()));
        assert!(launched.args.contains(&"C:\\My Dir\\a".to_string()));

        // Clean panes and spawn 2 live Custom shells for Broadcast + Spotlight ClosePane tests
        let ws_clean = h.app.ws_mgr.create_workspace(Some("2: Modals"));
        let _ = ws_clean;
        let (cp1, cs1) = h.spawn_custom_shell_pane();
        let (_cp2, cs2) = h.spawn_custom_shell_pane();
        let _sess_c1 = h.app.pty_mgr.get(&cs1).unwrap();
        let sess_c2 = h.app.pty_mgr.get(&cs2).unwrap();

        // 5. Skill Library Modal: 4 tabs, Marketplace filter/Install/Uninstall, Create+Rename/Delete, Inject, bad-URL error
        h.press_key(Modifiers::ALT, Key::S);
        assert!(h.app.skill_modal.open);
        h.settle(3);
        h.type_into_field("🔍 Search skills", "no_such_skill_xyz_999", None);
        assert!(h.find_text_rect_in("No marketplace skills match", false, None).is_some());
        h.type_into_field("no_such_skill_xyz_999", "", None);
        h.click_text("Security", true, None);
        h.click_text("⬇ Install", true, None);
        assert!(h.app.skill_lib.get_skill("owasp-security-auditor").is_some());
        h.click_text("Uninstall", true, None);
        h.click_text("Confirm Uninstall", true, None);
        assert!(h.app.skill_lib.get_skill("owasp-security-auditor").is_none());

        // Install git-workflow, switch to Installed -> Inject to AGY -> Edit & rename -> Delete confirm
        h.click_text("All", true, None);
        h.click_text("⬇ Install", true, None);
        h.click_text("📦 Installed", false, None);
        h.click_text("⚡ Inject to AGY Project", true, None);
        assert!(h.space_dir.join(".agents").join("skills").exists());

        // Create / Edit tab: create new skill, then Edit & rename
        h.click_text("✎ Create / Edit Skill", true, None);
        h.type_into_field("custom-rust-skill", "qa-orig-skill", None);
        h.type_into_field("Custom Rust Skill", "QA Orig Skill", None);
        h.type_into_field("# Skill Instructions", "# Body\nTest directives", None);
        h.click_text("💾 Save Skill", false, None);
        assert!(matches!(h.app.skill_modal.tab, SkillModalTab::Installed));
        assert!(h.app.skill_lib.get_skill("qa-orig-skill").is_some());
        h.settle(3);

        let sk_edits = h.find_clickable_widgets_for_all_text_matches("Edit", true, None);
        h.click_pos(sk_edits.last().unwrap().1.interact_rect.center());
        assert!(matches!(h.app.skill_modal.tab, SkillModalTab::CreateEdit), "Clicking Edit did not open CreateEdit tab");
        h.settle(3);
        h.type_into_field("qa-orig-skill", "qa-renamed-skill", None);
        h.click_text("💾 Save Skill", false, None);
        assert!(h.app.skill_lib.get_skill("qa-orig-skill").is_none(), "Rename should remove old skill folder");
        assert!(h.app.skill_lib.get_skill("qa-renamed-skill").is_some());
        h.settle(3);

        let sk_dels = h.find_clickable_widgets_for_all_text_matches("Delete", true, None);
        h.click_pos(sk_dels.last().unwrap().1.interact_rect.center());
        h.settle(2);
        h.click_text("Confirm Delete", true, None);
        assert!(h.app.skill_lib.get_skill("qa-renamed-skill").is_none());

        // Import URL tab: bad URL (http://127.0.0.1) triggers SSRF error status_msg
        h.click_text("🔗 Import GitHub / URL", true, None);
        h.type_into_field("https://github.com/org", "http://127.0.0.1/SKILL.md", None);
        h.click_text("⬇ Fetch & Install Skill", true, None);
        assert!(
            wait_until(Duration::from_secs(4), || {
                h.step(vec![]);
                h.app
                    .skill_modal
                    .status_msg
                    .as_ref()
                    .is_some_and(|(m, err)| *err && m.contains("https://"))
            }),
            "ImportUrl must surface SSRF error in status_msg"
        );
        h.press_key(Modifiers::NONE, Key::Escape);
        assert!(!h.app.skill_modal.open);

        // 6. 5-Step Project Wizard: validation + step through 1..5 + end-to-end scaffold in temp dir!
        h.press_key(Modifiers::ALT, Key::O);
        assert!(h.app.wizard_open);
        h.settle(3);
        // Step pills 2..5 disabled when name empty
        assert!(!h.find_clickable_for_text("2. Template", true, None, false).unwrap().enabled);
        h.type_into_field("my-next-gen-service", "bad/name", None);
        assert!(h.find_text_rect_in("Avoid path separators", false, None).is_some());
        assert!(!h.find_clickable_for_text("Next Step →", true, None, false).unwrap().enabled);

        h.type_into_field("bad/name", "wiz-react-app", None);
        let wiz_parent = h._tmp_home.path().join("wiz_parent");
        std::fs::create_dir_all(&wiz_parent).unwrap();
        let cur_wiz_path = h.app.wizard_state.path.clone();
        let wiz_matches = h.find_clickable_widgets_for_all_text_matches(&cur_wiz_path, false, None);
        h.type_into_topmost_field(&cur_wiz_path, &wiz_parent.to_string_lossy(), None);
        assert_eq!(
            h.app.wizard_state.path,
            wiz_parent.to_string_lossy(),
            "Wizard path TextEdit was not updated (cur_wiz_path={cur_wiz_path:?}, matches={:?}, wiz_texts={:?})",
            wiz_matches.iter().map(|(t, w)| (t, w.id, w.interact_rect, w.sense)).collect::<Vec<_>>(),
            h.collect_texts().into_iter().map(|(s, r, _)| format!("{s:?}@{:.0},{:.0}", r.center().x, r.center().y)).collect::<Vec<_>>()
        );
        h.click_text("Next Step →", true, None);
        assert_eq!(h.app.wizard_state.step, 2);
        h.settle(2);

        h.click_text("React 19 + Vite + TypeScript", true, None);
        h.click_text("Next Step →", true, None);
        assert_eq!(h.app.wizard_state.step, 3);
        h.settle(2);

        // Verify "+" / "−" buttons on Step 3 work
        h.click_text("+", true, None);
        h.click_text("−", true, None);
        h.click_text("Next Step →", true, None);
        assert_eq!(h.app.wizard_state.step, 4);
        h.settle(2);

        // Attach installed skill & prompt
        let installed_first = h.app.skill_lib.list_installed()[0].name.clone();
        h.click_text(&installed_first, true, None);
        h.click_text("Root-Cause Bug Diagnosis", false, None);
        h.click_text("Next Step →", true, None);
        assert_eq!(h.app.wizard_state.step, 5);
        h.settle(2);

        h.click_text("✨ Create & Launch Workspace", true, None);
        assert!(!h.app.wizard_open);
        let scaffolded = wiz_parent.join("wiz-react-app");
        assert!(
            scaffolded.join("package.json").is_file(),
            "Missing scaffolded package.json at {scaffolded:?}; toast={:?}, wiz_path={:?}, wiz_name={:?}",
            h.app.toast,
            h.app.wizard_state.path,
            h.app.wizard_state.name
        );
        assert!(scaffolded.join("tsconfig.json").is_file());
        assert!(scaffolded.join("vite.config.ts").is_file());
        assert!(scaffolded.join("CONTEXT_PROMPTS.md").is_file());
        assert!(scaffolded.join(".agents").join("skills").join(&installed_first).is_dir());

        // Switch back to ws_clean for Broadcast & Spotlight tests
        h.app.ws_mgr.switch_workspace(&ws_clean);
        h.step(vec![]);

        // 7. Broadcast Modal: None, All, Preset chip, Enter / Send to live panes!
        h.press_key(CTRL_SHIFT_MOD, Key::B);
        assert!(h.app.broadcast_modal.open);
        h.settle(3);
        h.click_text("None", true, None);
        assert!(h.app.broadcast_modal.selected_pane_ids.is_empty());
        h.click_text("All", true, None);
        assert_eq!(h.app.broadcast_modal.selected_pane_ids.len(), 2);
        h.click_text("git status", true, None);
        assert_eq!(h.app.broadcast_modal.command, "git status");
        let bcast_input_reg = Rect::from_min_max(Pos2::new(400.0, 452.0), Pos2::new(920.0, 500.0));
        h.type_into_field("git status", "echo BCAST_HIT_99", Some(bcast_input_reg));
        h.click_text("➤ Broadcast Now", true, None);
        assert!(!h.app.broadcast_modal.open);
        assert!(wait_for_transcript_contains(&h.app, &cs1, "BCAST_HIT_99", Duration::from_secs(6)));
        assert!(wait_for_transcript_contains(&h.app, &cs2, "BCAST_HIT_99", Duration::from_secs(6)));

        // 8. Spotlight Command Palette: query + Arrow + Enter + ToggleSidebar + ClosePane
        h.press_key(CTRL_MOD, Key::K);
        assert!(h.app.palette_ui.open);
        h.settle(2);
        h.step(vec![Event::Text("Toggle Left Fleet".into())]);
        let sb_prev = h.app.sidebar_collapsed;
        h.press_key(Modifiers::NONE, Key::Enter);
        assert!(!h.app.palette_ui.open);
        assert_ne!(h.app.sidebar_collapsed, sb_prev, "Palette ToggleSidebar must toggle sidebar");

        // Palette ArrowDown + Enter -> ClosePane
        h.app.ws_mgr.focus_pane(&cp1);
        h.press_key(CTRL_SHIFT_MOD, Key::P);
        assert!(h.app.palette_ui.open);
        h.settle(2);
        h.step(vec![Event::Text("Close Active Terminal".into())]);
        h.press_key(Modifiers::NONE, Key::Enter);
        assert!(!h.app.ws_mgr.active().panes.contains_key(&cp1), "Palette ClosePane must close active pane");

        // 9. QuitConfirm Terminate Fleet & Exit button
        // Force a NeedsYou session or Working session so busy_agents > 0
        sess_c2.paste_and_submit(
            "$p = 'Do you want to ' + 'proceed?'; Write-Host ($p + ' (y/n)')",
            true,
        );
        assert!(wait_until(Duration::from_secs(6), || {
            sess_c2.activity_state(false) == AgentActivityState::NeedsYou
        }));
        h.settle(2);
        h.click_tooltip("Close Aqro", Some(h.header_region()));
        assert!(h.app.quit_confirm_open);
        h.settle(3);
        h.click_text("Terminate Fleet & Exit", true, None);
        assert!(h.app.allow_immediate_quit);
        assert!(h.last_viewport_cmds.contains(&ViewportCommand::Close));
    }

    #[test]
    fn ui_all_global_shortcuts_and_c1_non_click_focus_continuity() {
        let _slot = ConPtyTestSlot::acquire();
        let mut h = UiHarness::new("shortcuts_c1", 1360.0, 840.0);

        // Spawn 2 live Custom shells in ws-1
        let (p1, s1) = h.spawn_custom_shell_pane();
        let (p2, s2) = h.spawn_custom_shell_pane();
        h.app.ws_mgr.focus_pane(&p1);
        h.step(vec![]);
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p1)));

        // C-1 Non-click pane switch focus continuity: Alt+L moves focus to p2 WITHOUT clicking canvas,
        // and typing immediately routes into p2's ConPTY (NOT p1)!
        h.press_key(Modifiers::ALT, Key::L);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p2.as_str()));
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p2)));
        h.step(vec![Event::Text("echo C1_FOCUS_P2\r".into())]);
        assert!(wait_for_transcript_contains(&h.app, &s2, "C1_FOCUS_P2", Duration::from_secs(10)));
        assert!(!h.app.pty_mgr.get(&s1).unwrap().extract_clean_transcript(40).join("\n").contains("C1_FOCUS_P2"));

        // Alt+H / Alt+L / Alt+Arrows horizontal 2D focus navigation & swap on [p1 | p2]
        h.press_key(Modifiers::ALT, Key::H);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p1)));

        h.press_key(Modifiers::ALT, Key::ArrowRight);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p2.as_str()));
        h.press_key(Modifiers::ALT, Key::ArrowLeft);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));

        let before_ids = crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref());
        h.press_key(ALT_SHIFT_MOD, Key::ArrowRight);
        let after_ids = crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref());
        assert_ne!(before_ids, after_ids);
        h.press_key(ALT_SHIFT_MOD, Key::ArrowLeft);
        assert_eq!(crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref()), before_ids);

        // Split p1 vertically -> [p1 / p3] to verify 2D geometric Alt+J/K/Up/Down & Alt+Shift+Up/Down swap
        h.press_key(ALT_SHIFT_MOD, Key::V);
        let p3 = h.app.ws_mgr.active().active_pane_id.clone().unwrap();
        assert_ne!(p3, p1);
        h.step(vec![]); // commit p3 geometry rect
        h.press_key(Modifiers::ALT, Key::K);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));
        h.press_key(Modifiers::ALT, Key::J);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p3.as_str()));
        h.press_key(Modifiers::ALT, Key::ArrowUp);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));
        h.press_key(Modifiers::ALT, Key::ArrowDown);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p3.as_str()));

        let vert_before = crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref());
        h.press_key(ALT_SHIFT_MOD, Key::ArrowUp);
        assert_ne!(crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref()), vert_before);
        h.press_key(ALT_SHIFT_MOD, Key::ArrowDown);
        assert_eq!(crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref()), vert_before);
        h.press_key(Modifiers::ALT, Key::W);
        assert_eq!(crate::tiling::collect_pane_ids(h.app.ws_mgr.active().layout.as_ref()), before_ids);

        // Alt+Shift+H / Alt+Shift+V splits
        let cnt0 = h.app.ws_mgr.active().panes.len();
        h.press_key(ALT_SHIFT_MOD, Key::H);
        assert_eq!(h.app.ws_mgr.active().panes.len(), cnt0 + 1);
        h.press_key(ALT_SHIFT_MOD, Key::V);
        assert_eq!(h.app.ws_mgr.active().panes.len(), cnt0 + 2);

        // Alt+F (float), Alt+M (maximize), Alt+E (equalize), Alt+R (rotate)
        let cur_p = h.app.ws_mgr.active().active_pane_id.clone().unwrap();
        h.press_key(Modifiers::ALT, Key::F);
        assert!(h.app.ws_mgr.active().panes[&cur_p].is_floating);
        h.press_key(Modifiers::ALT, Key::F);
        assert!(!h.app.ws_mgr.active().panes[&cur_p].is_floating);

        h.press_key(Modifiers::ALT, Key::M);
        assert!(h.app.ws_mgr.active().panes[&cur_p].is_maximized);
        h.press_key(Modifiers::ALT, Key::M);
        assert!(!h.app.ws_mgr.active().panes[&cur_p].is_maximized);

        h.press_key(Modifiers::ALT, Key::E);
        h.press_key(Modifiers::ALT, Key::R);

        // Mode gating: Ctrl+1/2/3 + Alt+W MUST be ignored in Board & Thread modes!
        let panes_before_gate = h.app.ws_mgr.active().panes.len();
        h.press_key(CTRL_MOD, Key::Num2);
        assert_eq!(h.app.mode, WorkspaceMode::Board);
        h.press_key(Modifiers::ALT, Key::W);
        assert_eq!(h.app.ws_mgr.active().panes.len(), panes_before_gate, "Alt+W must be ignored in Board mode");

        h.press_key(CTRL_MOD, Key::Num3);
        assert_eq!(h.app.mode, WorkspaceMode::Thread);
        h.press_key(Modifiers::ALT, Key::W);
        assert_eq!(h.app.ws_mgr.active().panes.len(), panes_before_gate, "Alt+W must be ignored in Thread mode");

        h.press_key(CTRL_MOD, Key::Num1);
        assert_eq!(h.app.mode, WorkspaceMode::Code);
        h.press_key(Modifiers::ALT, Key::W);
        assert_eq!(h.app.ws_mgr.active().panes.len(), panes_before_gate - 1, "Alt+W closes pane in Code mode");

        // Alt+U jumps to NeedsYou pane (hold prompt with ReadLine so trailing PS> never clears NeedsYou!)
        let sess1 = h.app.pty_mgr.get(&s1).unwrap();
        sess1.paste_and_submit(
            "$p = 'Do you want to ' + 'proceed?'; Write-Host ($p + ' (y/n)'); $null = [Console]::ReadLine()",
            true,
        );
        assert!(wait_until(Duration::from_secs(10), || {
            sess1.activity_state(false) == AgentActivityState::NeedsYou
        }));
        h.app.ws_mgr.focus_pane(&p2);
        h.settle(2);
        assert_eq!(sess1.activity_state(false), AgentActivityState::NeedsYou);
        h.press_key(Modifiers::ALT, Key::U);
        assert_eq!(h.app.ws_mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));

        // Alt+T theme cycle
        let t0 = h.app.theme;
        h.press_key(Modifiers::ALT, Key::T);
        assert_eq!(h.app.theme, t0.next());

        // Ctrl+B & Alt+B sidebar toggle
        let sb = h.app.sidebar_collapsed;
        h.press_key(CTRL_MOD, Key::B);
        assert_ne!(h.app.sidebar_collapsed, sb);
        h.press_key(Modifiers::ALT, Key::B);
        assert_eq!(h.app.sidebar_collapsed, sb);

        // Alt+C (Scratchpad) & Alt+G (Git drawer)
        h.press_key(Modifiers::ALT, Key::C);
        assert!(h.app.is_scratchpad_open);
        h.press_key(Modifiers::ALT, Key::C);
        assert!(!h.app.is_scratchpad_open);

        h.press_key(Modifiers::ALT, Key::G);
        assert!(h.app.is_git_open);
        h.press_key(Modifiers::ALT, Key::G);
        assert!(!h.app.is_git_open);

        // Ctrl+K / Ctrl+Shift+P / F1 Palette + Alt+N Launcher + Alt+O Wizard
        for (mods, key) in [(CTRL_MOD, Key::K), (CTRL_SHIFT_MOD, Key::P), (Modifiers::NONE, Key::F1)] {
            h.press_key(mods, key);
            assert!(h.app.palette_ui.open);
            h.press_key(Modifiers::NONE, Key::Escape);
            assert!(!h.app.palette_ui.open);
        }
        h.press_key(Modifiers::ALT, Key::N);
        assert!(h.app.launcher.open);
        h.press_key(Modifiers::NONE, Key::Escape);
        h.press_key(Modifiers::ALT, Key::O);
        assert!(h.app.wizard_open);
        h.press_key(Modifiers::NONE, Key::Escape);

        // Toggle open + close: Ctrl+Shift+B, Alt+S, Alt+P, Ctrl+/
        h.press_key(CTRL_SHIFT_MOD, Key::B);
        assert!(h.app.broadcast_modal.open);
        h.press_key(CTRL_SHIFT_MOD, Key::B);
        assert!(!h.app.broadcast_modal.open);

        h.press_key(Modifiers::ALT, Key::S);
        assert!(h.app.skill_modal.open);
        h.press_key(Modifiers::ALT, Key::S);
        assert!(!h.app.skill_modal.open);

        h.press_key(Modifiers::ALT, Key::P);
        assert!(h.app.profiles_modal.open);
        h.press_key(Modifiers::ALT, Key::P);
        assert!(!h.app.profiles_modal.open);

        h.press_key(CTRL_MOD, Key::Slash);
        assert!(h.app.shortcuts_open);
        h.press_key(CTRL_MOD, Key::Slash);
        assert!(!h.app.shortcuts_open);

        // Alt+1 .. Alt+9 across 9 workspaces!
        let mut ws_ids = vec![h.app.ws_mgr.workspaces[0].id.clone()];
        for i in 2..=9 {
            ws_ids.push(h.app.ws_mgr.create_workspace(Some(&format!("{i}: WS"))));
        }
        h.step(vec![]);
        let num_keys = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (idx, key) in num_keys.into_iter().enumerate() {
            h.press_key(Modifiers::ALT, key);
            assert_eq!(h.app.ws_mgr.active_workspace_id, ws_ids[idx], "Alt+{} failed to switch workspace", idx + 1);
        }
    }
}

#[cfg(test)]
mod pillar_b_manager_tests {
    use super::*;

    fn drain_until<F>(worker: &GitWorker, timeout: Duration, mut pred: F) -> Vec<GitEvent>
    where
        F: FnMut(&[GitEvent]) -> bool,
    {
        let mut collected = Vec::new();
        let start = Instant::now();
        while start.elapsed() < timeout {
            collected.extend(worker.poll());
            if pred(&collected) {
                return collected;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        collected.extend(worker.poll());
        collected
    }

    #[test]
    fn git_manager_real_repo_unicode_status_v2_worktrees_and_coalescing() {
        let _slot = ConPtyTestSlot::acquire();
        let tmp = TempDirGuard::new("git_deep");
        let repo = tmp.path().join("repo with space");
        init_temp_git_repo(&repo, false);
        let repo_str = repo.to_string_lossy().to_string();

        // 1. Unborn HEAD must reject worktree creation cleanly without leaving orphan dirs
        let unborn_err = provision_git_worktree(&repo_str, "unborn-test");
        assert!(unborn_err.is_err());
        assert!(
            !tmp.path().join("repo with space-wt").exists(),
            "Unborn HEAD worktree failure must not leave empty -wt directory behind"
        );

        // 2. Stage & Unstage on unborn HEAD (Unicode + spaced filenames!)
        let spaced_rel = "dir with spaces/café résumé.txt";
        std::fs::create_dir_all(repo.join("dir with spaces")).unwrap();
        std::fs::write(repo.join(spaced_rel), "unicode content\n").unwrap();
        std::fs::write(repo.join("README.md"), "hello\n").unwrap();

        let worker = GitWorker::new(Context::default());
        worker.send(GitRequest::StageFile {
            cwd: repo_str.clone(),
            path: spaced_rel.into(),
        });
        let evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.staged.iter().any(|f| f.path == spaced_rel)))
        });
        assert!(evs.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.staged.iter().any(|f| f.path == spaced_rel))));

        worker.send(GitRequest::UnstageFile {
            cwd: repo_str.clone(),
            path: spaced_rel.into(),
        });
        let evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.staged.is_empty() && status.untracked.iter().any(|f| f.path == spaced_rel)))
        });
        assert!(!evs.is_empty());

        worker.send(GitRequest::StageAll { cwd: repo_str.clone() });
        worker.send(GitRequest::UnstageAll { cwd: repo_str.clone() });
        let evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().filter(|e| matches!(e, GitEvent::Snapshot { .. })).count() >= 2
        });
        assert!(matches!(
            evs.last(),
            Some(GitEvent::Snapshot { status, .. }) if status.staged.is_empty()
        ));

        // 3. Initial commit + GitWorker Refresh coalescing burst preserving mutating requests!
        let copy_src_content = "line-content-for-copy-detection-\n".repeat(20);
        std::fs::write(repo.join("tracked.txt"), "base-line\n").unwrap();
        std::fs::write(repo.join("orig_copy.txt"), &copy_src_content).unwrap();
        std::fs::write(repo.join("rename_me.txt"), &copy_src_content).unwrap();
        assert!(run_git_cli(&repo, &["add", "-A"]).status.success());
        assert!(run_git_cli(&repo, &["commit", "-m", "base"]).status.success());

        std::fs::write(repo.join("burst.txt"), "burst\n").unwrap();
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        worker.send(GitRequest::StageFile {
            cwd: repo_str.clone(),
            path: "burst.txt".into(),
        });
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        worker.send(GitRequest::Commit {
            cwd: repo_str.clone(),
            message: "coalesce commit".into(),
            stage_all: false,
        });
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });

        let burst_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::CommitSucceeded { .. }))
                && ev.iter().any(|e| matches!(e, GitEvent::Snapshot { commits, .. } if commits.iter().any(|c| c.message == "coalesce commit")))
        });
        assert!(
            burst_evs.iter().any(|e| matches!(e, GitEvent::CommitSucceeded { .. })),
            "Trailing Refresh must NEVER drop queued StageFile/Commit requests!"
        );

        // 4. Status v2: Rename (R), Copy (C), RM, RD, Binary/Truncated Untracked FileDiff, Untracked Dir
        assert!(run_git_cli(&repo, &["config", "diff.renames", "copies"]).status.success());
        assert!(run_git_cli(&repo, &["config", "status.renames", "copies"]).status.success());
        std::fs::rename(repo.join("rename_me.txt"), repo.join("renamed_rm.txt")).unwrap();
        assert!(run_git_cli(&repo, &["add", "-A"]).status.success());
        // Now modify renamed_rm.txt in worktree -> "RM" in porcelain=v2!
        std::fs::write(repo.join("renamed_rm.txt"), "modified after rename\n").unwrap();

        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        let rm_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.staged.iter().any(|f| f.status == "R")))
        });
        let rm_snap = rm_evs.iter().rev().find_map(|e| match e {
            GitEvent::Snapshot { status, .. } => Some(status),
            _ => None,
        }).unwrap();
        assert!(rm_snap.staged.iter().any(|f| f.path == "renamed_rm.txt" && f.status == "R"));
        assert!(rm_snap.unstaged.iter().any(|f| f.path == "renamed_rm.txt" && f.status == "M"));

        // Staged FileDiff on renamed file must find origPath and return diff
        worker.send(GitRequest::FileDiff {
            cwd: repo_str.clone(),
            path: "renamed_rm.txt".into(),
            staged: true,
        });
        let diff_ev = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::DiffLoaded { file_path: Some(p), .. } if p == "renamed_rm.txt"))
        });
        assert!(diff_ev.iter().any(|e| matches!(e, GitEvent::DiffLoaded { diff, .. } if diff.contains("rename"))));

        // Delete staged rename in worktree -> "RD"
        std::fs::remove_file(repo.join("renamed_rm.txt")).unwrap();
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        let rd_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.unstaged.iter().any(|f| f.path == "renamed_rm.txt" && f.status == "D")))
        });
        assert!(!rd_evs.is_empty());

        // Copy ("C"): modify orig_copy.txt + copy orig_copy.txt to copied.txt and stage both so git status v2 emits `2 C.`
        assert!(run_git_cli(&repo, &["reset", "--hard", "HEAD"]).status.success());
        std::fs::write(repo.join("copied.txt"), &copy_src_content).unwrap();
        std::fs::write(repo.join("orig_copy.txt"), format!("{copy_src_content}extra-mod\n")).unwrap();
        assert!(run_git_cli(&repo, &["add", "orig_copy.txt", "copied.txt"]).status.success());
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        let c_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.staged.iter().any(|f| f.path == "copied.txt")))
        });
        let c_snap = c_evs.iter().rev().find_map(|e| match e {
            GitEvent::Snapshot { status, .. } => Some(status),
            _ => None,
        }).unwrap();
        assert!(c_snap.staged.iter().any(|f| f.path == "copied.txt" && f.status == "C" && f.status_text == "Copied"));
        assert!(run_git_cli(&repo, &["reset", "--hard", "HEAD"]).status.success());

        // Binary + >256KB untracked diff + untracked directory + DiscardFile dir
        std::fs::write(repo.join("bin.dat"), [0u8, 1, 2, 0, 255]).unwrap();
        std::fs::write(repo.join("huge.txt"), "A\n".repeat(150_000)).unwrap();
        std::fs::create_dir_all(repo.join("untracked_dir")).unwrap();
        std::fs::write(repo.join("untracked_dir").join("x.txt"), "x").unwrap();

        worker.send(GitRequest::FileDiff { cwd: repo_str.clone(), path: "bin.dat".into(), staged: false });
        worker.send(GitRequest::FileDiff { cwd: repo_str.clone(), path: "huge.txt".into(), staged: false });
        worker.send(GitRequest::FileDiff { cwd: repo_str.clone(), path: "untracked_dir/".into(), staged: false });
        let fdiffs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().filter(|e| matches!(e, GitEvent::DiffLoaded { .. })).count() >= 3
        });
        assert!(fdiffs.iter().any(|e| matches!(e, GitEvent::DiffLoaded { diff, .. } if diff.contains("Binary file"))));
        assert!(fdiffs.iter().any(|e| matches!(e, GitEvent::DiffLoaded { diff, .. } if diff.contains("truncated at 256 KB"))));
        assert!(fdiffs.iter().any(|e| matches!(e, GitEvent::DiffLoaded { diff, .. } if diff.contains("Untracked directory"))));

        worker.send(GitRequest::DiscardFile { cwd: repo_str.clone(), path: "untracked_dir/".into() });
        worker.send(GitRequest::DiscardFile { cwd: repo_str.clone(), path: "bin.dat".into() });
        worker.send(GitRequest::DiscardFile { cwd: repo_str.clone(), path: "huge.txt".into() });
        assert!(wait_until(Duration::from_secs(12), || {
            let _ = worker.poll();
            !repo.join("untracked_dir").exists() && !repo.join("bin.dat").exists() && !repo.join("huge.txt").exists()
        }));

        // 5. Merge conflict ("u ") -> DiscardFile refuses unmerged file!
        assert!(run_git_cli(&repo, &["checkout", "-b", "branch-a"]).status.success());
        std::fs::write(repo.join("tracked.txt"), "branch-a-change\n").unwrap();
        assert!(run_git_cli(&repo, &["commit", "-am", "commit-a"]).status.success());
        assert!(run_git_cli(&repo, &["checkout", "main"]).status.success());
        std::fs::write(repo.join("tracked.txt"), "main-change\n").unwrap();
        assert!(run_git_cli(&repo, &["commit", "-am", "commit-main"]).status.success());
        let merge_out = run_git_cli(&repo, &["merge", "branch-a"]);
        assert!(!merge_out.status.success(), "Expected merge conflict");

        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        worker.send(GitRequest::DiscardFile { cwd: repo_str.clone(), path: "tracked.txt".into() });
        let conf_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Notice { is_error: true, message } if message.contains("unmerged")))
        });
        assert!(conf_evs.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.unstaged.iter().any(|f| f.status == "U"))));
        assert!(run_git_cli(&repo, &["merge", "--abort"]).status.success());

        // 6. Detached HEAD + Checkout + Worktrees (nested call resolves main root, remove + prune)
        assert!(run_git_cli(&repo, &["checkout", "--detach"]).status.success());
        worker.send(GitRequest::Refresh { cwd: repo_str.clone() });
        let det = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.branch.contains("detached")))
        });
        assert!(!det.is_empty());
        worker.send(GitRequest::Checkout { cwd: repo_str.clone(), branch: "main".into() });
        let back = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Snapshot { status, .. } if status.branch == "main"))
        });
        assert!(!back.is_empty());

        let (wt1, br1) = provision_git_worktree(&repo_str, "feat-1").expect("provision wt1");
        // Calling provision_git_worktree from inside wt1 must NOT nest wt-wt!
        let (wt2, br2) = provision_git_worktree(&wt1, "feat-2").expect("nested provision resolves main root");
        assert!(!wt2.contains("-wt-wt"));

        worker.send(GitRequest::RefreshWorktrees { cwd: repo_str.clone() });
        let wt_evs = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Worktrees { worktrees, .. } if worktrees.len() == 3))
        });
        assert!(!wt_evs.is_empty());

        // Refuse removing main worktree
        worker.send(GitRequest::RemoveWorktree {
            cwd: repo_str.clone(),
            worktree_path: repo_str.clone(),
            delete_branch: None,
        });
        let ref_ev = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Notice { is_error: true, message } if message.contains("Refused")))
        });
        assert!(!ref_ev.is_empty());

        // Remove wt1 & delete branch br1; manually delete wt2 and prune!
        worker.send(GitRequest::RemoveWorktree {
            cwd: repo_str.clone(),
            worktree_path: wt1.clone(),
            delete_branch: Some(br1),
        });
        std::fs::remove_dir_all(&wt2).unwrap();
        worker.send(GitRequest::PruneWorktrees { cwd: repo_str.clone() });
        let final_wts = drain_until(&worker, Duration::from_secs(12), |ev| {
            ev.iter().any(|e| matches!(e, GitEvent::Worktrees { worktrees, .. } if worktrees.len() == 1))
        });
        assert!(!final_wts.is_empty());
        let _ = br2;

        // 7. Path traversal & flag injection security validators
        assert!(is_valid_git_oid("deadbeef"));
        assert!(!is_valid_git_oid("--upload-pack=calc"));
        assert!(!is_safe_branch_name("-f"));
        assert!(!is_safe_branch_name("HEAD"));
        assert!(!is_safe_branch_name("a..b"));
        assert!(is_safe_branch_name("aqro/fix-1"));
        assert!(resolve_safe_repo_file(&repo_str, "../escape.txt").is_none());
        assert!(resolve_safe_repo_file(&repo_str, "/etc/passwd").is_none());
        assert!(resolve_safe_repo_file(&repo_str, "README.md").is_some());
    }

    #[test]
    fn task_board_manager_crud_links_empty_preserve_and_corrupt_utf8_backup() {
        let tmp = TempDirGuard::new("tasks_mgr");
        let dir = tmp.path().to_path_buf();

        // 1. Fresh dir seeds starter tasks
        let mut mgr = TaskBoardManager::with_dir(dir.clone());
        assert_eq!(mgr.tasks.len(), 2);

        // 2. CRUD & attach_dispatch & link clearing
        let t1 = mgr.add_task("  Task One  ", "  Brief One  ", AgentType::Claude, false);
        assert_eq!(t1.title, "Task One");
        assert_eq!(t1.status, KanbanStatus::Backlog);
        mgr.update_task(&t1.id, "Task One Updated", "Brief Updated", AgentType::OpenCode, true);
        mgr.attach_dispatch(&t1.id, "ws-9".into(), "pane-42".into(), Some("C:\\wt".into()));
        mgr.move_status(&t1.id, KanbanStatus::Review);

        let t2 = mgr.add_task("Task Two", "Brief Two", AgentType::Agy, false);
        mgr.attach_dispatch(&t2.id, "ws-9".into(), "pane-99".into(), None);

        // Reload from disk verifies persistence
        let mut mgr2 = TaskBoardManager::with_dir(dir.clone());
        let loaded_t1 = mgr2.tasks.iter().find(|t| t.id == t1.id).unwrap();
        assert_eq!(loaded_t1.title, "Task One Updated");
        assert_eq!(loaded_t1.status, KanbanStatus::Review);
        assert_eq!(loaded_t1.linked_pane_id.as_deref(), Some("pane-42"));

        mgr2.clear_links_for_pane("pane-42");
        assert!(mgr2.tasks.iter().find(|t| t.id == t1.id).unwrap().linked_pane_id.is_none());
        assert!(mgr2.tasks.iter().find(|t| t.id == t2.id).unwrap().linked_pane_id.is_some());

        mgr2.clear_links_for_workspace("ws-9");
        assert!(mgr2.tasks.iter().find(|t| t.id == t2.id).unwrap().linked_ws_id.is_none());

        mgr2.attach_dispatch(&t2.id, "ws-1".into(), "pane-1".into(), None);
        mgr2.clear_all_runtime_links();
        assert!(mgr2.tasks.iter().all(|t| t.linked_pane_id.is_none() && t.linked_ws_id.is_none()));

        // Delete all tasks -> empty [] MUST NOT re-seed starter tasks!
        let ids: Vec<String> = mgr2.tasks.iter().map(|t| t.id.clone()).collect();
        for id in ids {
            mgr2.delete_task(&id);
        }
        let mgr_empty = TaskBoardManager::with_dir(dir.clone());
        assert!(mgr_empty.tasks.is_empty(), "Empty tasks.json [] must stay empty instead of re-seeding");

        // 3. Invalid UTF-8 bytes in tasks.json & settings.json -> backup .corrupt.<ts>.bak + clean recovery
        std::fs::write(dir.join("tasks.json"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
        std::fs::write(dir.join("settings.json"), [0xff, 0xfe, b'{']).unwrap();
        let mgr_rec = TaskBoardManager::with_dir(dir.clone());
        assert_eq!(mgr_rec.tasks.len(), 2);
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(backups.iter().any(|n| n.starts_with("tasks.json.corrupt.") && n.ends_with(".bak")));
        assert!(backups.iter().any(|n| n.starts_with("settings.json.corrupt.") && n.ends_with(".bak")));
    }

    #[test]
    fn prompt_vault_manager_crud_validation_scratchpad_export_import_and_corrupt_backup() {
        let tmp = TempDirGuard::new("vault_mgr");
        let dir = tmp.path().to_path_buf();

        let mut vm = PromptVaultManager::with_dir(dir.clone());
        assert_eq!(vm.list_prompts().len(), 5);

        // Validation
        assert!(vm.try_create_prompt("   ", "cat", "body", vec![]).is_err());
        assert!(vm.try_create_prompt("title", "cat", "   ", vec![]).is_err());

        // Tag normalization + blank category -> "Custom"
        let p = vm
            .try_create_prompt(
                "  Check  ",
                "  ",
                "Check body",
                vec![" Rust ".into(), "rust".into(), "".into(), "QA".into()],
            )
            .unwrap();
        assert_eq!(p.category, "Custom");
        assert_eq!(p.tags, vec!["Rust", "QA"]);

        assert!(!vm.update_prompt(&p.id, "  ", "Security", "new body", vec![]));
        assert!(vm.update_prompt(&p.id, "Check v2", "Security", "Body v2", vec!["sec".into()]));
        assert!(vm.list_prompts().iter().any(|x| x.id == p.id && x.title == "Check v2"));

        // Export & Import JSON (deduplication, colliding ID regeneration, error checks)
        let exported = vm.export_json().unwrap();
        assert_eq!(vm.import_json(&exported).unwrap(), 0, "Identical prompts must deduplicate");

        let colliding = serde_json::json!([{
            "id": p.id,
            "title": "Different Title Same ID",
            "category": "",
            "content": "Different Content",
            "tags": ["a", "A"],
            "createdAt": 0,
            "updatedAt": 0
        }]).to_string();
        assert_eq!(vm.import_json(&colliding).unwrap(), 1);
        assert!(vm.import_json("  ").is_err());
        assert!(vm.import_json("{bad").is_err());
        assert!(vm.import_json(r#"[{"id":"1","title":"","category":"x","content":"y","tags":[],"createdAt":1,"updatedAt":1}]"#).is_err());

        assert!(vm.delete_prompt(&p.id));

        // Scratchpad round-trip + invalid UTF-8 backup
        vm.try_save_scratchpad("hello scratchpad").unwrap();
        assert_eq!(vm.load_scratchpad(), "hello scratchpad");
        std::fs::write(dir.join("scratchpad.md"), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(vm.load_scratchpad(), "");

        // Corrupt prompts.json UTF-8 backup
        std::fs::write(dir.join("prompts.json"), [0xff, 0xfe, 0x01]).unwrap();
        let vm_rec = PromptVaultManager::with_dir(dir.clone());
        assert_eq!(vm_rec.list_prompts().len(), 5);
        let files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(files.iter().any(|f| f.starts_with("prompts.json.corrupt.") && f.ends_with(".bak")));
        assert!(files.iter().any(|f| f.starts_with("scratchpad.md.corrupt.") && f.ends_with(".bak")));
    }

    #[test]
    fn project_manager_root_preservation_dedupe_corrupt_backup_and_reveal_err() {
        let tmp = TempDirGuard::new("proj_mgr");
        let dir = tmp.path().to_path_buf();

        // C:\ root preservation
        assert_eq!(normalize_key(r"C:\"), "c:/");
        assert_eq!(normalize_key("C:/"), "c:/");
        assert_eq!(normalize_key(r"\\?\C:\Foo\Bar\"), normalize_key("c:/foo//bar"));

        let mut pm = ProjectManager::with_dir(dir.clone());
        let root_p = pm.register(None, r"C:\", AgentType::Agy, vec!["s1".into()]);
        assert_eq!(root_p.path, r"C:\");

        // Dedupe across slash/case variants
        let sub = tmp.path().join("MyProj");
        std::fs::create_dir_all(&sub).unwrap();
        let s1 = sub.to_string_lossy().to_string();
        let s2 = format!("{}/", s1.replace('\\', "/").to_lowercase());
        let p1 = pm.register(Some("First"), &s1, AgentType::Claude, vec![]);
        let p2 = pm.register(Some("Updated"), &s2, AgentType::Agy, vec!["sk".into()]);
        assert_eq!(p1.id, p2.id);
        assert_eq!(p2.name, "Updated");
        assert!(pm.find_by_path(&s1).is_some());
        assert!(pm.remove(&p1.id));

        // Corrupt invalid-UTF-8 backup
        std::fs::write(dir.join("projects.json"), [0xff, 0xfe, 0x02]).unwrap();
        let pm2 = ProjectManager::with_dir(dir.clone());
        assert!(!pm2.list().is_empty());
        assert!(std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with("projects.json.corrupt.")));

        // reveal_in_explorer error returns (never launches explorer.exe)
        assert!(ProjectManager::reveal_in_explorer("").is_err());
        assert!(ProjectManager::reveal_in_explorer(&tmp.path().join("nonexistent_dir_123").to_string_lossy()).is_err());
    }

    #[test]
    fn profile_manager_crud_blocked_env_isolation_toolchains_and_default_promotion() {
        let tmp = TempDirGuard::new("prof_mgr");
        let mut pm = ProfileManager::with_dir(tmp.path().to_path_buf());

        // Seeded Agy profiles have is_default == false
        assert!(pm.default_for(AgentType::Agy).is_none());

        // Alias & env validation
        assert!(pm.create(AgentType::Claude, "   ", "Blank", "", HashMap::new()).is_err());
        assert!(pm.create(AgentType::Claude, "CON", "Reserved", "", HashMap::new()).is_err());
        assert!(pm.create(AgentType::Claude, "NUL", "Reserved", "", HashMap::new()).is_err());

        for bad_key in [
            "PATH",
            "COMSPEC",
            "LD_PRELOAD",
            "NODE_OPTIONS",
            "RUSTC_WRAPPER",
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER",
            "GIT_SSH_COMMAND",
            "GIT_CONFIG_PARAMETERS",
            "GIT_ASKPASS",
            "PYTHONSTARTUP",
            "PYTHONPATH",
            "JAVA_TOOL_OPTIONS",
            "DOTNET_STARTUP_HOOKS",
            "OPENSSL_CONF",
            "BAD KEY",
            "A=B",
        ] {
            let mut env = HashMap::new();
            env.insert(bad_key.to_string(), "evil".into());
            assert!(
                pm.create(AgentType::Claude, "sec-chk", "Sec", "", env).is_err(),
                "Failed to block env key: {bad_key}"
            );
        }

        // Case-insensitive duplicate env key rejected
        let mut dup_env = HashMap::new();
        dup_env.insert("API_KEY".into(), "1".into());
        dup_env.insert("api_key".into(), "2".into());
        assert!(pm.create(AgentType::Claude, "dup-env", "Dup", "", dup_env).is_err());

        // Create two Claude profiles, verify scoped_env isolation + toolchains + default promotion on delete!
        let mut c_env = HashMap::new();
        c_env.insert("CUSTOM_VAR".into(), "safe_val".into());
        // Even if profile somehow tried HOME in raw JSON, scoped_env overwrites HOME/APPDATA/XDG AFTER custom env!
        let p1 = pm.create(AgentType::Claude, "work", "Work", "", c_env).unwrap();
        let p2 = pm.create(AgentType::Claude, "oss", "OSS", "", HashMap::new()).unwrap();
        pm.set_default(&p1.id);
        assert_eq!(pm.default_for(AgentType::Claude).unwrap().id, p1.id);
        assert!(pm.get_for_agent(AgentType::Claude, "work").is_some());

        let scoped = pm.scoped_env(Some(&p1.id));
        let expected_storage = tmp.path().join("profiles").join("claude").join("work");
        assert_eq!(scoped.get("HOME").unwrap(), &expected_storage.to_string_lossy().to_string());
        assert_eq!(scoped.get("USERPROFILE").unwrap(), &expected_storage.to_string_lossy().to_string());
        assert_eq!(
            scoped.get("CLAUDE_CONFIG_DIR").unwrap(),
            &expected_storage.join(".claude").to_string_lossy().to_string()
        );
        assert_eq!(
            scoped.get("XDG_CONFIG_HOME").unwrap(),
            &expected_storage.join(".config").to_string_lossy().to_string()
        );
        assert_eq!(
            scoped.get("APPDATA").unwrap(),
            &expected_storage.join("AppData").join("Roaming").to_string_lossy().to_string()
        );
        assert_eq!(scoped.get("AQRO_PROFILE").unwrap(), "work");
        assert_eq!(scoped.get("AQRO_AGENT").unwrap(), "claude");
        if let Some(rh) = dirs::home_dir() {
            if rh.join(".cargo").is_dir() {
                assert_eq!(scoped.get("CARGO_HOME").unwrap(), &rh.join(".cargo").to_string_lossy().to_string());
            }
        }

        // Delete default p1 -> promotes p2 to default & removes storage dir!
        assert!(pm.delete(&p1.id));
        assert!(!expected_storage.exists());
        assert_eq!(pm.default_for(AgentType::Claude).unwrap().id, p2.id);

        pm.clear_default(AgentType::Claude);
        assert!(pm.default_for(AgentType::Claude).is_none());
    }

    #[test]
    fn skill_library_yaml_roundtrip_recursive_inject_all_5_templates_and_ssrf_edges() {
        let tmp = TempDirGuard::new("skills_deep");
        let skills_dir = tmp.path().join("skills");
        let lib = SkillLibrary::with_dir(skills_dir.clone());

        // 1. Rich YAML frontmatter round-trip (BOM, escapes, block scalars, list styles, source, H1 title)
        let rich_dir = skills_dir.join("Custom_Dir_Name");
        std::fs::create_dir_all(rich_dir.join("scripts").join("nested")).unwrap();
        std::fs::write(
            rich_dir.join("scripts").join("nested").join("helper.py"),
            "print('ok')\n",
        )
        .unwrap();
        std::fs::write(
            rich_dir.join("SKILL.md"),
            "\u{feff}---\nname: Custom_Dir_Name\ndescription: |\n  Line one\n  Line two\ntrigger_conditions:\n  - \"alpha, beta\"\n  - gamma\ntags: [\"x \\\"y\\\"\", 'it''s', z]\nsource: claude\n---\n\n# Fallback H1 Title\n\nSkill body text.\n",
        )
        .unwrap();
        lib.invalidate_cache();
        let sk = lib.get_skill("Custom_Dir_Name").expect("load non-slug folder skill");
        assert_eq!(sk.title, "Fallback H1 Title");
        assert_eq!(sk.description, "Line one\nLine two");
        assert_eq!(sk.trigger_conditions, vec!["alpha, beta", "gamma"]);
        assert_eq!(sk.tags, vec!["x \"y\"", "it's", "z"]);
        assert_eq!(sk.source, Some(SkillSource::Claude));
        assert!(sk.files.iter().any(|f| f == "scripts/nested/helper.py"));

        // Save round-trip preserves source & escapes
        let saved = lib
            .save_skill(
                "roundtrip-skill",
                "Title \"Quoted\"",
                "Desc \\ Slash",
                &["a, b".into()],
                &["tag1".into()],
                "# Body",
            )
            .unwrap();
        assert_eq!(saved.title, "Title \"Quoted\"");
        assert_eq!(saved.description, "Desc \\ Slash");
        assert_eq!(saved.trigger_conditions, vec!["a, b"]);

        // 2. Recursive inject across all 4 agent ecosystems
        let proj = tmp.path().join("target_proj");
        std::fs::create_dir_all(&proj).unwrap();
        for (ag, eco) in [
            (AgentType::Agy, ".agents"),
            (AgentType::Claude, ".claude"),
            (AgentType::OpenCode, ".opencode"),
            (AgentType::Hermes, ".hermes"),
        ] {
            lib.inject_to_project(&proj.to_string_lossy(), "Custom_Dir_Name", ag)
                .unwrap();
            assert!(proj
                .join(eco)
                .join("skills")
                .join("Custom_Dir_Name")
                .join("scripts")
                .join("nested")
                .join("helper.py")
                .is_file());
        }

        // 3. All 5 Project Scaffolder Templates
        let vault = PromptVaultManager::with_dir(tmp.path().join("vault"));
        let attached = vec![vault.list_prompts()[0].clone()];
        let scaf_root = tmp.path().join("scaf").to_string_lossy().to_string();

        let p_empty = lib.scaffold_project(&scaf_root, "app-empty", TemplateType::Empty, &[], &[AgentType::Agy], &[]).unwrap();
        assert!(Path::new(&p_empty).join(".gitignore").is_file());
        assert!(Path::new(&p_empty).join(".git").is_dir());

        let p_react = lib.scaffold_project(&scaf_root, "app-react", TemplateType::ReactVite, &["roundtrip-skill".into()], &[AgentType::Agy], &attached).unwrap();
        assert!(Path::new(&p_react).join("tsconfig.json").is_file());
        assert!(Path::new(&p_react).join("vite.config.ts").is_file());
        assert!(Path::new(&p_react).join("src").join("App.tsx").is_file());
        assert!(Path::new(&p_react).join("CONTEXT_PROMPTS.md").is_file());
        assert!(Path::new(&p_react).join(".agents").join("skills").join("roundtrip-skill").is_dir());

        let p_node = lib.scaffold_project(&scaf_root, "app-node", TemplateType::NodeTs, &[], &[AgentType::Claude], &[]).unwrap();
        assert!(Path::new(&p_node).join("tsconfig.json").is_file());
        assert!(Path::new(&p_node).join("src").join("index.ts").is_file());

        let p_py = lib.scaffold_project(&scaf_root, "app-py", TemplateType::PythonFastApi, &[], &[AgentType::OpenCode], &[]).unwrap();
        assert!(Path::new(&p_py).join("requirements.txt").is_file());
        assert!(Path::new(&p_py).join("main.py").is_file());

        let p_rust = lib.scaffold_project(&scaf_root, "123-rust", TemplateType::RustCargo, &[], &[AgentType::Hermes], &[]).unwrap();
        let cargo_toml = std::fs::read_to_string(Path::new(&p_rust).join("Cargo.toml")).unwrap();
        assert!(cargo_toml.contains("name = \"app-123-rust\""));
        assert!(Path::new(&p_rust).join("src").join("main.rs").is_file());

        // 4. SSRF Validator edge cases
        for bad in [
            "https://localhost./SKILL.md",
            "https://localhost\\SKILL.md",
            "https://1.1.1.1:0/SKILL.md",
            "https://[::127.0.0.1]/SKILL.md",
            "https://[::ffff:127.0.0.1]/SKILL.md",
            "https://198.18.0.1/SKILL.md",
            "https://240.0.0.1/SKILL.md",
            "https://[2001:db8::1]/SKILL.md",
            "https://224.0.0.1/SKILL.md",
            "https://[ff02::1]/SKILL.md",
        ] {
            assert!(validate_public_https_url(bad).is_err(), "SSRF missed: {bad}");
            assert!(lib.import_from_url(bad).is_err());
        }
        assert!(is_non_public_ip(IpAddr::V4(Ipv4Addr::new(198, 18, 0, 1))));
        assert!(is_non_public_ip(IpAddr::V6(Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0x7f00, 1))));
        assert!(validate_socket_addr_public(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 443)).is_err());
        assert!(validate_socket_addr_public(&SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 443)).is_ok());
    }

    #[test]
    fn pty_conpty_telemetry_transcript_scrollback_and_atomic_write_stress() {
        let _slot = ConPtyTestSlot::acquire();
        let tmp = TempDirGuard::new("pty_atomic");

        // 1. atomic_write multi-thread concurrent stress test
        let target = tmp.path().join("concurrent.json");
        let mut handles = Vec::new();
        for tid in 0..8 {
            let p = target.clone();
            handles.push(std::thread::spawn(move || {
                for iter in 0..35 {
                    let payload = format!(r#"{{"thread":{tid},"iter":{iter},"pad":"{}"}}"#, "X".repeat(120));
                    atomic_write(&p, payload.as_bytes()).expect("atomic_write");
                    if let Ok(raw) = std::fs::read_to_string(&p) {
                        let parsed: serde_json::Value = serde_json::from_str(&raw)
                            .unwrap_or_else(|e| panic!("Corrupt JSON observed during concurrent atomic_write: {e} raw={raw:?}"));
                        assert!(parsed.get("thread").is_some());
                    }
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let leftover_tmps: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover_tmps.is_empty(), "atomic_write left stale temp files: {leftover_tmps:?}");

        // 2. ConPTY Telemetry (NeedsYou over spinner, echo grace, Working->Done + burst reset, scrollback + wrap)
        let ctx = Context::default();
        let mut pty_mgr = PtyManager::new(ctx);
        let cwd = tmp.path().to_string_lossy().to_string();
        let spawn_t0 = Instant::now();
        let sess = pty_mgr
            .spawn(AgentType::Custom, &cwd, &["-NoProfile".into()], HashMap::new(), 36, 8)
            .expect("spawn narrow ConPTY");

        // Wait for PowerShell prompt AND >1050ms uptime so startup burst clears & telemetry arms
        assert!(
            wait_until(Duration::from_secs(12), || {
                let tx = sess.extract_clean_transcript(80).join("\n");
                tx.contains("PS ")
            }),
            "PowerShell prompt did not appear in narrow ConPTY"
        );
        let min_uptime = Duration::from_millis(1100);
        if let Some(rem) = min_uptime.checked_sub(spawn_t0.elapsed()) {
            std::thread::sleep(rem);
        }
        std::thread::sleep(Duration::from_millis(350));

        // Emit long wrapped line + >20 scrollback lines -> test extract_clean_transcript + Working->Done
        let long_tok = "WRAP_HEAD_1234567890_MIDDLE_ABCDEFGHIJKLMNOPQRSTUVWXYZ_TAIL";
        sess.paste_and_submit(
            &format!("Write-Host '{long_tok}'; 1..22 | ForEach-Object {{ Write-Host \"ROW_$_\" }}"),
            true,
        );
        assert!(wait_until(Duration::from_secs(12), || {
            sess.activity_state(false) == AgentActivityState::Working
                || sess.extract_clean_transcript(80).join("\n").contains("ROW_22")
        }));
        assert!(wait_until(Duration::from_secs(12), || {
            sess.extract_clean_transcript(80).join("\n").contains("ROW_22")
        }));
        let tx = sess.extract_clean_transcript(80);
        assert!(
            tx.iter().any(|l| l.contains(long_tok)),
            "extract_clean_transcript must preserve scrollback and join wrapped lines! Got: {tx:?}"
        );
        assert!(
            wait_until(Duration::from_secs(12), || {
                sess.activity_state(false) == AgentActivityState::Done
            }),
            "Expected Working -> Done transition once output quiets while unfocused"
        );
        sess.mark_reviewed();
        assert_eq!(sess.activity_state(false), AgentActivityState::Idle);

        // NeedsYou persisting over spinner Working ticks + echo grace
        sess.paste_and_submit(
            "Start-Sleep -Milliseconds 900; $p = 'Allow ' + 'once?'; Write-Host \"$p (y/n)\"; 1..14 | ForEach-Object { Write-Host -NoNewline (\"`rSpin $_\"); Start-Sleep -Milliseconds 70 }",
            true,
        );
        assert!(
            wait_until(Duration::from_secs(12), || {
                sess.activity_state(false) == AgentActivityState::NeedsYou
            }),
            "NeedsYou must persist even while spinner emits Working ticks!"
        );

        // Echo grace: write_bytes dismisses prompt signature so NeedsYou clears immediately
        sess.write_bytes(b"y\r");
        assert_ne!(sess.activity_state(false), AgentActivityState::NeedsYou);

        pty_mgr.kill_all();
    }
}
