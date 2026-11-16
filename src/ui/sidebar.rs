use egui::{CornerRadius, CursorIcon, Margin, RichText, Sense, Stroke, Ui};

use crate::managers::projects::normalize_key;
use crate::managers::pty::PtyManager;
use crate::theme::{border_subtle, palette, with_alpha};
use crate::types::{AgentActivityState, AgentType, Project, Workspace};
use crate::ui::icons::{icon_button, ui_icon, ui_status_orb, Icon};

pub struct FleetAgentEntry {
    pub ws_id: String,
    pub ws_name: String,
    pub pane_id: String,
    pub agent: AgentType,
    pub profile_alias: Option<String>,
    pub worktree_branch: Option<String>,
    pub folder_name: String,
    pub state: AgentActivityState,
    pub is_focused: bool,
}

pub enum SidebarAction {
    None,
    ToggleCollapse,
    JumpToAgent { ws_id: String, pane_id: String },
    SelectProject(Project),
    OpenNewProject,
    OpenFolder,
    RevealInExplorer(String),
    DeleteProject(String),
}

pub fn collect_fleet_entries(
    workspaces: &[Workspace],
    active_ws_id: &str,
    terminal_visible: bool,
    pty_mgr: &PtyManager,
) -> Vec<FleetAgentEntry> {
    let mut entries = Vec::new();
    for ws in workspaces {
        let is_ws_active = ws.id == active_ws_id;
        let mut panes: Vec<_> = ws.panes.values().collect();
        panes.sort_by(|a, b| a.id.cmp(&b.id));
        for pane in panes {
            let is_focused =
                terminal_visible && is_ws_active && ws.active_pane_id.as_deref() == Some(&pane.id);
            let state = pty_mgr
                .get(&pane.session_id)
                .map(|s| s.activity_state(is_focused))
                .unwrap_or(AgentActivityState::Idle);
            let folder_name = std::path::Path::new(&pane.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| pane.cwd.clone());

            entries.push(FleetAgentEntry {
                ws_id: ws.id.clone(),
                ws_name: ws.name.clone(),
                pane_id: pane.id.clone(),
                agent: pane.agent,
                profile_alias: pane.profile_alias.clone(),
                worktree_branch: pane.worktree_branch.clone(),
                folder_name,
                state,
                is_focused: is_ws_active && ws.active_pane_id.as_deref() == Some(&pane.id),
            });
        }
    }
    entries
}

pub fn render_project_sidebar(
    ui: &mut Ui,
    projects: &[Project],
    fleet: &[FleetAgentEntry],
    active_cwd: &str,
    collapsed: bool,
    filter_query: &mut String,
) -> SidebarAction {
    let mut action = SidebarAction::None;
    let p = palette();
    let active_norm = normalize_key(active_cwd);

    if collapsed {
        egui::Frame::new()
            .fill(p.bg_surface)
            .inner_margin(Margin::symmetric(6, 8))
            .stroke(Stroke::new(1.0, border_subtle()))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    if icon_button(
                        ui,
                        Icon::Layers,
                        14.0,
                        p.fg_secondary,
                        "Expand Sidebar (Ctrl+B)",
                    ) {
                        action = SidebarAction::ToggleCollapse;
                    }
                    ui.separator();

                    let rail_h = (ui.available_height() - 78.0).max(90.0);
                    egui::ScrollArea::vertical()
                        .id_salt("collapsed_fleet_and_spaces_rail")
                        .max_height(rail_h)
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                for entry in fleet {
                                    let resp = egui::Frame::new()
                                        .fill(if entry.is_focused {
                                            with_alpha(p.accent_primary, 32)
                                        } else {
                                            p.bg_card
                                        })
                                        .stroke(Stroke::new(
                                            1.0,
                                            if entry.state == AgentActivityState::NeedsYou {
                                                p.status_needs_you
                                            } else if entry.is_focused {
                                                p.accent_primary
                                            } else {
                                                border_subtle()
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui_status_orb(ui, entry.state);
                                        })
                                        .response
                                        .interact(Sense::click())
                                        .on_hover_text(format!(
                                            "{} — {} ({})",
                                            entry.agent.display_name(),
                                            entry.state.label(),
                                            entry.folder_name
                                        ));
                                    if resp.clicked() {
                                        action = SidebarAction::JumpToAgent {
                                            ws_id: entry.ws_id.clone(),
                                            pane_id: entry.pane_id.clone(),
                                        };
                                    }
                                }

                                if !fleet.is_empty() {
                                    ui.separator();
                                }

                                for proj in projects {
                                    let is_active = normalize_key(&proj.path) == active_norm;
                                    let ch = proj
                                        .name
                                        .chars()
                                        .next()
                                        .unwrap_or('S')
                                        .to_ascii_uppercase();
                                    let btn = egui::Button::new(
                                        RichText::new(ch.to_string())
                                            .color(if is_active {
                                                p.accent_primary
                                            } else {
                                                p.fg_secondary
                                            })
                                            .monospace()
                                            .strong(),
                                    )
                                    .min_size(egui::vec2(32.0, 32.0))
                                    .fill(if is_active {
                                        with_alpha(p.accent_primary, 32)
                                    } else {
                                        p.bg_card
                                    });

                                    if ui
                                        .add(btn)
                                        .on_hover_text(format!("{}\n{}", proj.name, proj.path))
                                        .clicked()
                                    {
                                        action = SidebarAction::SelectProject(proj.clone());
                                    }
                                }
                            });
                        });

                    ui.separator();
                    if icon_button(
                        ui,
                        Icon::FolderPlus,
                        14.0,
                        p.accent_primary,
                        "New Project (Alt+O)",
                    ) {
                        action = SidebarAction::OpenNewProject;
                    }
                    if icon_button(ui, Icon::Folder, 14.0, p.fg_muted, "Open Folder (Ctrl+O)") {
                        action = SidebarAction::OpenFolder;
                    }
                });
            });
        return action;
    }

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            let total_h = (ui.available_height() - 74.0).max(160.0);
            // Bounded Fleet ScrollArea so 20+ active agents never push SPACES off-screen!
            let fleet_max_h = (total_h * 0.45).clamp(96.0, 320.0);

            ui.vertical(|ui| {
                // ── 1. HERDR LIVE AGENT FLEET ROSTER ──
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("ACTIVE FLEET ({})", fleet.len()))
                                    .color(p.fg_muted)
                                    .monospace()
                                    .strong()
                                    .size(10.5),
                            );
                        });

                        ui.add_space(4.0);
                        if fleet.is_empty() {
                            egui::Frame::new()
                                .fill(p.bg_base)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("No active agents running.")
                                            .color(p.fg_muted)
                                            .size(11.5),
                                    );
                                });
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("herdr_active_fleet_scroll")
                                .max_height(fleet_max_h)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for entry in fleet {
                                        let card_fill = if entry.is_focused {
                                            p.bg_card
                                        } else {
                                            p.bg_base
                                        };
                                        let card_stroke =
                                            if entry.state == AgentActivityState::NeedsYou {
                                                Stroke::new(1.2, p.status_needs_you)
                                            } else if entry.is_focused {
                                                Stroke::new(1.0, with_alpha(p.accent_primary, 155))
                                            } else {
                                                Stroke::new(1.0, border_subtle())
                                            };

                                        let resp = egui::Frame::new()
                                            .fill(card_fill)
                                            .stroke(card_stroke)
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::symmetric(9, 6))
                                            .outer_margin(Margin::symmetric(0, 2))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ui_status_orb(ui, entry.state);
                                                    ui.label(
                                                        RichText::new(entry.agent.display_name())
                                                            .color(p.fg_primary)
                                                            .size(12.0)
                                                            .strong(),
                                                    );
                                                    if let Some(ref al) = entry.profile_alias {
                                                        ui.label(
                                                            RichText::new(format!("· {al}"))
                                                                .color(p.fg_dim)
                                                                .size(10.5),
                                                        );
                                                    }
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(entry.state.label())
                                                                    .color(entry.state.color())
                                                                    .monospace()
                                                                    .size(10.0)
                                                                    .strong(),
                                                            );
                                                        },
                                                    );
                                                });

                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} • {}",
                                                            entry.ws_name, entry.folder_name
                                                        ))
                                                        .color(p.fg_muted)
                                                        .size(10.5),
                                                    );
                                                    if let Some(ref wt) = entry.worktree_branch {
                                                        ui_icon(
                                                            ui,
                                                            Icon::Worktree,
                                                            10.0,
                                                            p.accent_secondary,
                                                        );
                                                        ui.label(
                                                            RichText::new(wt)
                                                                .color(p.accent_secondary)
                                                                .monospace()
                                                                .size(9.5),
                                                        );
                                                    }
                                                });
                                            })
                                            .response
                                            .interact(Sense::click());

                                        if resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if resp.clicked() {
                                            action = SidebarAction::JumpToAgent {
                                                ws_id: entry.ws_id.clone(),
                                                pane_id: entry.pane_id.clone(),
                                            };
                                        }
                                    }
                                });
                        }
                    });

                ui.separator();

                // ── 2. SPACES (REPOSITORIES) ──
                let spaces_h = (ui.available_height() - 74.0).max(80.0);
                egui::ScrollArea::vertical()
                    .id_salt("aqro_spaces_list_scroll")
                    .max_height(spaces_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("SPACES ({})", projects.len()))
                                            .color(p.fg_muted)
                                            .monospace()
                                            .strong()
                                            .size(10.5),
                                    );
                                });

                                if projects.len() > 3 {
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::TextEdit::singleline(filter_query)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("Filter spaces..."),
                                    );
                                }

                                ui.add_space(4.0);
                                let q = filter_query.trim().to_lowercase();
                                for proj in projects {
                                    if !q.is_empty()
                                        && !proj.name.to_lowercase().contains(&q)
                                        && !proj.path.to_lowercase().contains(&q)
                                    {
                                        continue;
                                    }

                                    let is_active = normalize_key(&proj.path) == active_norm;
                                    let fill = if is_active {
                                        p.bg_card
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    };
                                    let stroke = if is_active {
                                        Stroke::new(1.0, with_alpha(p.accent_primary, 130))
                                    } else {
                                        Stroke::NONE
                                    };

                                    egui::Frame::new()
                                        .fill(fill)
                                        .stroke(stroke)
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .outer_margin(Margin::symmetric(0, 1))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui_icon(
                                                    ui,
                                                    Icon::Folder,
                                                    13.0,
                                                    if is_active {
                                                        p.accent_primary
                                                    } else {
                                                        p.fg_muted
                                                    },
                                                );
                                                let r = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proj.name)
                                                            .color(if is_active {
                                                                p.fg_primary
                                                            } else {
                                                                p.fg_secondary
                                                            })
                                                            .size(12.5)
                                                            .strong(),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                );
                                                if r.hovered() {
                                                    ui.ctx()
                                                        .set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                if r.clicked() {
                                                    action =
                                                        SidebarAction::SelectProject(proj.clone());
                                                }

                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if projects.len() > 1
                                                            && ui
                                                                .small_button(
                                                                    RichText::new("×")
                                                                        .color(p.fg_muted),
                                                                )
                                                                .on_hover_text("Remove space")
                                                                .clicked()
                                                        {
                                                            action = SidebarAction::DeleteProject(
                                                                proj.id.clone(),
                                                            );
                                                        }
                                                        if icon_button(
                                                            ui,
                                                            Icon::External,
                                                            10.5,
                                                            p.fg_muted,
                                                            "Reveal in Explorer",
                                                        ) {
                                                            action =
                                                                SidebarAction::RevealInExplorer(
                                                                    proj.path.clone(),
                                                                );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                }
                            });
                    });

                // Bottom Space Creation Footer
                egui::Frame::new()
                    .fill(p.bg_card)
                    .inner_margin(Margin::symmetric(10, 8))
                    .stroke(Stroke::new(1.0, border_subtle()))
                    .show(ui, |ui| {
                        let new_btn = egui::Button::new(
                            RichText::new("+ New Space Wizard")
                                .color(p.accent_primary)
                                .size(12.0)
                                .strong(),
                        )
                        .min_size(egui::vec2(ui.available_width(), 26.0));
                        if ui.add(new_btn).clicked() {
                            action = SidebarAction::OpenNewProject;
                        }

                        let open_btn = egui::Button::new(
                            RichText::new("Open Existing Folder...")
                                .color(p.fg_secondary)
                                .size(11.5),
                        )
                        .fill(p.bg_base)
                        .min_size(egui::vec2(ui.available_width(), 24.0));
                        if ui.add(open_btn).clicked() {
                            action = SidebarAction::OpenFolder;
                        }
                    });
            });
        });

    action
}
