use egui::{CornerRadius, CursorIcon, Margin, RichText, Stroke, Ui};

use crate::managers::pty::PtyManager;
use crate::managers::tasks::TaskBoardManager;
use crate::theme::{border_muted, border_subtle, palette, with_alpha};
use crate::types::{AgentActivityState, AgentTask, AgentType, KanbanStatus, Workspace};
use crate::ui::icons::{ui_icon, ui_status_orb, Icon};

pub struct BoardUiState {
    pub creating: bool,
    pub editing_task_id: Option<String>,
    pub form_title: String,
    pub form_brief: String,
    pub form_agent: AgentType,
    pub form_worktree: bool,
}

impl Default for BoardUiState {
    fn default() -> Self {
        Self {
            creating: false,
            editing_task_id: None,
            form_title: String::new(),
            form_brief: String::new(),
            form_agent: AgentType::Agy,
            form_worktree: true,
        }
    }
}

pub enum BoardAction {
    None,
    DispatchTask(AgentTask),
    JumpToPane { ws_id: String, pane_id: String },
}

pub fn render_board_view(
    ui: &mut Ui,
    task_mgr: &mut TaskBoardManager,
    workspaces: &[Workspace],
    pty_mgr: &PtyManager,
    state: &mut BoardUiState,
) -> BoardAction {
    let mut action = BoardAction::None;
    let p = palette();

    egui::Frame::new()
        .fill(p.bg_base)
        .inner_margin(Margin::symmetric(20, 16))
        .show(ui, |ui| {
            let composer_open = state.creating || state.editing_task_id.is_some();

            // Board Header Bar
            ui.horizontal(|ui| {
                ui_icon(ui, Icon::KanbanBoard, 18.0, p.accent_primary);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Mission Control Board")
                            .color(p.fg_primary)
                            .size(16.5)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(
                            "Write structured briefs, isolate Git worktrees, and dispatch autonomous CLI teammates in one click.",
                        )
                        .color(p.fg_muted)
                        .size(12.0),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let new_btn = egui::Button::new(
                        RichText::new(if composer_open {
                            "Cancel"
                        } else {
                            "+ New Agent Brief"
                        })
                        .color(if composer_open {
                            p.fg_primary
                        } else {
                            p.bg_base
                        })
                        .strong(),
                    )
                    .fill(if composer_open {
                        p.bg_card
                    } else {
                        p.accent_primary
                    });
                    if ui.add(new_btn).clicked() {
                        if composer_open {
                            state.creating = false;
                            state.editing_task_id = None;
                        } else {
                            state.creating = true;
                            state.editing_task_id = None;
                            state.form_title.clear();
                            state.form_brief.clear();
                        }
                    }
                });
            });

            ui.add_space(12.0);

            // Task Brief Composer / Editor Card
            if composer_open {
                egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0, border_muted()))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(if state.editing_task_id.is_some() {
                                    "Edit Title"
                                } else {
                                    "Task Title"
                                })
                                .color(p.fg_secondary)
                                .size(12.0)
                                .strong(),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut state.form_title)
                                    .desired_width(320.0)
                                    .hint_text("e.g., Implement OAuth2 PKCE token refresh"),
                            );

                            ui.add_space(6.0);
                            ui.label(RichText::new("Teammate:").color(p.fg_secondary).size(12.0));
                            for ag in AgentType::ALL_AGENTS {
                                ui.selectable_value(&mut state.form_agent, ag, ag.short_badge());
                            }

                            ui.add_space(6.0);
                            ui.checkbox(
                                &mut state.form_worktree,
                                "Isolate in Git Worktree (branch aqro/*)",
                            );
                        });

                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut state.form_brief)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .hint_text(
                                    "Structured Brief: Define scope, acceptance criteria, files owned, and verification steps...",
                                ),
                        );

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let can_save = !state.form_title.trim().is_empty()
                                && !state.form_brief.trim().is_empty();

                            if let Some(ref edit_id) = state.editing_task_id.clone() {
                                let save_edit = egui::Button::new(
                                    RichText::new("💾 Save Task Changes")
                                        .color(p.bg_base)
                                        .strong(),
                                )
                                .fill(p.accent_primary);
                                if ui.add_enabled(can_save, save_edit).clicked() {
                                    task_mgr.update_task(
                                        edit_id,
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                    );
                                    state.editing_task_id = None;
                                    state.creating = false;
                                }
                            } else {
                                let create_only = egui::Button::new("Add to Backlog");
                                if ui.add_enabled(can_save, create_only).clicked() {
                                    task_mgr.add_task(
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                    );
                                    state.form_title.clear();
                                    state.form_brief.clear();
                                    state.creating = false;
                                }

                                let create_dispatch = egui::Button::new(
                                    RichText::new("▶ Create & Dispatch Now")
                                        .color(p.bg_base)
                                        .strong(),
                                )
                                .fill(p.accent_primary);
                                if ui.add_enabled(can_save, create_dispatch).clicked() {
                                    let created = task_mgr.add_task(
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                    );
                                    state.form_title.clear();
                                    state.form_brief.clear();
                                    state.creating = false;
                                    action = BoardAction::DispatchTask(created);
                                }
                            }
                        });
                    });
                ui.add_space(12.0);
            }

            // 4-Column Kanban Grid wrapped in Horizontal ScrollArea for responsive narrow viewports
            let avail_w = ui.available_width();
            let avail_h = ui.available_height().max(260.0);
            let gap = 12.0;
            let col_w = ((avail_w - gap * 3.0) / 4.0).max(225.0);

            let snapshot_tasks = task_mgr.tasks.clone();
            let mut move_req: Option<(String, KanbanStatus)> = None;
            let mut del_req: Option<String> = None;

            egui::ScrollArea::horizontal()
                .id_salt("kanban_board_horiz_scroll")
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;

                        for col_status in KanbanStatus::ALL {
                            let col_tasks: Vec<&AgentTask> = snapshot_tasks
                                .iter()
                                .filter(|t| t.status == col_status)
                                .collect();

                            egui::Frame::new()
                                .fill(p.bg_surface)
                                .stroke(Stroke::new(1.0, border_subtle()))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(col_w - 20.0);
                                    ui.set_min_height(avail_h - 24.0);

                                    // Column Header
                                    ui.horizontal(|ui| {
                                        let hdr_col = match col_status {
                                            KanbanStatus::Backlog => p.fg_secondary,
                                            KanbanStatus::InProgress => p.accent_primary,
                                            KanbanStatus::Review => p.status_needs_you,
                                            KanbanStatus::Done => p.status_working,
                                        };
                                        ui.label(
                                            RichText::new(col_status.title())
                                                .color(hdr_col)
                                                .monospace()
                                                .size(11.0)
                                                .strong(),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!("{}", col_tasks.len()))
                                                        .color(p.fg_dim)
                                                        .monospace()
                                                        .size(11.0),
                                                );
                                            },
                                        );
                                    });
                                    ui.separator();

                                    egui::ScrollArea::vertical()
                                        .id_salt(("kanban_col", col_status.title()))
                                        .max_height(avail_h - 68.0)
                                        .show(ui, |ui| {
                                            if col_tasks.is_empty() {
                                                ui.add_space(16.0);
                                                ui.vertical_centered(|ui| {
                                                    ui.label(
                                                        RichText::new("No tasks in column")
                                                            .color(p.fg_muted)
                                                            .size(11.5),
                                                    );
                                                });
                                            }

                                            for task in col_tasks {
                                                let live_state = resolve_linked_pane_state(
                                                    task,
                                                    workspaces,
                                                    pty_mgr,
                                                );

                                                egui::Frame::new()
                                                    .fill(p.bg_card)
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if live_state
                                                            == Some(AgentActivityState::NeedsYou)
                                                        {
                                                            p.status_needs_you
                                                        } else {
                                                            border_subtle()
                                                        },
                                                    ))
                                                    .corner_radius(CornerRadius::same(9))
                                                    .inner_margin(Margin::same(10))
                                                    .outer_margin(Margin::symmetric(0, 4))
                                                    .show(ui, |ui| {
                                                        ui.horizontal(|ui| {
                                                            egui::Frame::new()
                                                                .fill(with_alpha(
                                                                    task.agent.accent_color(),
                                                                    28,
                                                                ))
                                                                .corner_radius(CornerRadius::same(4))
                                                                .inner_margin(Margin::symmetric(6, 1))
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            task.agent.short_badge(),
                                                                        )
                                                                        .color(
                                                                            task.agent
                                                                                .accent_color(),
                                                                        )
                                                                        .monospace()
                                                                        .size(9.5)
                                                                        .strong(),
                                                                    );
                                                                });

                                                            if task.isolate_worktree {
                                                                ui_icon(
                                                                    ui,
                                                                    Icon::Worktree,
                                                                    11.0,
                                                                    p.accent_secondary,
                                                                );
                                                            }

                                                            if let Some(st) = live_state {
                                                                ui_status_orb(ui, st);
                                                                ui.label(
                                                                    RichText::new(st.label())
                                                                        .color(st.color())
                                                                        .monospace()
                                                                        .size(10.0),
                                                                );
                                                            }

                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .small_button(
                                                                            RichText::new("×")
                                                                                .color(p.fg_muted),
                                                                        )
                                                                        .on_hover_text("Delete task")
                                                                        .clicked()
                                                                    {
                                                                        del_req =
                                                                            Some(task.id.clone());
                                                                    }
                                                                    if ui
                                                                        .small_button(
                                                                            RichText::new("✎")
                                                                                .color(p.fg_muted),
                                                                        )
                                                                        .on_hover_text("Edit brief")
                                                                        .clicked()
                                                                    {
                                                                        state.creating = false;
                                                                        state.editing_task_id =
                                                                            Some(task.id.clone());
                                                                        state.form_title =
                                                                            task.title.clone();
                                                                        state.form_brief =
                                                                            task.brief.clone();
                                                                        state.form_agent =
                                                                            task.agent;
                                                                        state.form_worktree =
                                                                            task.isolate_worktree;
                                                                    }
                                                                },
                                                            );
                                                        });

                                                        ui.add_space(3.0);
                                                        ui.label(
                                                            RichText::new(&task.title)
                                                                .color(p.fg_primary)
                                                                .size(13.0)
                                                                .strong(),
                                                        );
                                                        ui.label(
                                                            RichText::new(&task.brief)
                                                                .color(p.fg_muted)
                                                                .size(11.5),
                                                        );

                                                        ui.add_space(6.0);
                                                        ui.horizontal(|ui| {
                                                            if let Some(prev) = task.status.prev() {
                                                                if ui
                                                                    .small_button("←")
                                                                    .on_hover_text("Move back")
                                                                    .clicked()
                                                                {
                                                                    move_req =
                                                                        Some((task.id.clone(), prev));
                                                                }
                                                            }
                                                            if let Some(next) = task.status.next() {
                                                                if ui
                                                                    .small_button("→")
                                                                    .on_hover_text("Advance stage")
                                                                    .clicked()
                                                                {
                                                                    move_req =
                                                                        Some((task.id.clone(), next));
                                                                }
                                                            }

                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if live_state.is_some() {
                                                                        if let (
                                                                            Some(ws_id),
                                                                            Some(pid),
                                                                        ) = (
                                                                            &task.linked_ws_id,
                                                                            &task.linked_pane_id,
                                                                        ) {
                                                                            let open_btn = ui
                                                                                .small_button(
                                                                                    RichText::new(
                                                                                        "↗ Terminal",
                                                                                    )
                                                                                    .color(
                                                                                        p.accent_primary,
                                                                                    )
                                                                                    .strong(),
                                                                                )
                                                                                .on_hover_cursor(
                                                                                    CursorIcon::PointingHand,
                                                                                );
                                                                            if open_btn.clicked() {
                                                                                action = BoardAction::JumpToPane {
                                                                                    ws_id: ws_id.clone(),
                                                                                    pane_id: pid.clone(),
                                                                                };
                                                                            }
                                                                        }
                                                                    } else {
                                                                        let disp = egui::Button::new(
                                                                            RichText::new(
                                                                                "▶ Dispatch",
                                                                            )
                                                                            .color(p.bg_base)
                                                                            .size(11.0)
                                                                            .strong(),
                                                                        )
                                                                        .fill(p.accent_primary);
                                                                        if ui.add(disp).clicked() {
                                                                            action = BoardAction::DispatchTask(
                                                                                task.clone(),
                                                                            );
                                                                        }
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                            }
                                        });
                                });
                        }
                    });
                });

            if let Some((id, st)) = move_req {
                task_mgr.move_status(&id, st);
            }
            if let Some(id) = del_req {
                task_mgr.delete_task(&id);
            }
        });

    action
}

fn resolve_linked_pane_state(
    task: &AgentTask,
    workspaces: &[Workspace],
    pty_mgr: &PtyManager,
) -> Option<AgentActivityState> {
    let ws_id = task.linked_ws_id.as_ref()?;
    let pane_id = task.linked_pane_id.as_ref()?;
    let ws = workspaces.iter().find(|w| &w.id == ws_id)?;
    let pane = ws.panes.get(pane_id)?;
    let sess = pty_mgr.get(&pane.session_id)?;
    Some(sess.activity_state(false))
}
