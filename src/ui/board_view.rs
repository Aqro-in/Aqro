use egui::{CornerRadius, CursorIcon, Key, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::collections::HashSet;

use crate::managers::pty::PtyManager;
use crate::managers::tasks::TaskBoardManager;
use crate::theme::{border_muted, border_subtle, paint_focus_ring, palette, with_alpha};
use crate::types::{
    AcceptanceItem, AgentActivityState, AgentTask, AgentType, KanbanStatus, TaskPriority,
    Workspace,
};
use crate::ui::icons::{ui_icon, ui_status_orb, Icon};

pub struct BoardUiState {
    pub creating: bool,
    pub editing_task_id: Option<String>,
    pub selected_task_id: Option<String>,
    pub form_title: String,
    pub form_brief: String,
    pub form_agent: AgentType,
    pub form_worktree: bool,
    pub form_priority: TaskPriority,
    pub form_base_branch: String,
    pub form_tags: String,
    pub dispatching_ids: HashSet<String>,
    pub confirm_delete_id: Option<String>,
    drawer_synced_id: Option<String>,
    drawer_title: String,
    drawer_brief: String,
    drawer_agent: AgentType,
    drawer_worktree: bool,
    drawer_priority: TaskPriority,
    drawer_base_branch: String,
    drawer_tags: String,
    drawer_new_check: String,
}

impl Default for BoardUiState {
    fn default() -> Self {
        Self {
            creating: false,
            editing_task_id: None,
            selected_task_id: None,
            form_title: String::new(),
            form_brief: String::new(),
            form_agent: AgentType::Agy,
            form_worktree: true,
            form_priority: TaskPriority::Normal,
            form_base_branch: String::new(),
            form_tags: String::new(),
            dispatching_ids: HashSet::new(),
            confirm_delete_id: None,
            drawer_synced_id: None,
            drawer_title: String::new(),
            drawer_brief: String::new(),
            drawer_agent: AgentType::Agy,
            drawer_worktree: true,
            drawer_priority: TaskPriority::Normal,
            drawer_base_branch: String::new(),
            drawer_tags: String::new(),
            drawer_new_check: String::new(),
        }
    }
}

#[allow(clippy::large_enum_variant)]
pub enum BoardAction {
    None,
    DispatchTask(AgentTask),
    JumpToPane { ws_id: String, pane_id: String },
    MoveTask {
        task_id: String,
        new_status: KanbanStatus,
        new_order: f64,
    },
    OpenInThread { ws_id: String, pane_id: String },
    QuickReply { session_id: String, bytes: Vec<u8> },
}

fn priority_label(prio: TaskPriority) -> &'static str {
    match prio {
        TaskPriority::Urgent => "URGENT",
        TaskPriority::High => "HIGH",
        TaskPriority::Normal => "NORMAL",
        TaskPriority::Low => "LOW",
    }
}

fn priority_color(prio: TaskPriority, p: &crate::theme::ThemePalette) -> egui::Color32 {
    match prio {
        TaskPriority::Urgent => p.status_error,
        TaskPriority::High => p.status_needs_you,
        TaskPriority::Normal => p.fg_muted,
        TaskPriority::Low => p.fg_dim,
    }
}

fn parse_tags_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn next_order_for_status(tasks: &[AgentTask], status: KanbanStatus) -> f64 {
    let max_order = tasks
        .iter()
        .filter(|t| t.status == status)
        .map(|t| t.sort_order)
        .fold(f64::NEG_INFINITY, f64::max);
    if max_order.is_finite() {
        max_order + 1.0
    } else {
        0.0
    }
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

    if let Some(ref sel_id) = state.selected_task_id {
        if !task_mgr.tasks.iter().any(|t| &t.id == sel_id) {
            state.selected_task_id = None;
            state.drawer_synced_id = None;
        }
    }

    egui::Frame::new()
        .fill(p.bg_base)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            // Non-disruptive Linear-style Right Card Detail Drawer (preserves board grid position)
            if let Some(sel_id) = state.selected_task_id.clone() {
                let drawer_w = (ui.available_width() * 0.42).clamp(260.0, 410.0);
                let max_drawer_w = (ui.available_width() * 0.54).max(260.0);
                egui::SidePanel::right("board_card_detail_drawer")
                    .resizable(true)
                    .default_width(drawer_w)
                    .min_width(240.0)
                    .max_width(max_drawer_w)
                    .frame(
                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, border_muted()))
                            .inner_margin(Margin::same(12)),
                    )
                    .show_inside(ui, |ui| {
                        render_task_detail_drawer(
                            ui,
                            &sel_id,
                            task_mgr,
                            workspaces,
                            pty_mgr,
                            state,
                            &mut action,
                        );
                    });
            }

            let composer_open = state.creating || state.editing_task_id.is_some();

            // Board Header Bar — responsive layout so CTA never clips at 860x560 or with drawers
            ui.horizontal_wrapped(|ui| {
                ui_icon(ui, Icon::KanbanBoard, 18.0, p.accent_primary);
                ui.label(
                    RichText::new("Mission Control Board")
                        .color(p.fg_primary)
                        .size(16.5)
                        .strong(),
                );

                let btn_label = if composer_open {
                    "Cancel"
                } else {
                    "+ New Agent Brief"
                };
                let new_btn = egui::Button::new(
                    RichText::new(btn_label)
                        .color(if composer_open {
                            p.fg_primary
                        } else {
                            p.fg_on_accent
                        })
                        .strong(),
                )
                .fill(if composer_open {
                    p.bg_card
                } else {
                    p.accent_primary
                });

                let clicked = if ui.available_width() >= 190.0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(new_btn).clicked()
                    })
                    .inner
                } else {
                    ui.add(new_btn).clicked()
                };

                if clicked {
                    if composer_open {
                        state.creating = false;
                        state.editing_task_id = None;
                    } else {
                        state.creating = true;
                        state.editing_task_id = None;
                        state.form_title.clear();
                        state.form_brief.clear();
                        state.form_agent = AgentType::Agy;
                        state.form_worktree = true;
                        state.form_priority = TaskPriority::Normal;
                        state.form_base_branch.clear();
                        state.form_tags.clear();
                    }
                }
            });
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Write structured briefs, drag cards across columns, isolate Git worktrees, and dispatch autonomous CLI teammates in one click.",
                    )
                    .color(p.fg_muted)
                    .size(11.5),
                )
                .wrap(),
            );

            ui.add_space(10.0);

            // Task Brief Composer / Editor Card
            if composer_open {
                egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0, border_muted()))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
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
                            let title_w = (ui.available_width() - 80.0).clamp(140.0, 320.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut state.form_title)
                                    .desired_width(title_w)
                                    .hint_text("e.g., Implement OAuth2 PKCE token refresh"),
                            );

                            ui.add_space(4.0);
                            ui.label(RichText::new("Teammate:").color(p.fg_secondary).size(12.0));
                            for ag in AgentType::ALL_AGENTS {
                                ui.selectable_value(&mut state.form_agent, ag, ag.short_badge());
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Priority:").color(p.fg_secondary).size(12.0));
                            for prio in [
                                TaskPriority::Urgent,
                                TaskPriority::High,
                                TaskPriority::Normal,
                                TaskPriority::Low,
                            ] {
                                ui.selectable_value(
                                    &mut state.form_priority,
                                    prio,
                                    priority_label(prio),
                                );
                            }

                            ui.add_space(6.0);
                            ui.label(RichText::new("Tags:").color(p.fg_secondary).size(12.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut state.form_tags)
                                    .desired_width(130.0)
                                    .hint_text("auth, ui"),
                            );

                            ui.add_space(4.0);
                            ui.checkbox(
                                &mut state.form_worktree,
                                "Isolate in Git Worktree (branch aqro/*)",
                            );

                            if state.form_worktree {
                                ui.label(
                                    RichText::new("Base branch:")
                                        .color(p.fg_secondary)
                                        .size(12.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_base_branch)
                                        .desired_width(105.0)
                                        .hint_text("HEAD / main"),
                                );
                            }
                        });

                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt("board_form_brief_scroll")
                            .max_height(88.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut state.form_brief)
                                        .desired_rows(3)
                                        .desired_width(f32::INFINITY)
                                        .hint_text(
                                            "Structured Brief: Define scope, acceptance criteria, files owned, and verification steps...",
                                        ),
                                );
                            });

                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            let can_save = !state.form_title.trim().is_empty()
                                && !state.form_brief.trim().is_empty();
                            let disabled_tip =
                                "Enter both a task title and structured brief to continue";

                            if let Some(ref edit_id) = state.editing_task_id.clone() {
                                let save_edit = egui::Button::new(
                                    RichText::new("💾 Save Task Changes")
                                        .color(p.fg_on_accent)
                                        .strong(),
                                )
                                .fill(p.accent_primary);
                                if ui
                                    .add_enabled(can_save, save_edit)
                                    .on_disabled_hover_text(disabled_tip)
                                    .clicked()
                                {
                                    let existing_checklist = task_mgr
                                        .tasks
                                        .iter()
                                        .find(|t| &t.id == edit_id)
                                        .map(|t| t.checklist.clone())
                                        .unwrap_or_default();
                                    let base = if state.form_worktree
                                        && !state.form_base_branch.trim().is_empty()
                                    {
                                        Some(state.form_base_branch.trim().to_string())
                                    } else {
                                        None
                                    };
                                    task_mgr.update_task_details(
                                        edit_id,
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                        state.form_priority,
                                        parse_tags_csv(&state.form_tags),
                                        existing_checklist,
                                        base,
                                    );
                                    if state.drawer_synced_id.as_deref() == Some(edit_id.as_str()) {
                                        state.drawer_synced_id = None;
                                    }
                                    state.editing_task_id = None;
                                    state.creating = false;
                                }
                            } else {
                                let base = if state.form_worktree
                                    && !state.form_base_branch.trim().is_empty()
                                {
                                    Some(state.form_base_branch.trim().to_string())
                                } else {
                                    None
                                };
                                let tags = parse_tags_csv(&state.form_tags);

                                let create_only = egui::Button::new("Add to Backlog");
                                if ui
                                    .add_enabled(can_save, create_only)
                                    .on_disabled_hover_text(disabled_tip)
                                    .clicked()
                                {
                                    let created = task_mgr.add_task(
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                    );
                                    if state.form_priority != TaskPriority::Normal
                                        || !tags.is_empty()
                                        || base.is_some()
                                    {
                                        task_mgr.update_task_details(
                                            &created.id,
                                            &created.title,
                                            &created.brief,
                                            created.agent,
                                            created.isolate_worktree,
                                            state.form_priority,
                                            tags.clone(),
                                            Vec::new(),
                                            base.clone(),
                                        );
                                    }
                                    state.form_title.clear();
                                    state.form_brief.clear();
                                    state.form_tags.clear();
                                    state.form_base_branch.clear();
                                    state.creating = false;
                                }

                                let create_dispatch = egui::Button::new(
                                    RichText::new("▶ Create & Dispatch Now")
                                        .color(p.fg_on_accent)
                                        .strong(),
                                )
                                .fill(p.accent_primary);
                                if ui
                                    .add_enabled(can_save, create_dispatch)
                                    .on_disabled_hover_text(disabled_tip)
                                    .clicked()
                                {
                                    let mut created = task_mgr.add_task(
                                        &state.form_title,
                                        &state.form_brief,
                                        state.form_agent,
                                        state.form_worktree,
                                    );
                                    if state.form_priority != TaskPriority::Normal
                                        || !tags.is_empty()
                                        || base.is_some()
                                    {
                                        if let Some(updated) = task_mgr.update_task_details(
                                            &created.id,
                                            &created.title,
                                            &created.brief,
                                            created.agent,
                                            created.isolate_worktree,
                                            state.form_priority,
                                            tags,
                                            Vec::new(),
                                            base,
                                        ) {
                                            created = updated;
                                        }
                                    }
                                    if created.isolate_worktree {
                                        state.dispatching_ids.insert(created.id.clone());
                                    }
                                    state.form_title.clear();
                                    state.form_brief.clear();
                                    state.form_tags.clear();
                                    state.form_base_branch.clear();
                                    state.creating = false;
                                    action = BoardAction::DispatchTask(created);
                                }
                            }
                        });
                    });
                ui.add_space(10.0);
            }

            // 4-Column Kanban Grid wrapped in Horizontal ScrollArea for responsive narrow viewports
            let avail_w = ui.available_width();
            let avail_h = ui.available_height().max(150.0);
            let gap = 12.0;
            let col_w = ((avail_w - gap * 3.0 - 4.0) / 4.0).max(256.0);

            let snapshot_tasks = task_mgr.tasks.clone();
            let mut move_req: Option<(String, KanbanStatus)> = None;
            let mut del_req: Option<String> = None;

            let is_dragging_task = egui::DragAndDrop::has_payload_of_type::<String>(ui.ctx());

            egui::ScrollArea::horizontal()
                .id_salt("kanban_board_horiz_scroll")
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;

                        for col_status in KanbanStatus::ALL {
                            let mut col_tasks: Vec<&AgentTask> = snapshot_tasks
                                .iter()
                                .filter(|t| t.status == col_status)
                                .collect();
                            col_tasks.sort_by(|a, b| a.sort_order.total_cmp(&b.sort_order));

                            ui.allocate_ui_with_layout(
                                egui::vec2(col_w, avail_h),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let col_outer = egui::Frame::new()
                                        .fill(p.bg_surface)
                                        .stroke(Stroke::new(1.0, border_subtle()))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width((col_w - 22.0).max(180.0));
                                                ui.set_min_height((avail_h - 22.0).max(120.0));

                                                // Column Header
                                                ui.horizontal(|ui| {
                                                    let hdr_col = match col_status {
                                                        KanbanStatus::Backlog => p.fg_secondary,
                                                        KanbanStatus::InProgress => {
                                                            p.accent_primary
                                                        }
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
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}",
                                                                    col_tasks.len()
                                                                ))
                                                                .color(p.fg_muted)
                                                                .monospace()
                                                                .size(11.0),
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.separator();

                                                let drop_frame = egui::Frame::new()
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(Margin::same(2));
                                                let orig_style = ui.style().as_ref().clone();
                                                let (drop_inner, dropped_payload) = ui
                                                    .scope(|ui| {
                                                        ui.visuals_mut().widgets.inactive.bg_fill =
                                                            egui::Color32::TRANSPARENT;
                                                        ui.visuals_mut().widgets.inactive.bg_stroke =
                                                            Stroke::NONE;
                                                        ui.visuals_mut().widgets.active.bg_fill =
                                                            with_alpha(p.accent_primary, 18);
                                                        ui.visuals_mut().widgets.active.bg_stroke =
                                                            Stroke::new(
                                                                1.5,
                                                                with_alpha(p.accent_primary, 180),
                                                            );
                                                        ui.dnd_drop_zone::<String, f64>(
                                                            drop_frame,
                                                            |ui| {
                                                                ui.set_style(orig_style);
                                                                let mut computed_order =
                                                                    next_order_for_status(
                                                                        &snapshot_tasks,
                                                                        col_status,
                                                                    );
                                                                egui::ScrollArea::vertical()
                                                                    .id_salt((
                                                                        "kanban_col",
                                                                        col_status.title(),
                                                                    ))
                                                                    .max_height(
                                                                        (avail_h - 76.0).max(80.0),
                                                                    )
                                                                    .auto_shrink([false, false])
                                                                    .show(ui, |ui| {
                                                                        let scroll_zone_rect =
                                                                            ui.available_rect_before_wrap();
                                                                        ui.vertical(|ui| {
                                                                            ui.set_width(
                                                                                (col_w - 30.0)
                                                                                    .max(172.0),
                                                                            );
                                                                            if col_tasks.is_empty() {
                                                                                ui.add_space(16.0);
                                                                                ui.vertical_centered(|ui| {
                                                                                    ui.label(
                                                                                        RichText::new(
                                                                                            if is_dragging_task {
                                                                                                "Drop task here"
                                                                                            } else {
                                                                                                "No tasks in column"
                                                                                            },
                                                                                        )
                                                                                        .color(p.fg_muted)
                                                                                        .size(11.5),
                                                                                    );
                                                                                });
                                                                            }

                                                                            let mut card_slots: Vec<(
                                                                                String,
                                                                                f64,
                                                                                Rect,
                                                                            )> = Vec::with_capacity(
                                                                                col_tasks.len(),
                                                                            );

                                                                            for task in &col_tasks {
                                                                                let live_state =
                                                                                    resolve_linked_pane_state(
                                                                                        task,
                                                                                        workspaces,
                                                                                        pty_mgr,
                                                                                    );
                                                                                let linked_pane_meta =
                                                                                    resolve_linked_pane_meta(
                                                                                        task,
                                                                                        workspaces,
                                                                                    );
                                                                                let is_selected = state
                                                                                    .selected_task_id
                                                                                    .as_deref()
                                                                                    == Some(task.id.as_str());

                                                                                let drag_id = ui.id().with(("kb_card", &task.id));
                                                                                let is_dragging_real = ui.ctx().is_being_dragged(drag_id)
                                                                                    && (egui::DragAndDrop::has_payload_of_type::<String>(ui.ctx())
                                                                                        || ui.ctx().input(|i| i.pointer.is_decidedly_dragging()));
                                                                                let mut render_card_frame = |ui: &mut Ui,
                                                                                                         move_req: &mut Option<(String, KanbanStatus)>,
                                                                                                         del_req: &mut Option<String>,
                                                                                                         action: &mut BoardAction|
                                                                                 -> Rect {
                                                                                    let card_frame = egui::Frame::new()
                                                                                        .fill(p.bg_card)
                                                                                        .stroke(Stroke::new(
                                                                                            if is_selected { 1.4 } else { 1.0 },
                                                                                            if is_selected {
                                                                                                p.accent_primary
                                                                                            } else if live_state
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
                                                                                            ui.vertical(|ui| {
                                                                                                ui.set_width((col_w - 52.0).max(150.0));
                                                                                                render_kanban_card_contents(
                                                                                                    ui,
                                                                                                    task,
                                                                                                    &snapshot_tasks,
                                                                                                    live_state,
                                                                                                    linked_pane_meta.as_ref(),
                                                                                                    state,
                                                                                                    move_req,
                                                                                                    del_req,
                                                                                                    action,
                                                                                                );
                                                                                            });
                                                                                        });
                                                                                    card_frame.response.rect
                                                                                };

                                                                                let card_rect_out = if is_dragging_real {
                                                                                    egui::DragAndDrop::set_payload(ui.ctx(), task.id.clone());
                                                                                    let layer_id = egui::LayerId::new(egui::Order::Tooltip, drag_id);
                                                                                    let inner_res = ui.scope_builder(
                                                                                        egui::UiBuilder::new().layer_id(layer_id),
                                                                                        |ui| render_card_frame(ui, &mut move_req, &mut del_req, &mut action),
                                                                                    );
                                                                                    if let Some(pointer_pos) = ui.ctx().pointer_interact_pos() {
                                                                                        let delta = pointer_pos - inner_res.response.rect.center();
                                                                                        ui.ctx().transform_layer_shapes(
                                                                                            layer_id,
                                                                                            egui::emath::TSTransform::from_translation(delta),
                                                                                        );
                                                                                    }
                                                                                    inner_res.inner
                                                                                } else {
                                                                                    // Register card drag area before inner buttons so click_is_on_top_of_drag is true.
                                                                                    let prev_size_id = drag_id.with("card_size");
                                                                                    if let Some(prev_size) = ui
                                                                                        .ctx()
                                                                                        .data(|d| d.get_temp::<Vec2>(prev_size_id))
                                                                                    {
                                                                                        let predicted = Rect::from_min_size(
                                                                                            ui.next_widget_position() + Vec2::new(0.0, 4.0),
                                                                                            prev_size,
                                                                                        )
                                                                                        .intersect(ui.clip_rect());
                                                                                        if predicted.is_positive() {
                                                                                            ui.interact(predicted, drag_id, Sense::drag())
                                                                                                .on_hover_cursor(CursorIcon::Grab);
                                                                                        }
                                                                                    }
                                                                                    let r = render_card_frame(ui, &mut move_req, &mut del_req, &mut action);
                                                                                    ui.ctx().data_mut(|d| d.insert_temp(prev_size_id, r.size()));
                                                                                    r
                                                                                };

                                                                                card_slots.push((
                                                                                    task.id.clone(),
                                                                                    task.sort_order,
                                                                                    card_rect_out,
                                                                                ));
                                                                            }

                                                                            // Paint intra-column insertion indicator when dragging over this column
                                                                            let active_drag_id =
                                                                                egui::DragAndDrop::payload::<String>(
                                                                                    ui.ctx(),
                                                                                );
                                                                            let ptr_opt = ui
                                                                                .ctx()
                                                                                .pointer_latest_pos()
                                                                                .or_else(|| {
                                                                                    ui.ctx()
                                                                                        .pointer_interact_pos()
                                                                                });
                                                                            if let (
                                                                                Some(drag_arc),
                                                                                Some(ptr),
                                                                            ) = (
                                                                                active_drag_id
                                                                                    .as_ref(),
                                                                                ptr_opt,
                                                                            ) {
                                                                                if scroll_zone_rect
                                                                                    .contains(ptr)
                                                                                {
                                                                                    let siblings: Vec<&(String, f64, Rect)> =
                                                                                        card_slots
                                                                                            .iter()
                                                                                            .filter(|(id, _, _)| id != drag_arc.as_str())
                                                                                            .collect();
                                                                                    let insert_idx = siblings
                                                                                        .iter()
                                                                                        .position(|(_, _, r)| ptr.y < r.center().y)
                                                                                        .unwrap_or(siblings.len());
                                                                                    let line_y = if siblings.is_empty() {
                                                                                        scroll_zone_rect.top() + 8.0
                                                                                    } else if insert_idx == 0 {
                                                                                        siblings[0].2.top() - 2.0
                                                                                    } else if insert_idx >= siblings.len() {
                                                                                        siblings[siblings.len() - 1].2.bottom() + 2.0
                                                                                    } else {
                                                                                        0.5 * (siblings[insert_idx - 1].2.bottom()
                                                                                            + siblings[insert_idx].2.top())
                                                                                    };
                                                                                    computed_order = if siblings.is_empty() {
                                                                                        0.0
                                                                                    } else if insert_idx == 0 {
                                                                                        siblings[0].1 - 1.0
                                                                                    } else if insert_idx >= siblings.len() {
                                                                                        siblings[siblings.len() - 1].1 + 1.0
                                                                                    } else {
                                                                                        0.5 * (siblings[insert_idx - 1].1
                                                                                            + siblings[insert_idx].1)
                                                                                    };

                                                                                    let left_x = scroll_zone_rect.left() + 4.0;
                                                                                    let right_x = scroll_zone_rect.right() - 4.0;
                                                                                    ui.painter().line_segment(
                                                                                        [
                                                                                            Pos2::new(left_x, line_y),
                                                                                            Pos2::new(right_x, line_y),
                                                                                        ],
                                                                                        Stroke::new(2.5, p.accent_primary),
                                                                                    );
                                                                                    ui.painter().circle_filled(
                                                                                        Pos2::new(left_x, line_y),
                                                                                        3.0,
                                                                                        p.accent_primary,
                                                                                    );
                                                                                    ui.painter().circle_filled(
                                                                                        Pos2::new(right_x, line_y),
                                                                                        3.0,
                                                                                        p.accent_primary,
                                                                                    );
                                                                                }
                                                                            }
                                                                        });
                                                                    });
                                                                computed_order
                                                            },
                                                        )
                                                    })
                                                    .inner;

                                                if egui::DragAndDrop::has_payload_of_type::<String>(
                                                    ui.ctx(),
                                                ) && drop_inner.response.contains_pointer()
                                                {
                                                    ui.painter().rect_stroke(
                                                        drop_inner.response.rect,
                                                        CornerRadius::same(8),
                                                        Stroke::new(
                                                            1.5,
                                                            with_alpha(p.accent_primary, 160),
                                                        ),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }

                                                if let Some(dragged_id) = dropped_payload {
                                                    action = BoardAction::MoveTask {
                                                        task_id: (*dragged_id).clone(),
                                                        new_status: col_status,
                                                        new_order: drop_inner.inner,
                                                    };
                                                }
                                            });
                                        })
                                        .response;
                                    let _ = col_outer;
                                },
                            );
                        }
                    });
                });

            if let Some((id, st)) = move_req {
                task_mgr.move_status(&id, st);
            }
            if let Some(id) = del_req {
                task_mgr.delete_task(&id);
                if state.editing_task_id.as_deref() == Some(id.as_str()) {
                    state.editing_task_id = None;
                    state.creating = false;
                }
                if state.selected_task_id.as_deref() == Some(id.as_str()) {
                    state.selected_task_id = None;
                    state.drawer_synced_id = None;
                }
                if state.confirm_delete_id.as_deref() == Some(id.as_str()) {
                    state.confirm_delete_id = None;
                }
                state.dispatching_ids.remove(&id);
            }
        });

    action
}

#[allow(clippy::too_many_arguments)]
fn render_kanban_card_contents(
    ui: &mut Ui,
    task: &AgentTask,
    all_tasks: &[AgentTask],
    live_state: Option<AgentActivityState>,
    linked_meta: Option<&(String, Option<String>, Option<u8>)>,
    state: &mut BoardUiState,
    move_req: &mut Option<(String, KanbanStatus)>,
    del_req: &mut Option<String>,
    action: &mut BoardAction,
) {
    let p = palette();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);

        let left_w = (ui.available_width() - 48.0).max(80.0);
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                egui::Frame::new()
                    .fill(with_alpha(task.agent.accent_color(), 28))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(5, 1))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(task.agent.short_badge())
                                .color(task.agent.accent_color())
                                .monospace()
                                .size(9.5)
                                .strong(),
                        );
                    });

                if matches!(task.priority, TaskPriority::Urgent | TaskPriority::High) {
                    let prio_col = priority_color(task.priority, &p);
                    egui::Frame::new()
                        .fill(with_alpha(prio_col, 26))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(4, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(priority_label(task.priority))
                                    .color(prio_col)
                                    .monospace()
                                    .size(9.0)
                                    .strong(),
                            );
                        });
                }

                if task.isolate_worktree {
                    let wt_resp = ui_icon(ui, Icon::Worktree, 11.0, p.accent_secondary);
                    if let Some(ref wp) = task.worktree_path {
                        wt_resp.on_hover_text(format!("Worktree: {wp}"));
                    } else {
                        wt_resp.on_hover_text("Isolated Git worktree");
                    }
                }

                if let Some(st) = live_state {
                    ui_status_orb(ui, st);
                    let st_col = if st == AgentActivityState::Idle {
                        p.fg_muted
                    } else {
                        st.color()
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(st.label())
                                .color(st_col)
                                .monospace()
                                .size(10.0),
                        )
                        .truncate(),
                    );
                }
            },
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);
            if ui
                .small_button(RichText::new("×").color(p.fg_muted))
                .on_hover_text("Delete task")
                .clicked()
            {
                if task.status == KanbanStatus::InProgress || live_state.is_some() {
                    state.confirm_delete_id = Some(task.id.clone());
                } else {
                    *del_req = Some(task.id.clone());
                }
            }
            if ui
                .small_button(RichText::new("✎").color(p.fg_muted))
                .on_hover_text("Edit brief")
                .clicked()
            {
                state.creating = false;
                state.editing_task_id = Some(task.id.clone());
                state.form_title = task.title.clone();
                state.form_brief = task.brief.clone();
                state.form_agent = task.agent;
                state.form_worktree = task.isolate_worktree;
                state.form_priority = task.priority;
                state.form_base_branch = task.base_branch.clone().unwrap_or_default();
                state.form_tags = task.tags.join(", ");
            }
        });
    });

    if state.confirm_delete_id.as_deref() == Some(task.id.as_str()) {
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(p.bg_surface)
            .stroke(Stroke::new(1.0, p.status_error))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Delete active task?")
                            .color(p.status_error)
                            .small()
                            .strong(),
                    );
                    if ui
                        .small_button(
                            RichText::new("Delete")
                                .color(p.status_error)
                                .strong(),
                        )
                        .clicked()
                    {
                        *del_req = Some(task.id.clone());
                        state.confirm_delete_id = None;
                    }
                    if ui.small_button("Cancel").clicked() {
                        state.confirm_delete_id = None;
                    }
                });
            });
    }

    // Clickable Card Body opens Linear-style Card Detail Drawer without stealing drags or buttons
    ui.add_space(3.0);
    let body_resp = egui::Frame::NONE
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&task.title)
                        .color(p.fg_primary)
                        .size(13.0)
                        .strong(),
                )
                .wrap()
                .selectable(false),
            );
            let (brief_preview, _) = preview_text(&task.brief, 110);
            ui.add(
                egui::Label::new(
                    RichText::new(brief_preview)
                        .color(p.fg_muted)
                        .size(11.5),
                )
                .wrap()
                .selectable(false),
            );

            if let Some((pane_name, pane_handle, pane_color)) = linked_meta {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(cidx) = *pane_color {
                        let (pill_rect, _) =
                            ui.allocate_exact_size(Vec2::new(4.0, 11.0), Sense::hover());
                        ui.painter().rect_filled(
                            pill_rect,
                            CornerRadius::same(2),
                            crate::theme::crew_color(cidx),
                        );
                    }
                    let label = match pane_handle {
                        Some(h) if h != pane_name => format!("{pane_name} ({h})"),
                        _ => pane_name.clone(),
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(label)
                                .color(p.fg_secondary)
                                .monospace()
                                .size(10.0),
                        )
                        .truncate()
                        .selectable(false),
                    );
                });
            }

            if !task.tags.is_empty() || !task.checklist.is_empty() {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                    for tag in task.tags.iter().take(3) {
                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, border_subtle()))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(tag)
                                        .color(p.fg_secondary)
                                        .size(9.5)
                                        .monospace(),
                                );
                            });
                    }
                    if task.tags.len() > 3 {
                        ui.label(
                            RichText::new(format!("+{}", task.tags.len() - 3))
                                .color(p.fg_dim)
                                .size(9.5)
                                .monospace(),
                        );
                    }
                    if !task.checklist.is_empty() {
                        let done_cnt = task.checklist.iter().filter(|c| c.done).count();
                        let total_cnt = task.checklist.len();
                        let chk_col = if done_cnt == total_cnt {
                            p.status_working
                        } else {
                            p.fg_muted
                        };
                        ui.label(
                            RichText::new(format!("{done_cnt}/{total_cnt} ✓"))
                                .color(chk_col)
                                .monospace()
                                .size(9.5)
                                .strong(),
                        );
                    }
                });
            }
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Click to inspect & edit details • Drag card to move/reorder");
    paint_focus_ring(ui, body_resp.rect, 6, &body_resp);
    let body_key = body_resp.has_focus()
        && ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, Key::Enter)
                || i.consume_key(egui::Modifiers::NONE, Key::Space)
        });
    if body_resp.clicked() || body_key {
        state.selected_task_id = Some(task.id.clone());
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
        ui.allocate_ui_with_layout(
            egui::vec2(62.0, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                if let Some(prev) = task.status.prev() {
                    if ui.small_button("←").on_hover_text("Move back").clicked() {
                        *move_req = Some((task.id.clone(), prev));
                    }
                }
                if let Some(next) = task.status.next() {
                    if ui
                        .small_button("→")
                        .on_hover_text("Advance stage")
                        .clicked()
                    {
                        if next == KanbanStatus::Done {
                            *action = BoardAction::MoveTask {
                                task_id: task.id.clone(),
                                new_status: KanbanStatus::Done,
                                new_order: next_order_for_status(all_tasks, KanbanStatus::Done),
                            };
                        } else {
                            *move_req = Some((task.id.clone(), next));
                        }
                    }
                }
            },
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
            if live_state.is_some() {
                if let (Some(ws_id), Some(pid)) = (&task.linked_ws_id, &task.linked_pane_id) {
                    let open_btn = ui
                        .small_button(
                            RichText::new("↗ Terminal")
                                .color(p.accent_primary)
                                .strong(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if open_btn.clicked() {
                        *action = BoardAction::JumpToPane {
                            ws_id: ws_id.clone(),
                            pane_id: pid.clone(),
                        };
                    }
                }
            } else {
                let is_dispatching = state.dispatching_ids.contains(&task.id);
                let btn_txt = if is_dispatching {
                    "⏳ Provisioning..."
                } else if task.status == KanbanStatus::Done {
                    "↻ Re-Dispatch"
                } else {
                    "▶ Dispatch"
                };
                let disp = egui::Button::new(
                    RichText::new(btn_txt)
                        .color(p.fg_on_accent)
                        .size(11.0)
                        .strong(),
                )
                .fill(p.accent_primary);
                let resp = ui
                    .add_enabled(!is_dispatching, disp)
                    .on_disabled_hover_text("Provisioning isolated Git worktree...");
                if resp.clicked() {
                    if task.isolate_worktree {
                        state.dispatching_ids.insert(task.id.clone());
                    }
                    *action = BoardAction::DispatchTask(task.clone());
                }
            }
        });
    });
}

fn persist_drawer_details(
    task_mgr: &mut TaskBoardManager,
    task: &AgentTask,
    state: &BoardUiState,
    checklist: Vec<AcceptanceItem>,
) {
    let base = if state.drawer_worktree && !state.drawer_base_branch.trim().is_empty() {
        Some(state.drawer_base_branch.trim().to_string())
    } else {
        None
    };
    let title = if state.drawer_title.trim().is_empty() {
        task.title.as_str()
    } else {
        state.drawer_title.as_str()
    };
    let brief = if state.drawer_brief.trim().is_empty() {
        task.brief.as_str()
    } else {
        state.drawer_brief.as_str()
    };
    task_mgr.update_task_details(
        &task.id,
        title,
        brief,
        state.drawer_agent,
        state.drawer_worktree,
        state.drawer_priority,
        parse_tags_csv(&state.drawer_tags),
        checklist,
        base,
    );
}

fn render_task_detail_drawer(
    ui: &mut Ui,
    task_id: &str,
    task_mgr: &mut TaskBoardManager,
    workspaces: &[Workspace],
    pty_mgr: &PtyManager,
    state: &mut BoardUiState,
    action: &mut BoardAction,
) {
    let p = palette();
    let Some(task) = task_mgr.tasks.iter().find(|t| t.id == task_id).cloned() else {
        state.selected_task_id = None;
        state.drawer_synced_id = None;
        return;
    };

    if state.drawer_synced_id.as_deref() != Some(task_id) {
        state.drawer_synced_id = Some(task.id.clone());
        state.drawer_title = task.title.clone();
        state.drawer_brief = task.brief.clone();
        state.drawer_agent = task.agent;
        state.drawer_worktree = task.isolate_worktree;
        state.drawer_priority = task.priority;
        state.drawer_base_branch = task.base_branch.clone().unwrap_or_default();
        state.drawer_tags = task.tags.join(", ");
        state.drawer_new_check.clear();
    }

    // Drawer Header
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("TASK DETAIL")
                .color(p.accent_primary)
                .monospace()
                .size(11.0)
                .strong(),
        );
        ui.label(
            RichText::new(task.status.title())
                .color(p.fg_muted)
                .monospace()
                .size(10.5),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button(RichText::new("×").color(p.fg_secondary).size(14.0))
                .on_hover_text("Close detail drawer")
                .clicked()
            {
                state.selected_task_id = None;
                state.drawer_synced_id = None;
            }
        });
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt(("board_detail_drawer_scroll", task_id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;

            ui.label(RichText::new("Title").color(p.fg_secondary).size(11.5).strong());
            ui.add(
                egui::TextEdit::singleline(&mut state.drawer_title)
                    .desired_width(f32::INFINITY),
            );

            // Status Switcher
            ui.label(RichText::new("Status").color(p.fg_secondary).size(11.5).strong());
            ui.horizontal_wrapped(|ui| {
                for st in KanbanStatus::ALL {
                    let is_cur = task.status == st;
                    if ui.selectable_label(is_cur, st.title()).clicked() && !is_cur {
                        if st == KanbanStatus::Done {
                            let next_ord = next_order_for_status(&task_mgr.tasks, KanbanStatus::Done);
                            *action = BoardAction::MoveTask {
                                task_id: task.id.clone(),
                                new_status: KanbanStatus::Done,
                                new_order: next_ord,
                            };
                        } else {
                            task_mgr.move_status(&task.id, st);
                        }
                    }
                }
            });

            // Priority Switcher
            ui.label(RichText::new("Priority").color(p.fg_secondary).size(11.5).strong());
            ui.horizontal_wrapped(|ui| {
                for prio in [
                    TaskPriority::Urgent,
                    TaskPriority::High,
                    TaskPriority::Normal,
                    TaskPriority::Low,
                ] {
                    if ui
                        .selectable_value(
                            &mut state.drawer_priority,
                            prio,
                            RichText::new(priority_label(prio)).color(priority_color(prio, &p)),
                        )
                        .clicked()
                    {
                        persist_drawer_details(task_mgr, &task, state, task.checklist.clone());
                    }
                }
            });

            // Agent Selector
            ui.label(RichText::new("Teammate").color(p.fg_secondary).size(11.5).strong());
            ui.horizontal_wrapped(|ui| {
                for ag in AgentType::ALL_AGENTS {
                    if ui
                        .selectable_value(&mut state.drawer_agent, ag, ag.short_badge())
                        .clicked()
                    {
                        persist_drawer_details(task_mgr, &task, state, task.checklist.clone());
                    }
                }
                if ui
                    .selectable_value(
                        &mut state.drawer_agent,
                        AgentType::Custom,
                        AgentType::Custom.short_badge(),
                    )
                    .clicked()
                {
                    persist_drawer_details(task_mgr, &task, state, task.checklist.clone());
                }
            });

            // Worktree + Base Branch + Tags
            if ui
                .checkbox(&mut state.drawer_worktree, "Isolate in Git Worktree")
                .changed()
            {
                persist_drawer_details(task_mgr, &task, state, task.checklist.clone());
            }
            if state.drawer_worktree {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Base branch:").color(p.fg_muted).size(11.5));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.drawer_base_branch)
                            .desired_width(f32::INFINITY)
                            .hint_text("HEAD / main"),
                    );
                });
            }
            if let Some(ref br) = task.worktree_branch {
                ui.label(
                    RichText::new(format!("Branch: {br}"))
                        .color(p.accent_secondary)
                        .monospace()
                        .size(11.0),
                );
            }
            if let Some(ref wp) = task.worktree_path {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Path: {wp}"))
                            .color(p.fg_muted)
                            .monospace()
                            .size(10.5),
                    )
                    .truncate(),
                )
                .on_hover_text(wp);
            }
            if let Some(ref pr) = task.pr_url {
                ui.label(
                    RichText::new(format!("PR: {pr}"))
                        .color(p.status_done)
                        .monospace()
                        .size(10.5),
                );
            }

            ui.horizontal(|ui| {
                ui.label(RichText::new("Tags:").color(p.fg_muted).size(11.5));
                ui.add(
                    egui::TextEdit::singleline(&mut state.drawer_tags)
                        .desired_width(f32::INFINITY)
                        .hint_text("comma-separated tags"),
                );
            });

            // Brief Editor
            ui.label(RichText::new("Brief").color(p.fg_secondary).size(11.5).strong());
            egui::ScrollArea::vertical()
                .id_salt(("drawer_brief_scroll", task_id))
                .max_height(110.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.drawer_brief)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                });

            let can_save =
                !state.drawer_title.trim().is_empty() && !state.drawer_brief.trim().is_empty();
            if ui
                .add_enabled(
                    can_save,
                    egui::Button::new(
                        RichText::new("💾 Save Detail Changes")
                            .color(p.fg_on_accent)
                            .strong(),
                    )
                    .fill(p.accent_primary),
                )
                .clicked()
            {
                persist_drawer_details(task_mgr, &task, state, task.checklist.clone());
            }

            ui.separator();

            // Acceptance Checklist
            let done_cnt = task.checklist.iter().filter(|c| c.done).count();
            ui.label(
                RichText::new(format!(
                    "Acceptance Checklist ({}/{})",
                    done_cnt,
                    task.checklist.len()
                ))
                .color(p.fg_secondary)
                .size(11.5)
                .strong(),
            );

            let mut remove_idx: Option<usize> = None;
            for (idx, item) in task.checklist.iter().enumerate() {
                ui.horizontal(|ui| {
                    let mut checked = item.done;
                    if ui.checkbox(&mut checked, &item.text).changed() {
                        task_mgr.toggle_checklist_item(&task.id, idx);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(RichText::new("×").color(p.fg_dim))
                            .on_hover_text("Remove checklist item")
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    });
                });
            }
            if let Some(rm_idx) = remove_idx {
                let mut next_chk = task.checklist.clone();
                if rm_idx < next_chk.len() {
                    next_chk.remove(rm_idx);
                    persist_drawer_details(task_mgr, &task, state, next_chk);
                }
            }

            ui.horizontal(|ui| {
                let add_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.drawer_new_check)
                        .desired_width((ui.available_width() - 56.0).max(90.0))
                        .hint_text("Add checklist item..."),
                );
                let enter_add = add_resp.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && !state.drawer_new_check.trim().is_empty();
                let click_add = ui
                    .add_enabled(
                        !state.drawer_new_check.trim().is_empty(),
                        egui::Button::new("+ Add").small(),
                    )
                    .clicked();
                if (click_add || enter_add) && !state.drawer_new_check.trim().is_empty() {
                    let mut next_chk = task.checklist.clone();
                    next_chk.push(AcceptanceItem {
                        text: state.drawer_new_check.trim().to_string(),
                        done: false,
                    });
                    state.drawer_new_check.clear();
                    persist_drawer_details(task_mgr, &task, state, next_chk);
                }
            });

            ui.separator();

            // Live Linked-Pane Telemetry & Quick Actions
            ui.label(
                RichText::new("Linked Agent Session")
                    .color(p.fg_secondary)
                    .size(11.5)
                    .strong(),
            );
            if let Some((ws_id, pane_id, session_id, live_state, is_alive, snippet)) =
                resolve_linked_pane_detail(&task, workspaces, pty_mgr)
            {
                let linked_meta = resolve_linked_pane_meta(&task, workspaces);
                egui::Frame::new()
                    .fill(p.bg_terminal)
                    .stroke(Stroke::new(
                        1.0,
                        if live_state == AgentActivityState::NeedsYou {
                            p.status_needs_you
                        } else {
                            border_subtle()
                        },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui_status_orb(ui, live_state);
                            if let Some((ref pname, ref phandle, pcolor)) = linked_meta {
                                if let Some(cidx) = pcolor {
                                    let (pill_rect, _) = ui
                                        .allocate_exact_size(Vec2::new(4.0, 11.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        pill_rect,
                                        CornerRadius::same(2),
                                        crate::theme::crew_color(cidx),
                                    );
                                }
                                let lbl = match phandle {
                                    Some(h) if h != pname => format!("{pname} ({h})"),
                                    _ => pname.clone(),
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(lbl)
                                            .color(p.fg_primary)
                                            .size(11.0)
                                            .strong(),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                            ui.label(
                                RichText::new(live_state.label())
                                    .color(live_state.color())
                                    .monospace()
                                    .size(10.5)
                                    .strong(),
                            );
                        });
                        if !snippet.trim().is_empty() {
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&snippet)
                                        .color(p.fg_primary)
                                        .monospace()
                                        .size(11.0),
                                )
                                .wrap(),
                            );
                        }
                    });

                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            is_alive,
                            egui::Button::new(
                                RichText::new("✓ Approve (y)")
                                    .color(p.status_working)
                                    .strong(),
                            )
                            .small(),
                        )
                        .clicked()
                    {
                        *action = BoardAction::QuickReply {
                            session_id: session_id.clone(),
                            bytes: b"y\r".to_vec(),
                        };
                    }
                    if ui
                        .add_enabled(
                            is_alive,
                            egui::Button::new(
                                RichText::new("✕ Reject (n)").color(p.fg_secondary),
                            )
                            .small(),
                        )
                        .clicked()
                    {
                        *action = BoardAction::QuickReply {
                            session_id: session_id.clone(),
                            bytes: b"n\r".to_vec(),
                        };
                    }
                    if ui
                        .small_button(
                            RichText::new("↗ Terminal")
                                .color(p.accent_primary)
                                .strong(),
                        )
                        .clicked()
                    {
                        *action = BoardAction::JumpToPane {
                            ws_id: ws_id.clone(),
                            pane_id: pane_id.clone(),
                        };
                    }
                    if ui
                        .small_button(
                            RichText::new("⫼ Thread")
                                .color(p.status_done)
                                .strong(),
                        )
                        .clicked()
                    {
                        *action = BoardAction::OpenInThread { ws_id, pane_id };
                    }
                });
            } else {
                ui.label(
                    RichText::new("No live agent pane attached yet.")
                        .color(p.fg_muted)
                        .size(11.5),
                );
                let is_dispatching = state.dispatching_ids.contains(&task.id);
                let btn_txt = if is_dispatching {
                    "⏳ Provisioning..."
                } else if task.status == KanbanStatus::Done {
                    "↻ Re-Dispatch Agent"
                } else {
                    "▶ Dispatch Agent"
                };
                if ui
                    .add_enabled(
                        !is_dispatching,
                        egui::Button::new(RichText::new(btn_txt).color(p.fg_on_accent).strong())
                            .fill(p.accent_primary),
                    )
                    .clicked()
                {
                    if task.isolate_worktree {
                        state.dispatching_ids.insert(task.id.clone());
                    }
                    *action = BoardAction::DispatchTask(task);
                }
            }
        });
}

fn preview_text(raw: &str, max_chars: usize) -> (String, bool) {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let total = normalized.chars().count();
    if total <= max_chars {
        (normalized, raw.contains('\n'))
    } else {
        let mut s: String = normalized.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        (s, true)
    }
}

fn resolve_linked_pane_meta(
    task: &AgentTask,
    workspaces: &[Workspace],
) -> Option<(String, Option<String>, Option<u8>)> {
    let ws_id = task.linked_ws_id.as_ref()?;
    let pane_id = task.linked_pane_id.as_ref()?;
    let ws = workspaces.iter().find(|w| &w.id == ws_id)?;
    let pane = ws.panes.get(pane_id)?;
    let name = crate::crew::identity::pane_display_name(pane).to_string();
    let handle = pane
        .role_alias
        .as_deref()
        .and_then(crate::crew::identity::normalize_handle_display);
    Some((name, handle, pane.color_idx))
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

fn resolve_linked_pane_detail(
    task: &AgentTask,
    workspaces: &[Workspace],
    pty_mgr: &PtyManager,
) -> Option<(String, String, String, AgentActivityState, bool, String)> {
    let ws_id = task.linked_ws_id.as_ref()?;
    let pane_id = task.linked_pane_id.as_ref()?;
    let ws = workspaces.iter().find(|w| &w.id == ws_id)?;
    let pane = ws.panes.get(pane_id)?;
    let sess = pty_mgr.get(&pane.session_id)?;
    let st = sess.activity_state(false);
    let is_alive = sess.is_exited().is_none();
    let snippet = sess.prompt_preview_snippet();
    Some((
        ws_id.clone(),
        pane_id.clone(),
        pane.session_id.clone(),
        st,
        is_alive,
        snippet,
    ))
}
