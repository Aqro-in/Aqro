use egui::{
    Context, CornerRadius, CursorIcon, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};

use crate::managers::pty::PtyManager;
use crate::theme::{border_subtle, draw_elevated_card, palette, with_alpha};
use crate::types::{AgentActivityState, GitStatus, ThemePreset, Workspace, WorkspaceMode};
use crate::ui::icons::{icon_button, paint_icon, ui_icon, ui_status_orb, Icon};

pub struct FleetSummary {
    pub working_count: usize,
    pub needs_you_count: usize,
    pub done_count: usize,
    pub first_urgent: Option<(String, String)>, // (ws_id, pane_id)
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
    EqualizeSplits,
    RotateLayout,
    OpenBroadcast,
    ToggleScratchpad,
    ToggleSkills,
    ToggleProfiles,
    CycleTheme,
    OpenShortcuts,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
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
    let compact = ui.available_width() < 1180.0;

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
        Vec2::new(ui.available_width(), 42.0),
    );
    // Register titlebar drag BEFORE child buttons so child widgets registered afterwards win hit-testing!
    let bg_drag = ui.interact(
        header_outer_rect,
        ui.id().with("frameless_titlebar_bg_drag"),
        Sense::click_and_drag(),
    );

    let bar_frame = egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::symmetric(10, 6))
        .stroke(Stroke::new(1.0, border_subtle()));

    bar_frame.show(ui, |ui| {
        ui.set_height(30.0);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = if compact { 4.0 } else { 6.0 };

            // Sidebar Toggle + Brand Emblem
            if icon_button(
                ui,
                Icon::Layers,
                14.0,
                p.fg_secondary,
                "Toggle Fleet & Spaces Sidebar (Ctrl+B)",
            ) {
                action = HeaderAction::ToggleSidebar;
            }

            let (logo_rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::hover());
            draw_elevated_card(
                ui.painter(),
                logo_rect,
                6,
                with_alpha(p.accent_primary, 28),
                Stroke::new(1.0, with_alpha(p.accent_primary, 115)),
                0,
            );
            paint_icon(ui.painter(), logo_rect.shrink(3.5), Icon::Logo, p.accent_primary);

            if !compact {
                ui.label(
                    RichText::new("Aqro")
                        .color(p.fg_primary)
                        .strong()
                        .size(14.0),
                );
            }

            // Space / Repository Selector Pill
            let display_folder = if folder_name.chars().count() > 18 {
                let s: String = folder_name.chars().take(16).collect();
                format!("{s}…")
            } else {
                folder_name
            };
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.menu_button(
                        RichText::new(format!("{display_folder} ▾"))
                            .color(p.fg_primary)
                            .size(12.0),
                        |ui| {
                            ui.set_min_width(230.0);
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
                            ui.separator();
                            ui.label(RichText::new(active_cwd).color(p.fg_muted).small());
                        },
                    );
                });

            // BridgeMind Operational Mode Segmented Control (Code | Board | Thread)
            egui::Frame::new()
                .fill(p.bg_base)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(3, 2))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (mode, icon, tip) in [
                        (WorkspaceMode::Code, Icon::CodeGrid, "Code Tiling Grid (Ctrl+1)"),
                        (WorkspaceMode::Board, Icon::KanbanBoard, "Mission Control Board (Ctrl+2)"),
                        (WorkspaceMode::Thread, Icon::ThreadView, "Structured Thread & Composer (Ctrl+3)"),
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
                            .inner_margin(Margin::symmetric(if compact { 7 } else { 9 }, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let col = if active { p.accent_primary } else { p.fg_muted };
                                    ui_icon(ui, icon, 12.5, col);
                                    ui.label(
                                        RichText::new(mode.label())
                                            .color(if active { p.fg_primary } else { p.fg_secondary })
                                            .size(12.0)
                                            .strong(),
                                    );
                                });
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_text(tip);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            action = HeaderAction::SetMode(mode);
                        }
                    }
                });

            // Apple Spotlight Omni-Bar Trigger
            let spot_label = if compact {
                "Search..."
            } else {
                "Search commands, agents..."
            };
            let spot = egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(9, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui_icon(ui, Icon::Search, 12.0, p.fg_muted);
                        ui.label(RichText::new(spot_label).color(p.fg_muted).size(11.5));
                        if !compact {
                            ui.add_space(6.0);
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
            if spot.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if spot.clicked() {
                action = HeaderAction::OpenCommandPalette;
            }

            // Herdr Live Fleet Telemetry Pills (Needs You / Working / Done)
            if fleet.needs_you_count > 0 {
                let urgent_resp = egui::Frame::new()
                    .fill(with_alpha(p.status_needs_you, 32))
                    .stroke(Stroke::new(1.2, p.status_needs_you))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui_status_orb(ui, AgentActivityState::NeedsYou);
                            ui.label(
                                RichText::new(format!("{} Needs You", fleet.needs_you_count))
                                    .color(p.status_needs_you)
                                    .size(11.5)
                                    .strong(),
                            );
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_text("Click or press Alt+U to jump to blocked agent");
                if urgent_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if urgent_resp.clicked() {
                    if let Some((ref ws_id, ref pane_id)) = fleet.first_urgent {
                        action = HeaderAction::JumpToPane {
                            ws_id: ws_id.clone(),
                            pane_id: pane_id.clone(),
                        };
                    }
                }
            } else if fleet.working_count > 0 {
                egui::Frame::new()
                    .fill(with_alpha(p.status_working, 22))
                    .stroke(Stroke::new(1.0, with_alpha(p.status_working, 95)))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui_status_orb(ui, AgentActivityState::Working);
                            ui.label(
                                RichText::new(format!("{} Working", fleet.working_count))
                                    .color(p.status_working)
                                    .size(11.5),
                            );
                        });
                    });
            }

            if fleet.done_count > 0 && !compact {
                egui::Frame::new()
                    .fill(with_alpha(p.status_done, 20))
                    .stroke(Stroke::new(1.0, with_alpha(p.status_done, 90)))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui_status_orb(ui, AgentActivityState::Done);
                            ui.label(
                                RichText::new(format!("{} Done", fleet.done_count))
                                    .color(p.status_done)
                                    .size(11.0),
                            );
                        });
                    });
            }

            // Right-Side System & Studio Controls + Custom Window Chrome
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = if compact { 2.0 } else { 4.0 };

                if icon_button(ui, Icon::Close, 12.0, p.fg_muted, "Close Aqro") {
                    action = HeaderAction::WindowClose;
                }
                if icon_button(
                    ui,
                    if is_maximized {
                        Icon::Restore
                    } else {
                        Icon::Maximize
                    },
                    12.0,
                    p.fg_muted,
                    "Maximize / Restore Window",
                ) {
                    action = HeaderAction::WindowToggleMaximize;
                }
                if icon_button(ui, Icon::Minimize, 12.0, p.fg_muted, "Minimize Window") {
                    action = HeaderAction::WindowMinimize;
                }

                ui.separator();

                if icon_button(ui, Icon::Help, 13.0, p.fg_muted, "Keyboard Shortcuts (Ctrl+/)") {
                    action = HeaderAction::OpenShortcuts;
                }
                if icon_button(
                    ui,
                    Icon::Palette,
                    13.5,
                    p.accent_primary,
                    &format!("Switch Studio Theme • Alt+T ({})", current_theme.label()),
                ) {
                    action = HeaderAction::CycleTheme;
                }
                if icon_button(
                    ui,
                    Icon::Users,
                    13.5,
                    if is_profiles_open {
                        p.accent_primary
                    } else {
                        p.fg_secondary
                    },
                    &format!("Isolated Account Profiles ({profiles_count}) • Alt+P"),
                ) {
                    action = HeaderAction::ToggleProfiles;
                }
                if icon_button(
                    ui,
                    Icon::Sparkles,
                    13.5,
                    if is_skills_open {
                        p.status_working
                    } else {
                        p.fg_secondary
                    },
                    &format!("Skill Library & Hub ({skills_count}) • Alt+S"),
                ) {
                    action = HeaderAction::ToggleSkills;
                }
                if icon_button(
                    ui,
                    Icon::Scratchpad,
                    13.5,
                    if is_scratchpad_open {
                        p.accent_primary
                    } else {
                        p.fg_secondary
                    },
                    "Shared Scratchpad & Prompt Vault • Alt+C",
                ) {
                    action = HeaderAction::ToggleScratchpad;
                }
                if icon_button(
                    ui,
                    Icon::Broadcast,
                    13.5,
                    p.fg_secondary,
                    "Multi-Cast Broadcast Command • Ctrl+Shift+B",
                ) {
                    action = HeaderAction::OpenBroadcast;
                }

                if active_mode == WorkspaceMode::Code && !compact {
                    if icon_button(ui, Icon::Rotate, 13.0, p.fg_muted, "Rotate Splits • Alt+R") {
                        action = HeaderAction::RotateLayout;
                    }
                    if icon_button(ui, Icon::Equalize, 13.0, p.fg_muted, "Equalize Splits • Alt+E") {
                        action = HeaderAction::EqualizeSplits;
                    }
                }

                // Git Branch & Changes Pill
                let git_txt = if branch == "no-git" {
                    "no-git".to_string()
                } else if staged_cnt + unstaged_cnt > 0 && !compact {
                    format!("{branch} +{staged_cnt} ~{unstaged_cnt}")
                } else {
                    branch.to_string()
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
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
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
                    .on_hover_text("Git Source Control & Worktrees • Alt+G");
                if git_pill.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if git_pill.clicked() {
                    action = HeaderAction::ToggleGit;
                }

                // Primary "+ Session" CTA
                let cta = egui::Frame::new()
                    .fill(p.accent_primary)
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui_icon(ui, Icon::Plus, 11.5, p.bg_base);
                            if !compact {
                                ui.label(
                                    RichText::new("Session")
                                        .color(p.bg_base)
                                        .strong()
                                        .size(12.0),
                                );
                            }
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_text("Launch New Agent Session • Alt+N");
                if cta.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if cta.clicked() {
                    action = HeaderAction::OpenLauncher;
                }
            });
        });
    });

    // Only trigger frameless window drag/maximize when no header button captured the click
    if matches!(action, HeaderAction::None) {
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
}

pub fn render_workspace_bar(
    ui: &mut Ui,
    workspaces: &[Workspace],
    active_ws_id: &str,
    pty_mgr: &PtyManager,
    renaming_ws: &mut Option<(String, String)>,
) -> WorkspaceBarAction {
    let mut action = WorkspaceBarAction::None;
    let p = palette();

    egui::Frame::new()
        .fill(p.bg_base)
        .inner_margin(Margin::symmetric(12, 4))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("aqro_workspace_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        for (idx, ws) in workspaces.iter().enumerate() {
                            let is_active = ws.id == active_ws_id;

                            if let Some((ren_id, buf)) = renaming_ws.as_mut() {
                                if ren_id == &ws.id {
                                    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(buf).desired_width(135.0),
                                    );
                                    if !esc_pressed && !enter_pressed && !resp.lost_focus() {
                                        resp.request_focus();
                                    }
                                    // Check Escape FIRST so Escape cancels instead of committing via lost_focus()!
                                    if esc_pressed {
                                        action = WorkspaceBarAction::CancelRename;
                                    } else if enter_pressed || resp.lost_focus() {
                                        action = WorkspaceBarAction::CommitRename(
                                            ws.id.clone(),
                                            buf.clone(),
                                        );
                                    }
                                    continue;
                                }
                            }

                            // Roll up highest-priority telemetry state inside this workspace tab
                            let mut tab_state = AgentActivityState::Idle;
                            for pane in ws.panes.values() {
                                if let Some(sess) = pty_mgr.get(&pane.session_id) {
                                    let is_foc =
                                        is_active && ws.active_pane_id.as_deref() == Some(&pane.id);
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

                            egui::Frame::new()
                                .fill(tab_fill)
                                .stroke(tab_stroke)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(9, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        if !ws.panes.is_empty() {
                                            ui_status_orb(ui, tab_state);
                                        }
                                        let resp = ui.add(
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
                                            .sense(Sense::click()),
                                        );
                                        if resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if resp.double_clicked() {
                                            action = WorkspaceBarAction::StartRename(
                                                ws.id.clone(),
                                                ws.name.clone(),
                                            );
                                        } else if resp.clicked() {
                                            action = WorkspaceBarAction::Switch(ws.id.clone());
                                        }
                                        resp.on_hover_text(format!(
                                            "Switch to {} (Alt+{}) • Double-click to rename",
                                            ws.name,
                                            idx + 1
                                        ));

                                        if !ws.panes.is_empty() {
                                            ui.label(
                                                RichText::new(format!("{}", ws.panes.len()))
                                                    .color(p.fg_dim)
                                                    .monospace()
                                                    .size(10.0),
                                            );
                                        }

                                        if workspaces.len() > 1
                                            && ui
                                                .small_button(RichText::new("×").color(p.fg_muted))
                                                .on_hover_text("Close tab & terminate sessions")
                                                .clicked()
                                        {
                                            action = WorkspaceBarAction::Delete(ws.id.clone());
                                        }
                                    });
                                });
                        }

                        if icon_button(ui, Icon::Plus, 11.5, p.accent_primary, "New Workspace Tab")
                        {
                            action = WorkspaceBarAction::New;
                        }
                    });
                });
        });

    action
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
