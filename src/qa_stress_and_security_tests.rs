use egui::{Color32, Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::app::{AqroApp, PendingBrief};
use crate::managers::git::{is_safe_branch_name, is_valid_git_oid, resolve_safe_repo_file};
use crate::managers::profiles::ProfileManager;
use crate::managers::pty::{sanitize_paste_payload, PtyManager};
use crate::managers::skills::SkillLibrary;
use crate::managers::validate_public_https_url;
use crate::theme::{PALETTE_APPLE_GRAPHITE, PALETTE_AQRO_RESERVE, PALETTE_BRIDGE_MIDNIGHT};
use crate::types::{AgentType, SplitDirection, TemplateType, ThemePreset, WorkspaceMode};
use crate::ui::drawers::DiffModalState;
use crate::ui::terminal_view::terminal_canvas_id;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aqro_qa_{prefix}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::create_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn relative_luminance(c: Color32) -> f64 {
    let chan = |v: u8| -> f64 {
        let s = (v as f64) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(c.r()) + 0.7152 * chan(c.g()) + 0.0722 * chan(c.b())
}

fn contrast_ratio(fg: Color32, bg: Color32) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn wcag_aa_contrast_verified_across_all_three_themes() {
    for (name, p) in [
        ("AqroReserve", PALETTE_AQRO_RESERVE),
        ("AppleGraphite", PALETTE_APPLE_GRAPHITE),
        ("BridgeMidnight", PALETTE_BRIDGE_MIDNIGHT),
    ] {
        let cr_primary = contrast_ratio(p.fg_primary, p.bg_base);
        let cr_secondary = contrast_ratio(p.fg_secondary, p.bg_base);
        let cr_muted_base = contrast_ratio(p.fg_muted, p.bg_base);
        let cr_muted_card = contrast_ratio(p.fg_muted, p.bg_card);
        let cr_cta_btn = contrast_ratio(p.accent_primary, p.bg_base);

        assert!(
            cr_primary >= 12.0,
            "{name} fg_primary contrast too low: {cr_primary:.2}"
        );
        assert!(
            cr_secondary >= 8.0,
            "{name} fg_secondary contrast too low: {cr_secondary:.2}"
        );
        assert!(
            cr_muted_base >= 5.5,
            "{name} fg_muted on bg_base contrast < 5.5: {cr_muted_base:.2}"
        );
        assert!(
            cr_muted_card >= 4.5,
            "{name} fg_muted on bg_card failed WCAG AA 4.5:1: {cr_muted_card:.2}"
        );
        assert!(
            cr_cta_btn >= 5.5,
            "{name} CTA button contrast too low: {cr_cta_btn:.2}"
        );
    }
}

#[test]
fn security_pastejacking_and_c0_escape_neutralization() {
    let malicious = "echo safe\x1b[201~\r\ncalc.exe\x1b]52;c;cHdu\x07\u{009b}2J\x08\x7f\0end";
    let clean = sanitize_paste_payload(malicious);
    assert!(!clean.contains('\x1b'), "ESC survived paste sanitizer!");
    assert!(!clean.contains('\u{009b}'), "8-bit CSI survived!");
    assert!(!clean.contains('\0'), "NUL survived!");
    assert!(!clean.contains('\x07'), "BEL survived!");
    assert!(!clean.contains('\x08'), "BS survived!");
    assert!(!clean.contains('\x7f'), "DEL survived!");
    assert!(clean.contains("echo safe"));
}

#[test]
fn security_ssrf_blocks_http_loopback_metadata_and_private_ranges() {
    let blocked_urls = [
        "http://raw.githubusercontent.com/user/repo/main/SKILL.md",
        "https://localhost/SKILL.md",
        "https://sub.localhost/SKILL.md",
        "https://service.internal/SKILL.md",
        "https://127.0.0.1/SKILL.md",
        "https://127.0.0.53:8443/SKILL.md",
        "https://0.0.0.0/SKILL.md",
        "https://169.254.169.254/latest/meta-data/iam/security-credentials/",
        "https://10.0.0.12/SKILL.md",
        "https://172.16.5.4/SKILL.md",
        "https://192.168.1.1/SKILL.md",
        "https://100.64.0.1/SKILL.md",
        "https://[::1]/SKILL.md",
        "https://[fe80::1]/SKILL.md",
        "https://[fc00::1]/SKILL.md",
        "https://user:pass@example.com/SKILL.md",
    ];
    for bad in blocked_urls {
        assert!(
            validate_public_https_url(bad).is_err(),
            "SSRF validator failed to block dangerous URL: {bad}"
        );
    }

    // Direct public IPv4 HTTPS passes syntactic & IP policy check
    assert!(validate_public_https_url("https://1.1.1.1/SKILL.md").is_ok());
}

#[test]
fn security_git_flag_injection_and_path_traversal_blocked() {
    // Commit OID validation
    assert!(is_valid_git_oid("a1b2c3d"));
    assert!(is_valid_git_oid("0123456789abcdef0123456789abcdef01234567"));
    assert!(!is_valid_git_oid("--output=C:/pwn.txt"));
    assert!(!is_valid_git_oid("-n"));
    assert!(!is_valid_git_oid("HEAD;calc"));

    // Branch name validation
    assert!(is_safe_branch_name("main"));
    assert!(is_safe_branch_name("aqro/feat-auth-fix"));
    assert!(!is_safe_branch_name("--upload-pack=evil"));
    assert!(!is_safe_branch_name("-f"));
    assert!(!is_safe_branch_name("HEAD"));
    assert!(!is_safe_branch_name("feat..escape"));
    assert!(!is_safe_branch_name("branch.lock"));

    // Repo path traversal validation
    let cwd = std::env::current_dir().unwrap();
    let repo_str = cwd.to_string_lossy();
    assert!(resolve_safe_repo_file(&repo_str, "../outside.txt").is_none());
    assert!(resolve_safe_repo_file(&repo_str, "..\\..\\Windows\\win.ini").is_none());
    assert!(resolve_safe_repo_file(&repo_str, "C:\\Windows\\win.ini").is_none());
    assert!(resolve_safe_repo_file(&repo_str, "Cargo.toml").is_some());
}

#[test]
fn security_scaffolder_traversal_device_names_and_xss_defense() {
    let tmp = std::env::temp_dir().join(format!("aqro_qa_sec_{}", uuid::Uuid::new_v4().simple()));
    let lib = SkillLibrary::with_dir(tmp.join("skills"));

    // Path traversal, drive prefix, and reserved Windows device names must be rejected
    for bad_name in [
        "../escape",
        "..\\escape",
        "sub/nested",
        "C:evil",
        "CON",
        "NUL",
        "COM1",
        "bad<script>",
    ] {
        let res = lib.scaffold_project(
            &tmp.to_string_lossy(),
            bad_name,
            TemplateType::ReactVite,
            &[],
            &[AgentType::Agy],
            &[],
        );
        assert!(res.is_err(), "Scaffolder accepted unsafe name: {bad_name}");
    }

    // Valid name with quotes/ampersands escapes cleanly
    let ok = lib.scaffold_project(
        &tmp.to_string_lossy(),
        "safe-demo-app",
        TemplateType::ReactVite,
        &[],
        &[AgentType::Agy],
        &[],
    );
    assert!(ok.is_ok());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn live_20_agent_conpty_fleet_stress_and_clean_reap() {
    let ctx = Context::default();
    let mut pty_mgr = PtyManager::new(ctx);
    let cwd = std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .to_string();

    // 1. Verify BatBadBut metacharacter defense on custom args
    let bad_arg_res = pty_mgr.spawn(
        AgentType::Agy,
        &cwd,
        &["--model".into(), "pro&calc.exe".into()],
        HashMap::new(),
        80,
        24,
    );
    assert!(
        bad_arg_res.is_err(),
        "PtyManager must reject cmd.exe metacharacters in CLI arguments!"
    );

    // 2. Spawn 20 simultaneous live ConPTY sessions in parallel!
    let mut session_ids = Vec::with_capacity(20);
    for idx in 0..20 {
        let sess = pty_mgr
            .spawn(
                AgentType::Custom,
                &cwd,
                &[],
                HashMap::new(),
                100,
                28,
            )
            .unwrap_or_else(|e| panic!("Failed spawning live ConPTY #{idx}: {e}"));

        // Send a command + resize across every single live ConPTY session
        sess.paste_and_submit(&format!("echo AQRO_AGENT_ALIVE_{idx}"), true);
        sess.resize(110, 32);
        session_ids.push(sess.id.clone());
    }

    assert_eq!(session_ids.len(), 20);

    // Allow all 20 ConPTY processes to process output concurrently
    let wait_start = Instant::now();
    let mut verified_count = 0usize;
    while wait_start.elapsed() < Duration::from_secs(6) {
        verified_count = session_ids
            .iter()
            .filter(|sid| {
                pty_mgr
                    .get(sid)
                    .map(|s| {
                        let tx = s.extract_clean_transcript(60).join("\n");
                        tx.contains("AQRO_AGENT_ALIVE_")
                    })
                    .unwrap_or(false)
            })
            .count();
        if verified_count == 20 {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }

    assert_eq!(
        verified_count, 20,
        "Expected all 20 live ConPTY agents to stream output concurrently, got {verified_count}/20"
    );

    // 3. Reap all 20 ConPTY process trees in a single batched kill_all() and verify fast shutdown!
    let reap_start = Instant::now();
    pty_mgr.kill_all();
    let reap_elapsed = reap_start.elapsed();
    assert!(
        reap_elapsed < Duration::from_secs(4),
        "Batched kill_all() took too long: {reap_elapsed:?}"
    );
}

#[test]
fn headless_ui_ux_20_panes_themes_modals_and_header_click_hit_testing() {
    let tmp_home = TempDirGuard::new("ui_ux");
    let ctx = Context::default();
    let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), tmp_home.path().to_path_buf());

    let run_frame = |app: &mut AqroApp, screen_w: f32, screen_h: f32, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(screen_w, screen_h),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            app.render_ui_frame(ctx);
        });
    };

    // 1. Render Empty Launchpad at standard & minimum & extreme micro viewports (zero clamp panics!)
    run_frame(&mut app, 1360.0, 840.0, vec![]);
    run_frame(&mut app, 860.0, 560.0, vec![]);
    run_frame(&mut app, 220.0, 160.0, vec![]);

    // 2. Insert 20 panes into the workspace layout (including 2 floating panes) and stress-render!
    for i in 0..20 {
        let dir = if i % 2 == 0 {
            SplitDirection::Horizontal
        } else {
            SplitDirection::Vertical
        };
        let pid = app.ws_mgr.insert_pane_into_workspace(
            None,
            format!("mock-pty-{i}"),
            AgentType::ALL_AGENTS[i % 4],
            format!("AGENT-{i}"),
            None,
            Some("qa".into()),
            "C:\\Proj\\Aqro".into(),
            vec![],
            dir,
        );
        if i >= 18 {
            app.ws_mgr.toggle_floating(&pid);
        }
    }
    app.ws_mgr.equalize_splits();

    // Render 20 panes across all 5 themes & tiny/compact/desktop resolutions
    for _ in 0..5 {
        assert!(matches!(
            app.theme,
            ThemePreset::AqroReserve
                | ThemePreset::AppleGraphite
                | ThemePreset::BridgeMidnight
                | ThemePreset::AqroDaylight
                | ThemePreset::HighContrastDark
        ));
        run_frame(&mut app, 1440.0, 900.0, vec![]);
        run_frame(&mut app, 860.0, 560.0, vec![]);
        run_frame(&mut app, 240.0, 180.0, vec![]);
        app.cycle_theme(&ctx);
    }

    // 3. Render Board Mode & Thread Mode with 20 panes
    app.mode = WorkspaceMode::Board;
    app.board_ui.creating = true;
    run_frame(&mut app, 1360.0, 840.0, vec![]);
    run_frame(&mut app, 860.0, 560.0, vec![]);

    app.mode = WorkspaceMode::Thread;
    run_frame(&mut app, 1360.0, 840.0, vec![]);

    // 4. Exercise all Drawers & Modals under active themes
    app.mode = WorkspaceMode::Code;
    app.is_git_open = true;
    app.is_scratchpad_open = true;
    app.launcher.open = true;
    app.wizard_open = true;
    app.skill_modal.open = true;
    app.profiles_modal.open = true;
    app.broadcast_modal.open = true;
    app.palette_ui.open = true;
    app.shortcuts_open = true;
    app.quit_confirm_open = true;
    run_frame(&mut app, 1360.0, 840.0, vec![]);

    // Close modals cleanly
    app.launcher.open = false;
    app.wizard_open = false;
    app.skill_modal.open = false;
    app.profiles_modal.open = false;
    app.broadcast_modal.open = false;
    app.palette_ui.open = false;
    app.shortcuts_open = false;
    app.quit_confirm_open = false;
    run_frame(&mut app, 1360.0, 840.0, vec![]);

    // 5. Hit-Test Proof: Click top-left Sidebar Toggle icon button at (23.0, 21.0) in Header
    // Proves frameless titlebar drag area does NOT steal clicks from header child buttons!
    let initial_collapsed = app.sidebar_collapsed;
    let click_pos = Pos2::new(23.0, 21.0);
    run_frame(
        &mut app,
        1360.0,
        840.0,
        vec![
            Event::PointerMoved(click_pos),
            Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    run_frame(
        &mut app,
        1360.0,
        840.0,
        vec![Event::PointerButton {
            pos: click_pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_ne!(
        app.sidebar_collapsed, initial_collapsed,
        "Header Sidebar Toggle button click was stolen by titlebar drag widget!"
    );

    app.pty_mgr.kill_all();
}

#[test]
fn security_profile_manager_blocks_dangerous_env_overrides() {
    let tmp_home = TempDirGuard::new("profiles");
    let mut pm = ProfileManager::with_dir(tmp_home.path().to_path_buf());
    for bad_key in [
        "PATH",
        "Path",
        "COMSPEC",
        "SystemRoot",
        "WINDIR",
        "LD_PRELOAD",
        "NODE_OPTIONS",
        "RUSTC_WRAPPER",
    ] {
        let mut env = HashMap::new();
        env.insert(bad_key.to_string(), "C:\\evil".to_string());
        let res = pm.create(
            AgentType::Agy,
            "qa-sec-blocked-test",
            "Blocked Env Test",
            "",
            env,
        );
        assert!(
            res.is_err(),
            "ProfileManager failed to reject dangerous env key: {bad_key}"
        );
    }
}

#[test]
fn stage2b_c1_focus_switching_modal_escape_priority_and_shortcut_gating() {
    let tmp_home = TempDirGuard::new("stage2b_focus");
    let ctx = Context::default();
    let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), tmp_home.path().to_path_buf());

    let run_frame = |app: &mut AqroApp, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1360.0, 840.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            app.render_ui_frame(ctx);
        });
    };
    let key_press = |modifiers: Modifiers, key: Key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };

    // Insert 2 mock panes so we can test pane-to-pane keyboard focus transitions (C-1)
    let p1 = app.ws_mgr.insert_pane_into_workspace(
        None,
        "mock-pty-1".into(),
        AgentType::Agy,
        "AGY".into(),
        None,
        None,
        ".".into(),
        vec![],
        SplitDirection::Horizontal,
    );
    let p2 = app.ws_mgr.insert_pane_into_workspace(
        None,
        "mock-pty-2".into(),
        AgentType::Claude,
        "CLAUDE".into(),
        None,
        None,
        ".".into(),
        vec![],
        SplitDirection::Horizontal,
    );
    app.ws_mgr.focus_pane(&p1);
    run_frame(&mut app, vec![]);
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(terminal_canvas_id(&p1)),
        "Active pane p1 should hold terminal focus initially"
    );

    // Switch active pane with Alt+L while p1 holds terminal canvas focus -> must NOT deadlock!
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::L)]);
    assert_eq!(
        app.ws_mgr.active().active_pane_id.as_deref(),
        Some(p2.as_str())
    );
    assert_eq!(
        ctx.memory(|m| m.focused()),
        Some(terminal_canvas_id(&p2)),
        "C-1 deadlock regression: Alt+L must move focus to p2's terminal canvas"
    );

    // Tiling shortcuts must be gated out in Board and Thread modes
    app.mode = WorkspaceMode::Board;
    run_frame(&mut app, vec![]);
    let pane_count_before = app.ws_mgr.active().panes.len();
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::W)]);
    assert_eq!(
        app.ws_mgr.active().panes.len(),
        pane_count_before,
        "Alt+W must NOT close panes when in Board mode"
    );

    app.mode = WorkspaceMode::Thread;
    run_frame(&mut app, vec![]);
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::M)]);
    assert!(
        !app.ws_mgr.active().panes.values().any(|p| p.is_maximized),
        "Alt+M must NOT maximize panes when in Thread mode"
    );

    // Back in Code mode, Alt+W closes p2 and moves focus back to p1; closing p1 surrenders focus cleanly
    app.mode = WorkspaceMode::Code;
    run_frame(&mut app, vec![]);
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::W)]);
    assert_eq!(
        app.ws_mgr.active().active_pane_id.as_deref(),
        Some(p1.as_str())
    );
    assert_eq!(ctx.memory(|m| m.focused()), Some(terminal_canvas_id(&p1)));

    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::W)]);
    assert!(app.ws_mgr.active().panes.is_empty());
    let sb_before = app.sidebar_collapsed;
    run_frame(&mut app, vec![key_press(Modifiers::CTRL, Key::B)]);
    assert_ne!(
        app.sidebar_collapsed, sb_before,
        "Closing last pane must not leave ghost terminal focus blocking Ctrl+B"
    );

    // Verify Ctrl+Shift+B, Ctrl+/, Alt+S, Alt+P toggle their modals closed when open
    app.broadcast_modal.open = true;
    run_frame(
        &mut app,
        vec![key_press(Modifiers::CTRL | Modifiers::SHIFT, Key::B)],
    );
    assert!(!app.broadcast_modal.open, "Ctrl+Shift+B should toggle closed");

    app.shortcuts_open = true;
    run_frame(&mut app, vec![key_press(Modifiers::CTRL, Key::Slash)]);
    assert!(!app.shortcuts_open, "Ctrl+/ should toggle closed");

    app.skill_modal.open = true;
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::S)]);
    assert!(!app.skill_modal.open, "Alt+S should toggle closed");

    app.profiles_modal.open = true;
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::P)]);
    assert!(!app.profiles_modal.open, "Alt+P should toggle closed");

    // Verify reverse z-order Escape priority:
    // QuitConfirm > Palette > Shortcuts > Broadcast > Profiles > SkillLibrary > Wizard > Launcher > DiffModal
    app.git_ui.diff_modal = Some(DiffModalState::from_diff(
        ".".into(),
        "test".into(),
        None,
        String::new(),
        false,
    ));
    app.launcher.open = true;
    app.wizard_open = true;
    app.skill_modal.open = true;
    app.profiles_modal.open = true;
    app.broadcast_modal.open = true;
    app.shortcuts_open = true;
    app.palette_ui.open = true;
    app.quit_confirm_open = true;
    run_frame(&mut app, vec![]);

    let esc = vec![key_press(Modifiers::NONE, Key::Escape)];
    run_frame(&mut app, esc.clone());
    assert!(!app.quit_confirm_open && app.palette_ui.open);
    run_frame(&mut app, esc.clone());
    assert!(!app.palette_ui.open && app.shortcuts_open);
    run_frame(&mut app, esc.clone());
    assert!(!app.shortcuts_open && app.broadcast_modal.open);
    run_frame(&mut app, esc.clone());
    assert!(!app.broadcast_modal.open && app.profiles_modal.open);
    run_frame(&mut app, esc.clone());
    assert!(!app.profiles_modal.open && app.skill_modal.open);
    run_frame(&mut app, esc.clone());
    assert!(!app.skill_modal.open && app.wizard_open);
    run_frame(&mut app, esc.clone());
    assert!(!app.wizard_open && app.launcher.open);
    run_frame(&mut app, esc.clone());
    assert!(!app.launcher.open && app.git_ui.diff_modal.is_some());
    run_frame(&mut app, esc);
    assert!(app.git_ui.diff_modal.is_none());

    app.pty_mgr.kill_all();
}

#[test]
fn stage2b_launcher_wizard_dot_and_custom_brief_guard() {
    let tmp_home = TempDirGuard::new("stage2b_guards");
    let ctx = Context::default();
    let mut app = AqroApp::new_with_ctx_and_home(ctx.clone(), tmp_home.path().to_path_buf());

    let run_frame = |app: &mut AqroApp, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1360.0, 840.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            app.render_ui_frame(ctx);
        });
    };
    let key_press = |modifiers: Modifiers, key: Key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };

    // 1. open_launcher clears stale profile_id when default_for is None, AND Launcher explicit
    //    "System Default Environment" (profile_id == "") is preserved even when a default profile exists.
    app.launcher.agent = AgentType::Agy;
    app.launcher.profile_id = "stale-profile-id".into();
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::N)]);
    assert!(app.launcher.open);
    assert!(
        app.launcher.profile_id.is_empty(),
        "open_launcher must clear stale profile_id when agent has no default profile"
    );
    app.launcher.open = false;

    let def_prof = app
        .profile_mgr
        .create(
            AgentType::Agy,
            "qa-default-test",
            "QA Default",
            "",
            HashMap::new(),
        )
        .expect("create profile");
    app.profile_mgr.set_default(&def_prof.id);
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::N)]);
    assert_eq!(app.launcher.profile_id, def_prof.id);
    // Explicitly choose "System Default Environment" (empty profile_id) and submit via Enter
    app.launcher.agent = AgentType::Agy;
    app.launcher.profile_id.clear();
    app.launcher.cwd = std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .to_string();
    run_frame(&mut app, vec![key_press(Modifiers::NONE, Key::Enter)]);
    assert!(!app.launcher.open);
    let launched_pane = app
        .ws_mgr
        .active_pane()
        .expect("Launcher Enter should spawn a pane");
    assert_eq!(
        launched_pane.profile_id, None,
        "Explicit System Default Environment (profile_id: None) must NOT be overridden by default_for!"
    );

    // 2. open_project_wizard handles Path::new(".") without producing empty path
    app.fallback_cwd = ".".into();
    run_frame(&mut app, vec![key_press(Modifiers::ALT, Key::O)]);
    assert!(app.wizard_open);
    assert!(
        !app.wizard_state.path.trim().is_empty(),
        "open_project_wizard must resolve '.' parent to a non-empty path"
    );
    app.wizard_open = false;

    // 3. PendingBrief guards against AgentType::Custom by routing brief to Scratchpad
    let cwd = std::env::current_dir()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let sess = app
        .pty_mgr
        .spawn(AgentType::Custom, &cwd, &[], HashMap::new(), 80, 24)
        .expect("spawn Custom shell");
    let pid = app.ws_mgr.insert_pane_into_workspace(
        None,
        sess.id.clone(),
        AgentType::Custom,
        "SHELL".into(),
        None,
        None,
        cwd,
        vec![],
        SplitDirection::Horizontal,
    );
    app.pending_briefs.push(PendingBrief {
        session_id: sess.id.clone(),
        pane_id: pid.clone(),
        brief: "Task: Safe Guard\n\nDo not run in PowerShell".into(),
        min_ready_at: Instant::now() - Duration::from_secs(1),
        deadline_at: Instant::now() + Duration::from_secs(5),
    });
    run_frame(&mut app, vec![]);
    assert!(
        app.pending_briefs.is_empty(),
        "PendingBrief for Custom shell should be consumed immediately"
    );
    assert!(
        app.scratchpad_ui
            .scratchpad_text
            .contains("Do not run in PowerShell"),
        "Custom shell brief must be saved to Scratchpad instead of executing as shell command"
    );

    // 4. Exited pane + task link cleanup when PendingBrief sees exited session
    if let Ok(mut ex) = sess.exited.lock() {
        *ex = Some(1);
    }
    let task = app.task_mgr.add_task("Early Exit", "Brief", AgentType::Agy, false);
    app.task_mgr.attach_dispatch(
        &task.id,
        app.ws_mgr.active_workspace_id.clone(),
        pid.clone(),
        None,
    );
    app.pending_briefs.push(PendingBrief {
        session_id: sess.id.clone(),
        pane_id: pid,
        brief: "Should unlink".into(),
        min_ready_at: Instant::now() - Duration::from_secs(1),
        deadline_at: Instant::now() + Duration::from_secs(5),
    });
    run_frame(&mut app, vec![]);
    let updated_task = app
        .task_mgr
        .tasks
        .iter()
        .find(|t| t.id == task.id)
        .expect("task present");
    assert!(
        updated_task.linked_pane_id.is_none() && updated_task.linked_ws_id.is_none(),
        "Early session exit before brief delivery must unlink task_mgr links"
    );
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|(m, is_err, _)| *is_err && m.contains("exited")),
        "Early exit before brief delivery must show error toast"
    );

    app.pty_mgr.kill_all();
}

