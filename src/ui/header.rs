use egui::{
    Context, CornerRadius, CursorIcon, Key, Margin, Modifiers, Pos2, Rect, RichText, Sense, Stroke,
    Ui, Vec2,
};

use crate::managers::pty::PtyManager;
use crate::theme::{border_subtle, draw_elevated_card, paint_focus_ring, palette, with_alpha};
use crate::types::{
    AgentActivityState, GitStatus, PaneLifecycle, ThemePreset, Workspace, WorkspaceMode,
};
use crate::ui::icons::{
    icon_button_ex, icon_button_with_pad, paint_icon, ui_icon, ui_status_orb, Icon,
};

#[derive(Default, Clone)]
pub struct FleetSummary {
    pub working_count: usize,
    pub needs_you_count: usize,
    pub done_count: usize,
    #[allow(dead_code)]
    pub total_cost_usd: f64,
    #[allow(dead_code)]
    pub total_turns: u32,
    pub collision_count: usize,
    #[allow(dead_code)]
    pub dormant_count: usize,
    pub first_urgent: Option<(String, String)>,  // (ws_id, pane_id)
    pub first_working: Option<(String, String)>, // (ws_id, pane_id)
    pub first_done: Option<(String, String)>,    // (ws_id, pane_id)
}

#[derive(Debug, Clone)]
pub enum HeaderAction {
    None,
    ToggleSidebar,
    SetMode(WorkspaceMode),
    OpenNewProject,
    OpenExistingFolder,
    OpenCommandPalette,
    OpenLauncher,
    JumpToPane { ws_id: String, pane_id: String },
    ToggleGit,
    ShowCollisions,
    EqualizeSplits,
    RotateLayout,
    OpenBroadcast,
    ToggleScratchpad,
    ToggleSkills,
    ToggleProfiles,
    ToggleAuditLog,
    CycleTheme,
    OpenShortcuts,
    OpenSettings,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
}

#[inline]
fn pill_activated(ui: &mut Ui, resp: &egui::Response, radius: u8) -> bool {
    paint_focus_ring(ui, resp.rect, radius, resp);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let key_act = resp.has_focus()
        && !ui.ctx().memory(|m| m.any_popup_open())
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Space)
        });
    resp.clicked() || key_act
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if s.chars().count() > max_chars {
        let keep = max_chars.saturating_sub(1);
        let prefix: String = s.chars().take(keep).collect();
        format!("{prefix}…")
    } else {
        s.to_string()
    }
}

#[inline]
fn hdr_icon_btn(
    ui: &mut Ui,
    icon: Icon,
    size: f32,
    pad: f32,
    color: egui::Color32,
    tip: &str,
    rects: &mut Vec<Rect>,
) -> bool {
    let r = icon_button_ex(ui, icon, size, pad, color, tip);
    rects.push(r.rect);
    r.clicked()
}

#[allow(clippy::too_many_arguments)]
pub fn render_header(
    ui: &mut Ui,
    active_cwd: &str,
    active_mode: WorkspaceMode,
    current_theme: ThemePreset,
    fleet: &FleetSummary,
    git_status: &GitStatus,
    skills_count: usize,
    profiles_count: usize,
    is_git_open: bool,
    is_scratchpad_open: bool,
    is_skills_open: bool,
    is_profiles_open: bool,
    is_maximized: bool,
) -> HeaderAction {
    let mut action = HeaderAction::None;
    let p = palette();
    let avail_w = ui.available_width();
    let narrow = avail_w < 1040.0;
    let wide = avail_w >= 1280.0;
    let icon_pad = if narrow { 4.0 } else { 6.0 };

    let folder_name = std::path::Path::new(active_cwd)
        .file_name()
        .filter(|n| !n.is_empty())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| active_cwd.to_string());

    let branch = if git_status.branch.is_empty() || git_status.branch == "no-repo" {
        "no-git"
    } else {
        &git_status.branch
    };
    let staged_cnt = git_status.staged.len();
    let unstaged_cnt = git_status.unstaged.len() + git_status.untracked.len();

    let header_outer_rect = Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(avail_w, 44.0),
    );
    // Register titlebar drag BEFORE child buttons so child widgets registered afterwards win hit-testing!
    let bg_drag = ui.interact(
        header_outer_rect,
        ui.id().with("frameless_titlebar_bg_drag"),
        Sense::click_and_drag(),
    );

    let mut child_rects: Vec<Rect> = Vec::with_capacity(24);

    let bar_frame = egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(if narrow { 6 } else { 10 }, 6))
        .stroke(Stroke::new(1.0, border_subtle()));

    bar_frame.show(ui, |ui| {
        ui.set_height(30.0);
        ui.set_clip_rect(header_outer_rect);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = if narrow { 2.0 } else { 4.0 };

            // Sidebar Toggle + Brand Emblem
            if hdr_icon_btn(
                ui,
                Icon::Layers,
                14.0,
                icon_pad,
                p.fg_secondary,
                "Toggle Fleet & Spaces Sidebar (Ctrl+B)",
                &mut child_rects,
            ) {
                action = HeaderAction::ToggleSidebar;
            }

            let logo_sz = if narrow { 20.0 } else { 22.0 };
            let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(logo_sz), Sense::hover());
            draw_elevated_card(
                ui.painter(),
                logo_rect,
                6,
                with_alpha(p.accent_primary, 28),
                Stroke::new(1.0, with_alpha(p.accent_primary, 115)),
                0,
            );
            paint_icon(ui.painter(), logo_rect.shrink(3.5), Icon::Logo, p.accent_primary);

            if wide {
                ui.label(
                    RichText::new("Aqro")
                        .color(p.fg_primary)
                        .strong()
                        .size(14.0),
                );
            }

            // Space / Repository Selector (single clean menu button, no double frame)
            let max_folder_chars = if narrow {
                8
            } else if !wide {
                10
            } else {
                11
            };
            let display_folder = truncate_chars(&folder_name, max_folder_chars);
            let menu_resp = ui
                .menu_button(
                    RichText::new(format!("{display_folder} ▾"))
                        .color(p.fg_primary)
                        .size(12.0),
                    |ui| {
                        ui.set_min_width(230.0);
                        ui.set_max_width(340.0);
                        ui.label(RichText::new("SPACE & REPOSITORY").color(p.fg_dim).small());
                        ui.separator();
                        if ui.button("New Project Wizard...  (Alt+O)").clicked() {
                            action = HeaderAction::OpenNewProject;
                            ui.close_menu();
                        }
                        if ui.button("Open Existing Folder...  (Ctrl+O)").clicked() {
                            action = HeaderAction::OpenExistingFolder;
                            ui.close_menu();
                        }
                        if ui.button("Studio Settings...").clicked() {
                            action = HeaderAction::OpenSettings;
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.add(
                            egui::Label::new(RichText::new(active_cwd).color(p.fg_muted).small())
                                .wrap(),
                        );
                    },
                )
                .response;
            let menu_resp = menu_resp.on_hover_text(active_cwd);
            child_rects.push(menu_resp.rect);

            // BridgeMind Operational Mode Segmented Control (Code | Board | Thread)
            let mode_frame = egui::Frame::new()
                .fill(p.bg_base)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(if narrow { 2 } else { 3 }, 2))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = if narrow { 1.0 } else { 2.0 };
                    for (mode, icon, tip) in [
                        (WorkspaceMode::Code, Icon::CodeGrid, "Code Tiling Grid (Ctrl+1)"),
                        (
                            WorkspaceMode::Board,
                            Icon::KanbanBoard,
                            "Mission Control Board (Ctrl+2)",
                        ),
                        (
                            WorkspaceMode::Thread,
                            Icon::ThreadView,
                            "Structured Thread & Composer (Ctrl+3)",
                        ),
                    ] {
                        let active = active_mode == mode;
                        let pill_fill = if active {
                            p.bg_elevated
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let pill_stroke = if active {
                            Stroke::new(1.0, with_alpha(p.accent_primary, 140))
                        } else {
                            Stroke::NONE
                        };
                        let resp = egui::Frame::new()
                            .fill(pill_fill)
                            .stroke(pill_stroke)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(if narrow { 5 } else { 7 }, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = if narrow { 3.0 } else { 4.0 };
                                    let col = if active {
                                        p.accent_bright
                                    } else {
                                        p.fg_muted
                                    };
                                    ui_icon(ui, icon, if narrow { 11.5 } else { 12.5 }, col);
                                    ui.label(
                                        RichText::new(mode.label())
                                            .color(if active {
                                                p.fg_primary
                                            } else {
                                                p.fg_secondary
                                            })
                                            .size(if narrow { 11.5 } else { 12.0 })
                                            .strong(),
                                    );
                                });
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_text(tip);
                        if pill_activated(ui, &resp, 6) {
                            action = HeaderAction::SetMode(mode);
                        }
                    }
                });
            child_rects.push(mode_frame.response.rect);

            // Apple Spotlight Omni-Bar Trigger
            let spot = egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(if narrow { 6 } else { 8 }, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui_icon(ui, Icon::Search, 12.0, p.fg_muted);
                        if !narrow {
                            ui.label(RichText::new("Search...").color(p.fg_muted).size(11.5));
                        }
                        if wide {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Ctrl+K")
                                    .color(p.fg_dim)
                                    .monospace()
                                    .size(10.5),
                            );
                        }
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_text("Open Command Palette (Ctrl+K)");
            child_rects.push(spot.rect);
            if pill_activated(ui, &spot, 7) {
                action = HeaderAction::OpenCommandPalette;
            }

            // Herdr Live Fleet Telemetry Pills (all three rendered independently & clickable!)
            if fleet.needs_you_count > 0 {
                ui.push_id("fleet_pill_needs_you", |ui| {
                    let lbl = if narrow {
                        format!("{}!", fleet.needs_you_count)
                    } else {
                        format!("{} Needs", fleet.needs_you_count)
                    };
                    let urgent_resp = egui::Frame::new()
                        .fill(with_alpha(p.status_needs_you, 32))
                        .stroke(Stroke::new(1.2, p.status_needs_you))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 5 } else { 7 }, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui_status_orb(ui, AgentActivityState::NeedsYou);
                                ui.label(
                                    RichText::new(lbl)
                                        .color(p.status_needs_you)
                                        .size(11.0)
                                        .strong(),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(format!(
                            "{} Needs You — click or press Alt+U to jump",
                            fleet.needs_you_count
                        ));
                    child_rects.push(urgent_resp.rect);
                    if pill_activated(ui, &urgent_resp, 7) {
                        if let Some((ref ws_id, ref pane_id)) = fleet.first_urgent {
                            action = HeaderAction::JumpToPane {
                                ws_id: ws_id.clone(),
                                pane_id: pane_id.clone(),
                            };
                        }
                    }
                });
            }

            if fleet.working_count > 0 {
                ui.push_id("fleet_pill_working", |ui| {
                    let lbl = if narrow {
                        format!("{}W", fleet.working_count)
                    } else if !wide {
                        format!("{} Work", fleet.working_count)
                    } else {
                        format!("{} Working", fleet.working_count)
                    };
                    let work_resp = egui::Frame::new()
                        .fill(with_alpha(p.status_working, 22))
                        .stroke(Stroke::new(1.0, with_alpha(p.status_working, 95)))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 5 } else { 7 }, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui_status_orb(ui, AgentActivityState::Working);
                                ui.label(
                                    RichText::new(lbl)
                                        .color(p.status_working)
                                        .size(11.0),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(format!(
                            "{} Working — click to jump to active agent",
                            fleet.working_count
                        ));
                    child_rects.push(work_resp.rect);
                    if pill_activated(ui, &work_resp, 7) {
                        if let Some((ref ws_id, ref pane_id)) = fleet.first_working {
                            action = HeaderAction::JumpToPane {
                                ws_id: ws_id.clone(),
                                pane_id: pane_id.clone(),
                            };
                        }
                    }
                });
            }

            if fleet.done_count > 0 {
                ui.push_id("fleet_pill_done", |ui| {
                    let lbl = if narrow {
                        format!("{}D", fleet.done_count)
                    } else {
                        format!("{} Done", fleet.done_count)
                    };
                    let done_resp = egui::Frame::new()
                        .fill(with_alpha(p.status_done, 20))
                        .stroke(Stroke::new(1.0, with_alpha(p.status_done, 90)))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 5 } else { 7 }, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui_status_orb(ui, AgentActivityState::Done);
                                ui.label(
                                    RichText::new(lbl)
                                        .color(p.status_done)
                                        .size(11.0),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(format!(
                            "{} Done — click to jump to completed agent",
                            fleet.done_count
                        ));
                    child_rects.push(done_resp.rect);
                    if pill_activated(ui, &done_resp, 7) {
                        if let Some((ref ws_id, ref pane_id)) = fleet.first_done {
                            action = HeaderAction::JumpToPane {
                                ws_id: ws_id.clone(),
                                pane_id: pane_id.clone(),
                            };
                        }
                    }
                });
            }

            if fleet.collision_count > 0 {
                ui.push_id("fleet_pill_collisions", |ui| {
                    let coll_lbl = if wide {
                        format!("⚠ {} Conflicts", fleet.collision_count)
                    } else {
                        format!("⚠ {}", fleet.collision_count)
                    };
                    let coll_resp = egui::Frame::new()
                        .fill(with_alpha(p.status_error, 26))
                        .stroke(Stroke::new(1.1, p.status_error))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 5 } else { 7 }, 3))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(coll_lbl)
                                    .color(p.status_error)
                                    .size(11.0)
                                    .strong(),
                            );
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(format!(
                            "{} file collision(s) across active worktrees — click to inspect",
                            fleet.collision_count
                        ));
                    child_rects.push(coll_resp.rect);
                    if pill_activated(ui, &coll_resp, 7) {
                        action = HeaderAction::ShowCollisions;
                    }
                });
            }

            // Right-Side System & Studio Controls + Custom Window Chrome
            ui.push_id("header_right_controls", |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = if narrow { 2.0 } else { 3.5 };

                if hdr_icon_btn(
                    ui,
                    Icon::Close,
                    12.0,
                    icon_pad,
                    p.fg_muted,
                    "Close Aqro",
                    &mut child_rects,
                ) {
                    action = HeaderAction::WindowClose;
                }
                if hdr_icon_btn(
                    ui,
                    if is_maximized {
                        Icon::Restore
                    } else {
                        Icon::Maximize
                    },
                    12.0,
                    icon_pad,
                    p.fg_muted,
                    "Maximize / Restore Window",
                    &mut child_rects,
                ) {
                    action = HeaderAction::WindowToggleMaximize;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Minimize,
                    12.0,
                    icon_pad,
                    p.fg_muted,
                    "Minimize Window",
                    &mut child_rects,
                ) {
                    action = HeaderAction::WindowMinimize;
                }

                ui.separator();

                if hdr_icon_btn(
                    ui,
                    Icon::Help,
                    13.0,
                    icon_pad,
                    p.fg_muted,
                    "Keyboard Shortcuts (Ctrl+/)",
                    &mut child_rects,
                ) {
                    action = HeaderAction::OpenShortcuts;
                }
                let theme_icon = match current_theme {
                    ThemePreset::AqroDaylight => Icon::Sun,
                    ThemePreset::HighContrastDark => Icon::Contrast,
                    _ => Icon::Palette,
                };
                if hdr_icon_btn(
                    ui,
                    theme_icon,
                    13.5,
                    icon_pad,
                    p.accent_primary,
                    &format!("Switch Studio Theme • Alt+T ({})", current_theme.label()),
                    &mut child_rects,
                ) {
                    action = HeaderAction::CycleTheme;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Shield,
                    13.5,
                    icon_pad,
                    p.fg_secondary,
                    "Security & Command Audit Log • Alt+A",
                    &mut child_rects,
                ) {
                    action = HeaderAction::ToggleAuditLog;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Users,
                    13.5,
                    icon_pad,
                    if is_profiles_open {
                        p.accent_primary
                    } else {
                        p.fg_secondary
                    },
                    &format!("Isolated Account Profiles ({profiles_count}) • Alt+P"),
                    &mut child_rects,
                ) {
                    action = HeaderAction::ToggleProfiles;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Sparkles,
                    13.5,
                    icon_pad,
                    if is_skills_open {
                        p.status_working
                    } else {
                        p.fg_secondary
                    },
                    &format!("Skill Library & Hub ({skills_count}) • Alt+S"),
                    &mut child_rects,
                ) {
                    action = HeaderAction::ToggleSkills;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Scratchpad,
                    13.5,
                    icon_pad,
                    if is_scratchpad_open {
                        p.accent_primary
                    } else {
                        p.fg_secondary
                    },
                    "Shared Scratchpad & Prompt Vault • Alt+C",
                    &mut child_rects,
                ) {
                    action = HeaderAction::ToggleScratchpad;
                }
                if hdr_icon_btn(
                    ui,
                    Icon::Broadcast,
                    13.5,
                    icon_pad,
                    p.fg_secondary,
                    "Multi-Cast Broadcast Command • Ctrl+Shift+B",
                    &mut child_rects,
                ) {
                    action = HeaderAction::OpenBroadcast;
                }

                if active_mode == WorkspaceMode::Code {
                    ui.push_id("header_code_layout_btns", |ui| {
                        if hdr_icon_btn(
                            ui,
                            Icon::Rotate,
                            13.0,
                            icon_pad,
                            p.fg_muted,
                            "Rotate Splits • Alt+R",
                            &mut child_rects,
                        ) {
                            action = HeaderAction::RotateLayout;
                        }
                        if hdr_icon_btn(
                            ui,
                            Icon::Equalize,
                            13.0,
                            icon_pad,
                            p.fg_muted,
                            "Equalize Splits • Alt+E",
                            &mut child_rects,
                        ) {
                            action = HeaderAction::EqualizeSplits;
                        }
                    });
                }

                // Git Branch & Changes Pill (bounded width with full tooltip)
                ui.push_id("header_git_pill", |ui| {
                    let max_branch_chars = if narrow {
                        7
                    } else if !wide {
                        9
                    } else {
                        10
                    };
                    let short_branch = truncate_chars(branch, max_branch_chars);
                    let git_txt = if branch == "no-git" {
                        "no-git".to_string()
                    } else if staged_cnt + unstaged_cnt > 0 && !narrow {
                        format!("{short_branch} +{staged_cnt} ~{unstaged_cnt}")
                    } else {
                        short_branch
                    };
                    let git_tip = if branch == "no-git" {
                        "No Git repository detected • Alt+G".to_string()
                    } else {
                        format!(
                            "Branch: {branch} (+{staged_cnt} staged, ~{unstaged_cnt} unstaged)\nGit Source Control & Worktrees • Alt+G"
                        )
                    };
                    let git_pill = egui::Frame::new()
                        .fill(if is_git_open {
                            with_alpha(p.accent_primary, 28)
                        } else {
                            p.bg_card
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if is_git_open {
                                p.accent_primary
                            } else {
                                border_subtle()
                            },
                        ))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 6 } else { 8 }, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui_icon(ui, Icon::GitBranch, 12.0, p.accent_primary);
                                ui.label(
                                    RichText::new(git_txt)
                                        .color(if staged_cnt + unstaged_cnt > 0 {
                                            p.status_needs_you
                                        } else {
                                            p.fg_secondary
                                        })
                                        .monospace()
                                        .size(11.0),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text(git_tip);
                    child_rects.push(git_pill.rect);
                    if pill_activated(ui, &git_pill, 7) {
                        action = HeaderAction::ToggleGit;
                    }
                });

                // Primary "+ Session" CTA
                ui.push_id("header_new_session_cta", |ui| {
                    let cta = egui::Frame::new()
                        .fill(p.accent_primary)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(if narrow { 7 } else { 9 }, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui_icon(ui, Icon::Plus, 11.5, p.fg_on_accent);
                                if avail_w >= 930.0 {
                                    ui.label(
                                        RichText::new(if narrow { "New" } else { "Session" })
                                            .color(p.fg_on_accent)
                                            .strong()
                                            .size(12.0),
                                    );
                                }
                            });
                        })
                        .response
                        .interact(Sense::click())
                        .on_hover_text("Launch New Agent Session • Alt+N");
                    child_rects.push(cta.rect);
                    if pill_activated(ui, &cta, 7) {
                        action = HeaderAction::OpenLauncher;
                    }
                });
                });
            });
        });
    });

    // Only trigger frameless window drag/maximize when press & hover are on empty titlebar background
    let ptr_on_child = ui
        .input(|i| i.pointer.press_origin().or(i.pointer.latest_pos()))
        .is_some_and(|pos| child_rects.iter().any(|r| r.contains(pos)))
        || ui.ctx().memory(|m| m.any_popup_open());

    if matches!(action, HeaderAction::None) && !ptr_on_child {
        if bg_drag.double_clicked() {
            action = HeaderAction::WindowToggleMaximize;
        } else if bg_drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    action
}

pub enum WorkspaceBarAction {
    None,
    Switch(String),
    New,
    Delete(String),
    StartRename(String, String),
    CommitRename(String, String),
    CancelRename,
    WakeAllDormant,
}

pub fn render_workspace_bar(
    ui: &mut Ui,
    workspaces: &[Workspace],
    active_ws_id: &str,
    terminal_visible: bool,
    pty_mgr: &PtyManager,
    renaming_ws: &mut Option<(String, String)>,
) -> WorkspaceBarAction {
    let mut bar_action = WorkspaceBarAction::None;
    let mut rename_action: Option<WorkspaceBarAction> = None;
    let p = palette();
    let dormant_count: usize = workspaces
        .iter()
        .flat_map(|ws| ws.panes.values())
        .filter(|pn| matches!(pn.lifecycle, PaneLifecycle::Dormant { .. }))
        .count();

    egui::Frame::new()
        .fill(p.bg_base)
        .inner_margin(Margin::symmetric(12, 4))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let wake_reserve = if dormant_count > 0 { 112.0 } else { 0.0 };
                let scroll_max_w = (ui.available_width() - 32.0 - wake_reserve).max(60.0);

                egui::ScrollArea::horizontal()
                    .id_salt("aqro_workspace_tabs_scroll")
                    .max_width(scroll_max_w)
                    .auto_shrink([true, true])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            for (idx, ws) in workspaces.iter().enumerate() {
                                let is_active = ws.id == active_ws_id;

                                if let Some((ren_id, buf)) = renaming_ws.as_mut() {
                                    if ren_id == &ws.id {
                                        ui.push_id(("ws_tab_rename", &ws.id), |ui| {
                                            let esc_pressed = ui.input_mut(|i| {
                                                i.consume_key(Modifiers::NONE, Key::Escape)
                                            });
                                            let enter_pressed =
                                                ui.input(|i| i.key_pressed(Key::Enter));
                                            let resp = ui.add(
                                                egui::TextEdit::singleline(buf)
                                                    .desired_width(135.0),
                                            );
                                            if enter_pressed {
                                                ui.input_mut(|i| {
                                                    i.consume_key(Modifiers::NONE, Key::Enter)
                                                });
                                            }
                                            if !esc_pressed
                                                && !enter_pressed
                                                && !resp.lost_focus()
                                            {
                                                resp.request_focus();
                                            }
                                            // Check Escape FIRST so Escape cancels instead of committing via lost_focus()!
                                            if esc_pressed {
                                                rename_action =
                                                    Some(WorkspaceBarAction::CancelRename);
                                            } else if enter_pressed || resp.lost_focus() {
                                                rename_action =
                                                    Some(WorkspaceBarAction::CommitRename(
                                                        ws.id.clone(),
                                                        buf.clone(),
                                                    ));
                                            }
                                        });
                                        continue;
                                    }
                                }

                                ui.push_id(("ws_tab", &ws.id), |ui| {

                                // Roll up highest-priority telemetry state inside this workspace tab
                                let mut tab_state = AgentActivityState::Idle;
                                for pane in ws.panes.values() {
                                    if let Some(sess) = pty_mgr.get(&pane.session_id) {
                                        let is_foc = terminal_visible
                                            && is_active
                                            && ws.active_pane_id.as_deref() == Some(&pane.id);
                                        let st = sess.activity_state(is_foc);
                                        match st {
                                            AgentActivityState::NeedsYou => {
                                                tab_state = AgentActivityState::NeedsYou;
                                                break;
                                            }
                                            AgentActivityState::Working
                                                if tab_state != AgentActivityState::NeedsYou =>
                                            {
                                                tab_state = AgentActivityState::Working;
                                            }
                                            AgentActivityState::Done
                                                if matches!(tab_state, AgentActivityState::Idle) =>
                                            {
                                                tab_state = AgentActivityState::Done;
                                            }
                                            _ => {}
                                        }
                                    }
                                }

                                let tab_fill = if is_active { p.bg_card } else { p.bg_surface };
                                let tab_stroke = if is_active {
                                    Stroke::new(1.0, with_alpha(p.accent_primary, 165))
                                } else {
                                    Stroke::new(1.0, border_subtle())
                                };

                                let tip = if idx < 9 {
                                    format!(
                                        "Switch to {} (Alt+{}) • Double-click to rename",
                                        ws.name,
                                        idx + 1
                                    )
                                } else {
                                    format!("Switch to {} • Double-click to rename", ws.name)
                                };

                                egui::Frame::new()
                                    .fill(tab_fill)
                                    .stroke(tab_stroke)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            // Whole [orb + title + count] body is clickable; × stays sibling so it never occludes!
                                            let body_resp = egui::Frame::NONE
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 5.0;
                                                        if !ws.panes.is_empty() {
                                                            ui_status_orb(ui, tab_state);
                                                        }
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&ws.name)
                                                                    .color(if is_active {
                                                                        p.fg_primary
                                                                    } else {
                                                                        p.fg_secondary
                                                                    })
                                                                    .size(11.5)
                                                                    .strong(),
                                                            )
                                                            .selectable(false),
                                                        );
                                                        if !ws.panes.is_empty() {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(format!(
                                                                        "{}",
                                                                        ws.panes.len()
                                                                    ))
                                                                    .color(p.fg_dim)
                                                                    .monospace()
                                                                    .size(10.0),
                                                                )
                                                                .selectable(false),
                                                            );
                                                        }
                                                    });
                                                })
                                                .response
                                                .interact(Sense::click())
                                                .on_hover_text(tip);

                                            let tab_key = body_resp.has_focus()
                                                && !ui.ctx().memory(|m| m.any_popup_open())
                                                && ui.input_mut(|i| {
                                                    i.consume_key(Modifiers::NONE, Key::Enter)
                                                        || i.consume_key(Modifiers::NONE, Key::Space)
                                                });
                                            paint_focus_ring(ui, body_resp.rect, 5, &body_resp);
                                            if body_resp.hovered() {
                                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            if matches!(bar_action, WorkspaceBarAction::None) {
                                                if body_resp.double_clicked() {
                                                    bar_action = WorkspaceBarAction::StartRename(
                                                        ws.id.clone(),
                                                        ws.name.clone(),
                                                    );
                                                } else if body_resp.clicked() || tab_key {
                                                    bar_action =
                                                        WorkspaceBarAction::Switch(ws.id.clone());
                                                }
                                            }

                                            if workspaces.len() > 1
                                                && ui
                                                    .small_button(
                                                        RichText::new("×").color(p.fg_muted),
                                                    )
                                                    .on_hover_text("Close tab & terminate sessions")
                                                    .clicked()
                                                && matches!(bar_action, WorkspaceBarAction::None)
                                            {
                                                bar_action =
                                                    WorkspaceBarAction::Delete(ws.id.clone());
                                            }
                                        });
                                    });
                                });
                            }
                        });
                    });

                // Pinned outside ScrollArea so "+ New Workspace Tab" and "▶ Wake All" never scroll out of reach
                ui.push_id("ws_bar_new_tab", |ui| {
                    if icon_button_with_pad(
                        ui,
                        Icon::Plus,
                        11.5,
                        5.0,
                        p.accent_primary,
                        "New Workspace Tab",
                    ) && matches!(bar_action, WorkspaceBarAction::None)
                    {
                        bar_action = WorkspaceBarAction::New;
                    }
                });

                if dormant_count > 0 {
                    ui.push_id("ws_bar_wake_all", |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("▶ Wake All ({dormant_count})"))
                                        .color(p.fg_on_accent)
                                        .size(11.0)
                                        .strong(),
                                )
                                .fill(p.accent_primary)
                                .small(),
                            )
                            .on_hover_text("Wake all dormant restored sessions")
                            .clicked()
                            && matches!(bar_action, WorkspaceBarAction::None)
                        {
                            bar_action = WorkspaceBarAction::WakeAllDormant;
                        }
                    });
                }
            });
        });

    rename_action.unwrap_or(bar_action)
}

/// Renders 4px perimeter resize handles while keeping top-right window control buttons unobstructed
pub fn handle_frameless_resize_edges(ctx: &Context, is_maximized: bool) {
    if is_maximized {
        return;
    }
    let screen = ctx.screen_rect();
    if screen.width() < 80.0 || screen.height() < 60.0 {
        return;
    }
    let m = 4.0;
    let top_right_guard = (screen.right() - 108.0).max(screen.left() + m);
    let header_guard_y = (screen.top() + 38.0).min(screen.bottom() - m);
    use egui::ResizeDirection as RD;

    let zones: &[(Rect, RD, CursorIcon)] = &[
        (
            Rect::from_min_max(screen.min, Pos2::new(screen.left() + m, screen.top() + m)),
            RD::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            // 4x4 outer corner stays >=3px clear of the top-right Close button
            Rect::from_min_max(
                Pos2::new(screen.right() - m, screen.top()),
                Pos2::new(screen.right(), screen.top() + m),
            ),
            RD::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_max(
                Pos2::new(screen.left(), screen.bottom() - m),
                Pos2::new(screen.left() + m, screen.bottom()),
            ),
            RD::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_max(Pos2::new(screen.right() - m, screen.bottom() - m), screen.max),
            RD::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            Rect::from_min_max(
                Pos2::new(screen.left() + m, screen.top()),
                Pos2::new(top_right_guard, screen.top() + m),
            ),
            RD::North,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                Pos2::new(screen.left() + m, screen.bottom() - m),
                Pos2::new(screen.right() - m, screen.bottom()),
            ),
            RD::South,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                Pos2::new(screen.left(), screen.top() + m),
                Pos2::new(screen.left() + m, screen.bottom() - m),
            ),
            RD::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_max(
                Pos2::new(screen.right() - m, header_guard_y),
                Pos2::new(screen.right(), screen.bottom() - m),
            ),
            RD::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];

    egui::Area::new(egui::Id::new("frameless_resize_perimeter"))
        .fixed_pos(Pos2::ZERO)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            for (idx, &(zr, dir, cursor)) in zones.iter().enumerate() {
                let r = ui.interact(zr, ui.id().with(("edge_rz", idx)), Sense::drag());
                if r.hovered() {
                    ctx.set_cursor_icon(cursor);
                }
                if r.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
                }
            }
        });
}
