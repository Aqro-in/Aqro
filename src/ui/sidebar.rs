use egui::{
    CornerRadius, CursorIcon, Key, Margin, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Ui,
    Vec2,
};

use crate::managers::projects::normalize_key;
use crate::managers::pty::PtyManager;
use crate::theme::{border_subtle, paint_focus_ring, palette, with_alpha};
use crate::types::{
    AgentActivityState, AgentType, Project, SessionTelemetrySummary, Workspace,
};
use crate::ui::icons::{icon_button, ui_icon, ui_status_orb, Icon};

pub struct FleetAgentEntry {
    pub ws_id: String,
    pub ws_name: String,
    pub pane_id: String,
    pub agent: AgentType,
    pub custom_title: Option<String>,
    pub role_alias: Option<String>,
    pub color_idx: Option<u8>,
    pub profile_alias: Option<String>,
    pub worktree_branch: Option<String>,
    pub folder_name: String,
    pub state: AgentActivityState,
    pub is_focused: bool,
    pub telemetry: SessionTelemetrySummary,
    pub collision_count: usize,
}

fn entry_display_name(entry: &FleetAgentEntry) -> &str {
    entry
        .custom_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| entry.agent.display_name())
}

#[inline]
fn card_activated(ui: &mut Ui, resp: &egui::Response, radius: u8) -> bool {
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

fn format_duration_compact(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    }
}

fn format_fleet_telemetry(t: &SessionTelemetrySummary) -> String {
    let mut parts = Vec::new();
    if t.wall_elapsed_secs > 0 || t.turn_count > 0 {
        parts.push(format_duration_compact(t.wall_elapsed_secs));
        parts.push(format!("{}t", t.turn_count));
    }
    if let Some(cost) = t.estimated_cost_usd {
        parts.push(format!("${cost:.2}"));
    }
    parts.join(" · ")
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
            let sess = pty_mgr.get(&pane.session_id);
            let state = sess
                .as_ref()
                .map(|s| s.activity_state(is_focused))
                .unwrap_or(AgentActivityState::Idle);
            let telemetry = sess
                .as_ref()
                .map(|s| s.telemetry_summary())
                .unwrap_or_default();
            let folder_name = std::path::Path::new(&pane.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| pane.cwd.clone());

            entries.push(FleetAgentEntry {
                ws_id: ws.id.clone(),
                ws_name: ws.name.clone(),
                pane_id: pane.id.clone(),
                agent: pane.agent,
                custom_title: pane.custom_title.clone(),
                role_alias: pane.role_alias.clone(),
                color_idx: pane.color_idx,
                profile_alias: pane.profile_alias.clone(),
                worktree_branch: pane.worktree_branch.clone(),
                folder_name,
                state,
                is_focused: is_ws_active && ws.active_pane_id.as_deref() == Some(&pane.id),
                telemetry,
                collision_count: 0,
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

    // Gate expanded layout safely during the 0.16s collapse/expand spring animation
    if collapsed || ui.available_width() < 185.0 {
        egui::Frame::new()
            .fill(p.bg_surface)
            .inner_margin(Margin::symmetric(6, 8))
            .stroke(Stroke::new(1.0, border_subtle()))
            .show(ui, |ui| {
                let outer = ui.available_rect_before_wrap();
                ui.set_clip_rect(ui.clip_rect().intersect(outer));
                let _ = ui.allocate_rect(outer, Sense::hover());

                let top_h = 34.0_f32.min(outer.height());
                let bot_h = 66.0_f32.min((outer.height() - top_h).max(0.0));
                let mid_top = outer.top() + top_h;
                let mid_bot = (outer.bottom() - bot_h).max(mid_top);

                let top_rect = Rect::from_min_max(outer.min, Pos2::new(outer.right(), mid_top));
                let rail_rect = Rect::from_min_max(
                    Pos2::new(outer.left(), mid_top + 2.0),
                    Pos2::new(outer.right(), (mid_bot - 2.0).max(mid_top + 2.0)),
                );
                let bot_rect = Rect::from_min_max(Pos2::new(outer.left(), mid_bot), outer.max);

                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(top_rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(top_rect));
                        if icon_button(
                            ui,
                            Icon::Layers,
                            14.0,
                            p.fg_secondary,
                            "Expand Sidebar (Ctrl+B)",
                        ) {
                            action = SidebarAction::ToggleCollapse;
                        }
                    },
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(outer.left() + 4.0, mid_top),
                        Pos2::new(outer.right() - 4.0, mid_top),
                    ],
                    Stroke::new(1.0, border_subtle()),
                );

                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(rail_rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(rail_rect));
                        egui::ScrollArea::vertical()
                            .id_salt("collapsed_fleet_and_spaces_rail")
                            .max_height(rail_rect.height().max(24.0))
                            .auto_shrink([false, false])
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
                                                entry_display_name(entry),
                                                entry.state.label(),
                                                entry.folder_name
                                            ));
                                        if card_activated(ui, &resp, 7) {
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

                                        let resp = ui
                                            .add(btn)
                                            .on_hover_text(format!("{}\n{}", proj.name, proj.path));
                                        paint_focus_ring(ui, resp.rect, 6, &resp);
                                        if resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if resp.clicked() {
                                            action = SidebarAction::SelectProject(proj.clone());
                                        }
                                    }
                                });
                            });
                    },
                );

                ui.painter().line_segment(
                    [
                        Pos2::new(outer.left() + 4.0, mid_bot),
                        Pos2::new(outer.right() - 4.0, mid_bot),
                    ],
                    Stroke::new(1.0, border_subtle()),
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(bot_rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(bot_rect));
                        ui.add_space(4.0);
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
                    },
                );
            });
        return action;
    }

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            let outer = ui.available_rect_before_wrap();
            ui.set_clip_rect(ui.clip_rect().intersect(outer));
            let _ = ui.allocate_rect(outer, Sense::hover());

            let total_h = outer.height().max(200.0);
            // Reserve exact bottom footer height so top-down sections can NEVER collide with or clip it
            let footer_h = 78.0_f32.min((total_h * 0.35).max(62.0));
            let body_h = (total_h - footer_h - 2.0).max(120.0);

            // Bound ACTIVE FLEET height to <= 38% of body so SPACES always keeps generous height (>= 140px)
            let natural_fleet_h = if fleet.is_empty() {
                74.0
            } else {
                38.0 + (fleet.len() as f32) * 68.0 + 4.0
            };
            let max_fleet_h = (body_h * 0.38).min((body_h - 140.0).max(70.0)).max(68.0);
            let fleet_h = natural_fleet_h.min(max_fleet_h);

            let y0 = outer.top();
            let y_sep = y0 + fleet_h;
            let y_footer = (outer.bottom() - footer_h).max(y_sep + 2.0);

            let fleet_rect = Rect::from_min_max(outer.min, Pos2::new(outer.right(), y_sep));
            let spaces_rect = Rect::from_min_max(
                Pos2::new(outer.left(), y_sep + 1.0),
                Pos2::new(outer.right(), y_footer),
            );
            let footer_rect = Rect::from_min_max(Pos2::new(outer.left(), y_footer), outer.max);

            // ── 1. HERDR LIVE AGENT FLEET ROSTER ──
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(fleet_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(fleet_rect));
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
                                let fleet_scroll_h = ui.available_height().max(32.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("herdr_active_fleet_scroll")
                                    .max_height(fleet_scroll_h)
                                    .auto_shrink([false, false])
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
                                                    Stroke::new(
                                                        1.0,
                                                        with_alpha(p.accent_primary, 155),
                                                    )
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
                                                        ui.spacing_mut().item_spacing.x = 5.0;
                                                        let left_w =
                                                            (ui.available_width() - 68.0).max(60.0);
                                                        ui.allocate_ui_with_layout(
                                                            Vec2::new(left_w, 16.0),
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.spacing_mut().item_spacing.x =
                                                                    5.0;
                                                                ui_status_orb(ui, entry.state);
                                                                if let Some(cidx) = entry.color_idx {
                                                                    let (pill_rect, _) = ui.allocate_exact_size(
                                                                        Vec2::new(4.0, 11.0),
                                                                        Sense::hover(),
                                                                    );
                                                                    ui.painter().rect_filled(
                                                                        pill_rect,
                                                                        CornerRadius::same(2),
                                                                        crate::theme::crew_color(cidx),
                                                                    );
                                                                }
                                                                let display_name = entry_display_name(entry);
                                                                let title = if let Some(ref al) =
                                                                    entry.profile_alias
                                                                {
                                                                    format!(
                                                                        "{display_name} · {al}"
                                                                    )
                                                                } else {
                                                                    display_name.to_string()
                                                                };
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(title)
                                                                            .color(p.fg_primary)
                                                                            .size(12.0)
                                                                            .strong(),
                                                                    )
                                                                    .truncate()
                                                                    .selectable(false),
                                                                );
                                                            },
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(
                                                                            entry.state.label(),
                                                                        )
                                                                        .color(entry.state.color())
                                                                        .monospace()
                                                                        .size(10.0)
                                                                        .strong(),
                                                                    )
                                                                    .selectable(false),
                                                                );
                                                            },
                                                        );
                                                    });

                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let wt_reserve =
                                                            if entry.worktree_branch.is_some() {
                                                                76.0
                                                            } else {
                                                                0.0
                                                            };
                                                        let sub_w = (ui.available_width()
                                                            - wt_reserve)
                                                            .max(40.0);
                                                        ui.allocate_ui_with_layout(
                                                            Vec2::new(sub_w, 15.0),
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                let handle_prefix = entry
                                                                    .role_alias
                                                                    .as_deref()
                                                                    .and_then(crate::crew::identity::normalize_handle_display)
                                                                    .map(|h| format!("{h} · "))
                                                                    .unwrap_or_default();
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(format!(
                                                                            "{handle_prefix}{} • {}",
                                                                            entry.ws_name,
                                                                            entry.folder_name
                                                                        ))
                                                                        .color(p.fg_muted)
                                                                        .size(10.5),
                                                                    )
                                                                    .truncate()
                                                                    .selectable(false),
                                                                );
                                                            },
                                                        );
                                                        if let Some(ref wt) = entry.worktree_branch
                                                        {
                                                            ui_icon(
                                                                ui,
                                                                Icon::Worktree,
                                                                10.0,
                                                                p.accent_secondary,
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(wt)
                                                                        .color(p.accent_secondary)
                                                                        .monospace()
                                                                        .size(9.5),
                                                                )
                                                                .truncate()
                                                                .selectable(false),
                                                            );
                                                        }
                                                    });

                                                    let tele_str =
                                                        format_fleet_telemetry(&entry.telemetry);
                                                    if !tele_str.is_empty()
                                                        || entry.collision_count > 0
                                                    {
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                            if !tele_str.is_empty() {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&tele_str)
                                                                            .color(p.fg_dim)
                                                                            .monospace()
                                                                            .size(9.5),
                                                                    )
                                                                    .truncate()
                                                                    .selectable(false),
                                                                );
                                                            }
                                                            if entry.collision_count > 0 {
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        egui::Frame::new()
                                                                            .fill(with_alpha(
                                                                                p.status_error,
                                                                                26,
                                                                            ))
                                                                            .corner_radius(
                                                                                CornerRadius::same(4),
                                                                            )
                                                                            .inner_margin(
                                                                                Margin::symmetric(
                                                                                    4, 1,
                                                                                ),
                                                                            )
                                                                            .show(ui, |ui| {
                                                                                ui.label(
                                                                                    RichText::new(format!(
                                                                                        "⚠ {}",
                                                                                        entry.collision_count
                                                                                    ))
                                                                                    .color(p.status_error)
                                                                                    .monospace()
                                                                                    .size(9.0)
                                                                                    .strong(),
                                                                                );
                                                                            });
                                                                    },
                                                                );
                                                            }
                                                        });
                                                    }
                                                })
                                                .response
                                                .interact(Sense::click())
                                                .on_hover_text(format!(
                                                    "{} ({}) • {} • {}",
                                                    entry.agent.display_name(),
                                                    entry.state.label(),
                                                    entry.ws_name,
                                                    entry.folder_name
                                                ));

                                            if card_activated(ui, &resp, 8) {
                                                action = SidebarAction::JumpToAgent {
                                                    ws_id: entry.ws_id.clone(),
                                                    pane_id: entry.pane_id.clone(),
                                                };
                                            }
                                        }
                                    });
                            }
                        });
                },
            );

            ui.painter().line_segment(
                [
                    Pos2::new(outer.left(), y_sep),
                    Pos2::new(outer.right(), y_sep),
                ],
                Stroke::new(1.0, border_subtle()),
            );

            // ── 2. SPACES (REPOSITORIES) ──
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(spaces_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(spaces_rect));
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(12, 8))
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
                            let spaces_scroll_h = ui.available_height().max(40.0);
                            egui::ScrollArea::vertical()
                                .id_salt("aqro_spaces_list_scroll")
                                .max_height(spaces_scroll_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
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
                                                    let action_reserve = if projects.len() > 1 {
                                                        46.0
                                                    } else {
                                                        24.0
                                                    };
                                                    let name_w = (ui.available_width()
                                                        - action_reserve
                                                        - 4.0)
                                                        .max(28.0);
                                                    let row_resp = ui
                                                        .allocate_ui_with_layout(
                                                            Vec2::new(name_w, 20.0),
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                let r = egui::Frame::NONE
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
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    RichText::new(
                                                                                        &proj.name,
                                                                                    )
                                                                                    .color(
                                                                                        if is_active {
                                                                                            p.fg_primary
                                                                                        } else {
                                                                                            p.fg_secondary
                                                                                        },
                                                                                    )
                                                                                    .size(12.5)
                                                                                    .strong(),
                                                                                )
                                                                                .truncate()
                                                                                .selectable(false),
                                                                            );
                                                                        });
                                                                    })
                                                                    .response
                                                                    .interact(Sense::click())
                                                                    .on_hover_text(format!(
                                                                        "{}\n{}",
                                                                        proj.name, proj.path
                                                                    ));
                                                                if card_activated(ui, &r, 6) {
                                                                    action =
                                                                        SidebarAction::SelectProject(
                                                                            proj.clone(),
                                                                        );
                                                                }
                                                            },
                                                        )
                                                        .response;
                                                    let _ = row_resp;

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
                                                                action =
                                                                    SidebarAction::DeleteProject(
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
                },
            );

            // ── 3. PINNED BOTTOM SPACE CREATION FOOTER ──
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(footer_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(footer_rect));
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .inner_margin(Margin::symmetric(10, 8))
                        .stroke(Stroke::new(1.0, border_subtle()))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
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
                },
            );
        });

    action
}
