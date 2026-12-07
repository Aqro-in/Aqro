use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Margin, Pos2, Rect, RichText, Sense,
    Stroke, Ui, Vec2,
};
use std::collections::HashMap;
use std::sync::Arc;

use crate::managers::policy::evaluate_command_risk;
use crate::managers::pty::{PtyManager, TerminalSession};
use crate::theme::{
    border_muted, border_subtle, draw_box, draw_elevated_card, palette, with_alpha, ThemePalette,
};
use crate::types::{
    AgentActivityState, AgentInfo, AgentType, ExecutionPolicy, LayoutNode, PaneLifecycle, PaneRect,
    PaneState, RiskLevel, SessionTelemetrySummary, SnapPosition, SnapTarget, SplitDirection,
    SquadPreset, Workspace,
};
use crate::ui::icons::{icon_button, ui_icon, ui_status_orb, Icon};
use crate::ui::terminal_view::{render_terminal_pane, PaneUiState, TerminalAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeStrategy {
    Resume,
    Fresh,
    Shell,
}

#[derive(Default, Clone)]
pub struct DragSnapState {
    pub dragged_pane_id: Option<String>,
    pub start_pos: Pos2,
    pub is_dragging: bool,
    pub last_pane_rects: HashMap<String, egui::Rect>,
}

pub enum GridAction {
    None,
    FocusPane(String),
    ClosePane(String),
    SplitPane(String, SplitDirection),
    ResizeSplit(String, f32),
    ToggleMaximize(String),
    ToggleFloat(String),
    UpdateFloatRect(String, PaneRect),
    MovePane {
        source_id: String,
        target_id: Option<String>,
        pos: SnapPosition,
    },
    RestartPane(String),
    ZoomPane(String, f32),
    QuickReply {
        session_id: String,
        bytes: Vec<u8>,
    },
    WakePane {
        pane_id: String,
        strategy: WakeStrategy,
    },
    OpenRename(String),
    OpenHandoff(String),
    OpenUrl(String),
    OpenFileLink {
        path: String,
        line: usize,
        col: Option<usize>,
        external: bool,
    },
    RequestRegionCycle {
        reverse: bool,
    },
    QuickLaunch(AgentType),
    LaunchSquad(SquadPreset),
    OpenLauncher,
    OpenNewProject,
}

fn safe_clamp(val: f32, min_v: f32, max_v: f32) -> f32 {
    if max_v <= min_v {
        min_v.min(max_v)
    } else {
        val.clamp(min_v, max_v)
    }
}

fn map_terminal_action(
    term_action: TerminalAction,
    pane_id: &str,
    is_active: bool,
) -> Option<GridAction> {
    match term_action {
        TerminalAction::None => None,
        TerminalAction::Focus => {
            if !is_active {
                Some(GridAction::FocusPane(pane_id.to_string()))
            } else {
                None
            }
        }
        TerminalAction::Restart => Some(GridAction::RestartPane(pane_id.to_string())),
        TerminalAction::ZoomDelta(d) => Some(GridAction::ZoomPane(pane_id.to_string(), d)),
        TerminalAction::OpenUrl(uri) => Some(GridAction::OpenUrl(uri)),
        TerminalAction::OpenFileLink {
            path,
            line,
            col,
            external,
        } => Some(GridAction::OpenFileLink {
            path,
            line,
            col,
            external,
        }),
        TerminalAction::RequestRegionCycle { reverse } => {
            Some(GridAction::RequestRegionCycle { reverse })
        }
    }
}

fn format_telemetry_chip(t: &SessionTelemetrySummary) -> String {
    let mins = t.wall_elapsed_secs / 60;
    let dur = if mins >= 60 {
        format!("{}h{}m", mins / 60, mins % 60)
    } else if mins > 0 {
        format!("{mins}m")
    } else {
        format!("{}s", t.wall_elapsed_secs)
    };
    let mut s = format!("{dur} · {}t", t.turn_count);
    if let Some(cost) = t.estimated_cost_usd {
        s.push_str(&format!(" · ${cost:.2}"));
    }
    s
}

pub fn render_tiling_grid(
    ui: &mut Ui,
    ws: &Workspace,
    pty_mgr: &PtyManager,
    detected_agents: &[AgentInfo],
    capture_keyboard: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    drag_state: &mut DragSnapState,
) -> GridAction {
    let mut action = GridAction::None;
    drag_state.last_pane_rects.clear();
    let p = palette();
    let grid_rect = ui.available_rect_before_wrap();
    ui.allocate_rect(grid_rect, Sense::hover());

    ui.painter_at(grid_rect)
        .rect_filled(grid_rect, CornerRadius::ZERO, p.bg_base);

    let floating_panes: Vec<&PaneState> = {
        let mut v: Vec<&PaneState> = ws.panes.values().filter(|p| p.is_floating).collect();
        v.sort_by_key(|p| p.z_index);
        v
    };

    if ws.layout.is_none() && floating_panes.is_empty() {
        return render_empty_launchpad(ui, grid_rect, detected_agents);
    }

    if let Some(max_pane) = ws.panes.values().find(|pn| pn.is_maximized) {
        // Clear any leftover drag state so restoring a maximized pane never leaves capture_keyboard stuck false
        if drag_state.dragged_pane_id.is_some()
            && ui.input(|i| i.pointer.any_released() || !i.pointer.any_down())
        {
            drag_state.dragged_pane_id = None;
            drag_state.is_dragging = false;
        }
        let pad_rect = grid_rect.shrink(6.0_f32.min(grid_rect.width() * 0.1));
        if !max_pane.is_floating {
            drag_state
                .last_pane_rects
                .insert(max_pane.id.clone(), pad_rect);
        }
        let is_active = ws
            .active_pane_id
            .as_deref()
            .map(|id| id == max_pane.id)
            .unwrap_or(true);
        if let Some(act) = render_pane_chrome_and_terminal(
            ui,
            pad_rect,
            max_pane,
            is_active,
            false,
            pty_mgr,
            capture_keyboard,
            pane_ui,
            drag_state,
        ) {
            action = act;
        }
        return action;
    }

    let floating_rects: Vec<Rect> = floating_panes
        .iter()
        .map(|fp| compute_floating_rect(grid_rect, fp))
        .collect();

    let mut tiled_rects: Vec<(String, Rect)> = Vec::new();
    let padded_grid = grid_rect.shrink(5.0_f32.min(grid_rect.width() * 0.05));

    if let Some(root) = ws.layout.as_ref() {
        render_layout_node(
            ui,
            padded_grid,
            root,
            ws,
            pty_mgr,
            capture_keyboard && drag_state.dragged_pane_id.is_none(),
            pane_ui,
            drag_state,
            &floating_rects,
            &mut tiled_rects,
            &mut action,
        );
    }

    // Floating Windows Layer (panic-safe clamping on arbitrarily small viewports)
    for (fp, frect) in floating_panes.into_iter().zip(floating_rects) {
        let is_active = ws.active_pane_id.as_deref() == Some(&fp.id);
        if let Some(act) = render_floating_pane(
            ui,
            grid_rect,
            frect,
            fp,
            is_active,
            pty_mgr,
            capture_keyboard && drag_state.dragged_pane_id.is_none(),
            pane_ui,
            drag_state,
        ) {
            action = act;
        }
    }

    // Interactive Drag-to-Snap Overlay (uses full grid_rect so 5px outer margins also snap!)
    if let Some(src_id) = drag_state.dragged_pane_id.clone() {
        let ptr_pos = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        let pointer_down = ui.input(|i| i.pointer.any_down());

        if let Some(pos) = ptr_pos {
            if !drag_state.is_dragging && pos.distance(drag_state.start_pos) > 7.0 {
                drag_state.is_dragging = true;
            }
        }

        let mut snap: Option<SnapTarget> = None;
        if drag_state.is_dragging {
            if let Some(pos) = ptr_pos {
                snap = compute_snap_target(pos, grid_rect, &tiled_rects, &src_id);
            }

            if let Some(ref st) = snap {
                let painter = ui.painter();
                draw_box(
                    painter,
                    st.rect,
                    10,
                    with_alpha(p.accent_primary, 36),
                    Stroke::new(2.0, p.accent_primary),
                );
                let badge_rect = Rect::from_center_size(st.rect.center(), Vec2::new(180.0, 28.0));
                draw_elevated_card(
                    painter,
                    badge_rect,
                    7,
                    p.bg_surface,
                    Stroke::new(1.0, p.accent_bright),
                    120,
                );
                painter.text(
                    badge_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    st.position.label(),
                    egui::FontId::proportional(12.0),
                    p.accent_bright,
                );
            }
        }

        if released || !pointer_down {
            if released && drag_state.is_dragging {
                if let Some(st) = snap {
                    action = GridAction::MovePane {
                        source_id: src_id,
                        target_id: st.target_pane_id,
                        pos: st.position,
                    };
                }
            }
            drag_state.dragged_pane_id = None;
            drag_state.is_dragging = false;
        }
    }

    action
}

fn compute_floating_rect(grid_rect: Rect, fp: &PaneState) -> Rect {
    let max_w = (grid_rect.width() - 12.0).max(120.0);
    let max_h = (grid_rect.height() - 12.0).max(90.0);
    let fw = safe_clamp(fp.floating_rect.width, 280.0_f32.min(max_w), max_w);
    let fh = safe_clamp(fp.floating_rect.height, 180.0_f32.min(max_h), max_h);
    let max_rel_x = (grid_rect.width() - fw).max(0.0);
    let max_rel_y = (grid_rect.height() - fh).max(0.0);
    let fx = grid_rect.left() + safe_clamp(fp.floating_rect.x, 0.0, max_rel_x);
    let fy = grid_rect.top() + safe_clamp(fp.floating_rect.y, 0.0, max_rel_y);
    Rect::from_min_size(Pos2::new(fx, fy), Vec2::new(fw, fh))
}

#[allow(clippy::too_many_arguments)]
fn render_layout_node(
    ui: &mut Ui,
    rect: Rect,
    node: &LayoutNode,
    ws: &Workspace,
    pty_mgr: &PtyManager,
    capture_keyboard: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    drag_state: &mut DragSnapState,
    floating_rects: &[Rect],
    tiled_rects: &mut Vec<(String, Rect)>,
    out_action: &mut GridAction,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let p = palette();
    match node {
        LayoutNode::Pane { pane_id, .. } => {
            if let Some(pane) = ws.panes.get(pane_id) {
                if pane.is_floating {
                    return;
                }
                let shrink_amt = 2.5_f32.min(rect.width() * 0.1).min(rect.height() * 0.1);
                let inner = rect.shrink(shrink_amt);
                tiled_rects.push((pane.id.clone(), inner));
                drag_state.last_pane_rects.insert(pane.id.clone(), inner);
                let is_active = ws.active_pane_id.as_deref() == Some(&pane.id);
                let is_dragged = drag_state.is_dragging
                    && drag_state.dragged_pane_id.as_deref() == Some(&pane.id);
                if let Some(act) = render_pane_chrome_and_terminal(
                    ui,
                    inner,
                    pane,
                    is_active,
                    is_dragged,
                    pty_mgr,
                    capture_keyboard,
                    pane_ui,
                    drag_state,
                ) {
                    *out_action = act;
                }
            }
        }
        LayoutNode::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            let is_horiz = *direction == SplitDirection::Horizontal;

            // Bounded split geometry: never exceeds `rect.max` even at 20 nested splits!
            let (first_rect, handle_rect, second_rect, usable) = if is_horiz {
                let gap = 5.0_f32.min((rect.width() * 0.12).max(1.0));
                let usable = (rect.width() - gap).max(2.0);
                let min_leaf = 24.0_f32.min(usable * 0.45);
                let first_w = safe_clamp(usable * ratio, min_leaf, (usable - min_leaf).max(min_leaf));
                let r1 = Rect::from_min_max(
                    rect.min,
                    Pos2::new((rect.left() + first_w).min(rect.right()), rect.bottom()),
                );
                let hr = Rect::from_min_max(
                    Pos2::new(r1.right(), rect.top()),
                    Pos2::new((r1.right() + gap).min(rect.right()), rect.bottom()),
                );
                let r2 = Rect::from_min_max(Pos2::new(hr.right(), rect.top()), rect.max);
                (r1, hr, r2, usable)
            } else {
                let gap = 5.0_f32.min((rect.height() * 0.12).max(1.0));
                let usable = (rect.height() - gap).max(2.0);
                let min_leaf = 24.0_f32.min(usable * 0.45);
                let first_h = safe_clamp(usable * ratio, min_leaf, (usable - min_leaf).max(min_leaf));
                let r1 = Rect::from_min_max(
                    rect.min,
                    Pos2::new(rect.right(), (rect.top() + first_h).min(rect.bottom())),
                );
                let hr = Rect::from_min_max(
                    Pos2::new(rect.left(), r1.bottom()),
                    Pos2::new(rect.right(), (r1.bottom() + gap).min(rect.bottom())),
                );
                let r2 = Rect::from_min_max(Pos2::new(rect.left(), hr.bottom()), rect.max);
                (r1, hr, r2, usable)
            };

            render_layout_node(
                ui,
                first_rect,
                first,
                ws,
                pty_mgr,
                capture_keyboard,
                pane_ui,
                drag_state,
                floating_rects,
                tiled_rects,
                out_action,
            );

            let split_resp =
                ui.interact(handle_rect, ui.id().with(("split_div", id)), Sense::drag());
            // Block underlying split divider hover/drag when pointer sits inside any floating pane
            let ptr_in_floating = ui
                .input(|i| i.pointer.press_origin().or(i.pointer.latest_pos()))
                .is_some_and(|pos| floating_rects.iter().any(|fr| fr.contains(pos)));

            if !ptr_in_floating {
                if split_resp.hovered() || split_resp.dragged() {
                    ui.ctx().set_cursor_icon(if is_horiz {
                        CursorIcon::ResizeHorizontal
                    } else {
                        CursorIcon::ResizeVertical
                    });
                }
                if split_resp.dragged() {
                    if let Some(pos) = split_resp.interact_pointer_pos() {
                        let gap_half = if is_horiz {
                            handle_rect.width() * 0.5
                        } else {
                            handle_rect.height() * 0.5
                        };
                        let new_ratio = if is_horiz {
                            (pos.x - rect.left() - gap_half) / usable.max(1.0)
                        } else {
                            (pos.y - rect.top() - gap_half) / usable.max(1.0)
                        };
                        *out_action = GridAction::ResizeSplit(id.clone(), new_ratio);
                    }
                }

                if split_resp.hovered() || split_resp.dragged() {
                    let painter = ui.painter();
                    if is_horiz {
                        let cx = handle_rect.center().x;
                        painter.line_segment(
                            [
                                Pos2::new(cx, handle_rect.top() + 6.0),
                                Pos2::new(
                                    cx,
                                    (handle_rect.bottom() - 6.0).max(handle_rect.top() + 6.0),
                                ),
                            ],
                            Stroke::new(2.0, p.accent_primary),
                        );
                    } else {
                        let cy = handle_rect.center().y;
                        painter.line_segment(
                            [
                                Pos2::new(handle_rect.left() + 6.0, cy),
                                Pos2::new(
                                    (handle_rect.right() - 6.0).max(handle_rect.left() + 6.0),
                                    cy,
                                ),
                            ],
                            Stroke::new(2.0, p.accent_primary),
                        );
                    }
                }
            }

            render_layout_node(
                ui,
                second_rect,
                second,
                ws,
                pty_mgr,
                capture_keyboard,
                pane_ui,
                drag_state,
                floating_rects,
                tiled_rects,
                out_action,
            );
        }
    }
}

fn render_header_policy_and_telemetry(
    ui: &mut Ui,
    pane: &PaneState,
    sess_opt: Option<&Arc<TerminalSession>>,
    header_w: f32,
    p: &ThemePalette,
) {
    if pane.policy == ExecutionPolicy::Unrestricted {
        let label = if header_w >= 285.0 {
            "⚠ UNRESTRICTED"
        } else {
            "⚠ UNR"
        };
        let pill_fill = if p.is_light {
            Color32::from_rgb(0xFC, 0xE5, 0xE7)
        } else {
            Color32::from_rgb(0x3D, 0x11, 0x16)
        };
        egui::Frame::new()
            .fill(pill_fill)
            .stroke(Stroke::new(1.0, p.status_error))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .color(p.status_error)
                            .monospace()
                            .size(9.5)
                            .strong(),
                    )
                    .selectable(false),
                );
            });
    }

    let show_telemetry = matches!(pane.lifecycle, PaneLifecycle::Live)
        && header_w >= if pane.policy == ExecutionPolicy::Unrestricted { 385.0 } else { 310.0 };
    if show_telemetry {
        if let Some(sess) = sess_opt {
            let tel = sess.telemetry_summary();
            let chip_txt = format_telemetry_chip(&tel);
            egui::Frame::new()
                .fill(p.bg_base)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(5, 1))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(chip_txt)
                                .color(p.fg_muted)
                                .monospace()
                                .size(9.5),
                        )
                        .selectable(false),
                    );
                });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_dormant_pane_body(
    ui: &mut Ui,
    body_rect: Rect,
    pane: &PaneState,
    is_active: bool,
    last_exit: Option<u32>,
    snapshot_lines: &[String],
    p: &ThemePalette,
    action: &mut Option<GridAction>,
) {
    let painter = ui.painter_at(body_rect);
    painter.rect_filled(body_rect, CornerRadius::ZERO, p.bg_terminal);

    let body_resp = ui.interact(
        body_rect,
        ui.id().with(("dormant_body", &pane.id)),
        Sense::click(),
    );
    if body_resp.clicked() && !is_active {
        *action = Some(GridAction::FocusPane(pane.id.clone()));
    }

    let inner = body_rect.shrink(8.0);
    if inner.width() > 24.0 && inner.height() > 24.0 {
        let font_id = FontId::new(pane.font_size, FontFamily::Monospace);
        let line_h = ui.fonts(|f| (f.row_height(&font_id) * 1.15).max(12.0));
        let text_col = with_alpha(p.fg_muted, 165);
        if snapshot_lines.is_empty() {
            painter.text(
                Pos2::new(inner.center().x, (inner.top() + 28.0).min(inner.center().y)),
                egui::Align2::CENTER_CENTER,
                "Dormant restored session — wake to resume",
                FontId::proportional(11.5),
                text_col,
            );
        } else {
            let max_rows = ((inner.height() - 48.0).max(line_h) / line_h).floor() as usize;
            let start = snapshot_lines.len().saturating_sub(max_rows);
            for (idx, line) in snapshot_lines[start..].iter().enumerate() {
                painter.text(
                    Pos2::new(inner.left(), inner.top() + (idx as f32) * line_h),
                    egui::Align2::LEFT_TOP,
                    line,
                    font_id.clone(),
                    text_col,
                );
            }
        }
    }

    if body_rect.height() < 42.0 || body_rect.width() < 90.0 {
        return;
    }

    let bar_w = (body_rect.width() - 16.0).clamp(84.0, 440.0);
    let compact_bar = bar_w < 325.0;
    let bar_h = if compact_bar { 54.0_f32 } else { 34.0_f32 }.min((body_rect.height() - 8.0).max(28.0));
    let bar_y = (body_rect.bottom() - bar_h - 10.0).max(body_rect.top() + 4.0);
    let bar_rect = Rect::from_min_size(
        Pos2::new(body_rect.center().x - bar_w * 0.5, bar_y),
        Vec2::new(bar_w, bar_h),
    );

    let _ = ui.interact(
        bar_rect,
        ui.id().with(("dormant_wake_bar", &pane.id)),
        Sense::click_and_drag(),
    );

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
        egui::Frame::new()
            .fill(with_alpha(p.bg_card, 245))
            .stroke(Stroke::new(1.0, border_muted()))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    let status_lbl = match last_exit {
                        Some(code) => format!("💤 Exited ({code})"),
                        None => "💤 Dormant".to_string(),
                    };
                    ui.label(
                        RichText::new(status_lbl)
                            .color(p.fg_secondary)
                            .size(11.0)
                            .strong(),
                    );

                    let resume_btn = egui::Button::new(
                        RichText::new("▶ Resume Session")
                            .color(p.fg_on_accent)
                            .size(11.0)
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui
                        .add(resume_btn)
                        .on_hover_text("Wake pane using native agent resume flags")
                        .clicked()
                    {
                        *action = Some(GridAction::WakePane {
                            pane_id: pane.id.clone(),
                            strategy: WakeStrategy::Resume,
                        });
                    }

                    if ui
                        .small_button("↻ Fresh")
                        .on_hover_text("Start a fresh agent session in this directory")
                        .clicked()
                    {
                        *action = Some(GridAction::WakePane {
                            pane_id: pane.id.clone(),
                            strategy: WakeStrategy::Fresh,
                        });
                    }

                    if ui
                        .small_button("🐚 Shell")
                        .on_hover_text("Wake as a plain system shell")
                        .clicked()
                    {
                        *action = Some(GridAction::WakePane {
                            pane_id: pane.id.clone(),
                            strategy: WakeStrategy::Shell,
                        });
                    }
                });
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_pane_chrome_and_terminal(
    ui: &mut Ui,
    rect: Rect,
    pane: &PaneState,
    is_active: bool,
    is_dragged: bool,
    pty_mgr: &PtyManager,
    capture_keyboard: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    drag_state: &mut DragSnapState,
) -> Option<GridAction> {
    if rect.width() < 16.0 || rect.height() < 16.0 {
        return None;
    }
    let mut action: Option<GridAction> = None;
    let p = palette();

    let is_dormant = matches!(pane.lifecycle, PaneLifecycle::Dormant { .. });
    let sess_opt = if is_dormant {
        None
    } else {
        pty_mgr.get(&pane.session_id)
    };
    let reviewed_focus = is_active && capture_keyboard;
    if reviewed_focus {
        if let Some(ref s) = sess_opt {
            s.mark_reviewed();
        }
    }
    let activity = match &pane.lifecycle {
        PaneLifecycle::Dormant {
            last_exit: Some(code),
            ..
        } => AgentActivityState::Exited(*code),
        PaneLifecycle::Dormant {
            last_exit: None, ..
        } => AgentActivityState::Idle,
        PaneLifecycle::Live => sess_opt
            .as_ref()
            .map(|s| s.activity_state(reviewed_focus))
            .unwrap_or(AgentActivityState::Idle),
    };
    let is_fallback = sess_opt
        .as_ref()
        .map(|s| s.is_fallback_shell)
        .unwrap_or(false);

    let focus_t = ui
        .ctx()
        .animate_bool_responsive(ui.id().with(("focus_anim", &pane.id)), is_active);

    let border_col = if activity == AgentActivityState::NeedsYou {
        p.status_needs_you
    } else if focus_t > 0.01 {
        let a = (35.0 + focus_t * 175.0) as u8;
        with_alpha(p.accent_primary, a)
    } else {
        border_subtle()
    };

    let painter = ui.painter_at(rect);
    draw_elevated_card(
        &painter,
        rect,
        10,
        p.bg_surface,
        Stroke::new(if is_active { 1.3 } else { 1.0 }, border_col),
        if is_active { 85 } else { 40 },
    );

    let header_h = 28.0_f32.min((rect.height() * 0.45).max(16.0));
    let header_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 1.0),
        Pos2::new(
            (rect.right() - 1.0).max(rect.left() + 2.0),
            (rect.top() + header_h).min(rect.bottom() - 1.0),
        ),
    );
    // Stable body_rect height: NEVER shrinks when NeedsYou triggers (eliminates ConPTY resize oscillation!)
    let body_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, header_rect.bottom()),
        Pos2::new(
            (rect.right() - 1.0).max(rect.left() + 2.0),
            (rect.bottom() - 1.0).max(header_rect.bottom()),
        ),
    );

    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: 9,
            ne: 9,
            sw: 0,
            se: 0,
        },
        if is_active { p.bg_card } else { p.bg_surface },
    );

    let show_split_btns = header_rect.width() >= 235.0;
    let show_handoff_btn = header_rect.width() >= 170.0;
    let btn_reserve = if show_split_btns {
        148.0
    } else if show_handoff_btn {
        80.0
    } else {
        56.0
    };
    let drag_zone = Rect::from_min_max(
        header_rect.min,
        Pos2::new(
            (header_rect.right() - btn_reserve).max(header_rect.left() + 18.0),
            header_rect.bottom(),
        ),
    );
    let drag_resp = ui.interact(
        drag_zone,
        ui.id().with(("pane_hdr_drag", &pane.id)),
        Sense::click_and_drag(),
    );
    if drag_resp.hovered() {
        if pane.is_maximized {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        } else if drag_resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }
    if drag_resp.clicked() {
        action = Some(GridAction::FocusPane(pane.id.clone()));
    }
    if drag_resp.double_clicked() {
        action = Some(GridAction::ToggleMaximize(pane.id.clone()));
    }
    if !pane.is_maximized && drag_resp.drag_started() {
        if let Some(pos) = drag_resp.interact_pointer_pos() {
            drag_state.dragged_pane_id = Some(pane.id.clone());
            drag_state.start_pos = pos;
            drag_state.is_dragging = false;
            action = Some(GridAction::FocusPane(pane.id.clone()));
        }
    }

    let short_cwd = std::path::Path::new(&pane.cwd)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| pane.cwd.clone());

    let compact_hdr = header_rect.width() < 260.0;
    let mut rename_from_menu = false;

    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(7.0, 2.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let left_w = (header_rect.width() - btn_reserve - 10.0).max(20.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, header_rect.height() - 4.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_clip_rect(Rect::from_min_max(
                            ui.max_rect().min,
                            Pos2::new(
                                (header_rect.right() - btn_reserve)
                                    .max(ui.max_rect().left() + 10.0),
                                header_rect.bottom(),
                            ),
                        ));
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui_status_orb(ui, activity);
                        if let Some(cidx) = pane.color_idx {
                            let (pill_rect, _) =
                                ui.allocate_exact_size(Vec2::new(4.0, 12.0), Sense::hover());
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same(2),
                                crate::theme::crew_color(cidx),
                            );
                        }
                        let label_txt = pane
                            .custom_title
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                if compact_hdr {
                                    pane.agent.short_badge()
                                } else {
                                    pane.agent.display_name()
                                }
                            });
                        let title_resp = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(label_txt)
                                        .color(if is_active {
                                            p.fg_primary
                                        } else {
                                            p.fg_secondary
                                        })
                                        .size(11.5)
                                        .strong(),
                                )
                                .selectable(false)
                                .sense(Sense::click_and_drag()),
                            )
                            .on_hover_text("Double-click or right-click to rename");
                        if title_resp.hovered() {
                            if title_resp.dragged() && !pane.is_maximized {
                                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                            } else {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                        }
                        if title_resp.clicked() {
                            action = Some(GridAction::FocusPane(pane.id.clone()));
                        }
                        if title_resp.double_clicked() {
                            action = Some(GridAction::OpenRename(pane.id.clone()));
                        }
                        if !pane.is_maximized && title_resp.drag_started() {
                            if let Some(pos) = title_resp.interact_pointer_pos() {
                                drag_state.dragged_pane_id = Some(pane.id.clone());
                                drag_state.start_pos = pos;
                                drag_state.is_dragging = false;
                                action = Some(GridAction::FocusPane(pane.id.clone()));
                            }
                        }
                        title_resp.context_menu(|ui| {
                            if ui.button("Rename...").clicked() {
                                rename_from_menu = true;
                                ui.close_menu();
                            }
                        });
                        render_header_policy_and_telemetry(
                            ui,
                            pane,
                            sess_opt.as_ref(),
                            header_rect.width(),
                            &p,
                        );
                        if is_fallback && !compact_hdr {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("(shell)")
                                        .color(p.status_needs_you)
                                        .size(10.0),
                                )
                                .selectable(false),
                            );
                        }
                        if !compact_hdr {
                            if let Some(handle_txt) = pane
                                .role_alias
                                .as_deref()
                                .and_then(crate::crew::identity::normalize_handle_display)
                            {
                                let handle_col = pane
                                    .color_idx
                                    .map(crate::theme::crew_color)
                                    .unwrap_or(p.accent_bright);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(handle_txt)
                                            .color(handle_col)
                                            .size(10.0),
                                    )
                                    .selectable(false),
                                );
                            }
                            if let Some(alias) = &pane.profile_alias {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("· {alias}"))
                                            .color(p.accent_secondary)
                                            .size(10.5),
                                    )
                                    .selectable(false),
                                );
                            }
                            if let Some(ref wt) = pane.worktree_branch {
                                ui_icon(ui, Icon::Worktree, 10.5, p.accent_primary);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(wt)
                                            .color(p.accent_primary)
                                            .monospace()
                                            .size(10.0),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            } else if header_rect.width() >= 310.0 {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("— {short_cwd}"))
                                            .color(p.fg_muted)
                                            .monospace()
                                            .size(10.5),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            }
                        }
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    if icon_button(ui, Icon::Close, 10.0, p.fg_muted, "Close Session (Alt+W)") {
                        action = Some(GridAction::ClosePane(pane.id.clone()));
                    }
                    if icon_button(
                        ui,
                        if pane.is_maximized {
                            Icon::Restore
                        } else {
                            Icon::Maximize
                        },
                        10.0,
                        p.fg_muted,
                        "Maximize / Restore (Alt+M)",
                    ) {
                        action = Some(GridAction::ToggleMaximize(pane.id.clone()));
                    }
                    if show_handoff_btn
                        && icon_button(
                            ui,
                            Icon::HandOff,
                            10.0,
                            p.fg_muted,
                            "Hand Off Session Context",
                        )
                    {
                        action = Some(GridAction::OpenHandoff(pane.id.clone()));
                    }
                    if show_split_btns {
                        if icon_button(
                            ui,
                            Icon::FloatWindow,
                            10.0,
                            p.fg_muted,
                            "Detach Floating Window (Alt+F)",
                        ) {
                            action = Some(GridAction::ToggleFloat(pane.id.clone()));
                        }
                        if icon_button(
                            ui,
                            Icon::SplitV,
                            10.0,
                            p.fg_muted,
                            "Split This Pane Down (Alt+Shift+V)",
                        ) {
                            action = Some(GridAction::SplitPane(
                                pane.id.clone(),
                                SplitDirection::Vertical,
                            ));
                        }
                        if icon_button(
                            ui,
                            Icon::SplitH,
                            10.0,
                            p.fg_muted,
                            "Split This Pane Right (Alt+Shift+H)",
                        ) {
                            action = Some(GridAction::SplitPane(
                                pane.id.clone(),
                                SplitDirection::Horizontal,
                            ));
                        }
                    }
                });
            });
        },
    );

    drag_resp.context_menu(|ui| {
        if ui.button("Rename...").clicked() {
            rename_from_menu = true;
            ui.close_menu();
        }
    });
    if rename_from_menu {
        action = Some(GridAction::OpenRename(pane.id.clone()));
    }

    match &pane.lifecycle {
        PaneLifecycle::Dormant {
            last_exit,
            snapshot_lines,
        } => {
            render_dormant_pane_body(
                ui,
                body_rect,
                pane,
                is_active,
                *last_exit,
                snapshot_lines,
                &p,
                &mut action,
            );
        }
        PaneLifecycle::Live => {
            if let Some(ref sess) = sess_opt {
                sess.set_visible(true);
                let term_act = render_terminal_pane(
                    ui,
                    body_rect,
                    sess,
                    pane.font_size,
                    is_active,
                    capture_keyboard,
                    pane_ui,
                    &pane.id,
                );
                if let Some(mapped) = map_terminal_action(term_act, &pane.id, is_active) {
                    action = Some(mapped);
                }
            }
            // Herdr Floating Overlay Quick-Approve Bar (offsets below Search Bar if search_open!)
            let search_open = pane_ui.get(&pane.id).is_some_and(|s| s.search_open);
            render_quick_approve_overlay(
                ui,
                body_rect,
                pane,
                sess_opt.as_ref(),
                activity,
                search_open,
                pane_ui,
                &mut action,
            );
        }
    }

    if is_dragged {
        ui.painter_at(rect)
            .rect_filled(rect, CornerRadius::same(10), with_alpha(p.bg_base, 130));
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn render_quick_approve_overlay(
    ui: &mut Ui,
    body_rect: Rect,
    pane: &PaneState,
    sess_opt: Option<&Arc<TerminalSession>>,
    activity: AgentActivityState,
    search_open: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    action: &mut Option<GridAction>,
) {
    if activity != AgentActivityState::NeedsYou {
        if let Some(st) = pane_ui.get_mut(&pane.id) {
            st.risky_approve_armed_sig = None;
        }
        return;
    }
    let p = palette();
    let snippet = sess_opt
        .map(|s| s.prompt_preview_snippet())
        .unwrap_or_default();
    let verdict = evaluate_command_risk(&snippet, pane.policy);
    let is_risky = matches!(verdict.level, RiskLevel::High | RiskLevel::Critical);
    if !is_risky {
        if let Some(st) = pane_ui.get_mut(&pane.id) {
            st.risky_approve_armed_sig = None;
        }
    }

    let top_offset = if search_open && body_rect.width() > 120.0 {
        let bar_w = 360.0_f32.min((body_rect.width() - 16.0).max(104.0));
        if bar_w < 265.0 { 66.0 } else { 42.0 }
    } else {
        4.0
    };
    let top_y = body_rect.top() + top_offset;
    if body_rect.bottom() - top_y <= 32.0 {
        return;
    }

    let avail_w = (body_rect.width() - 12.0).max(40.0);
    let two_row_risky = is_risky && avail_w < 410.0;
    let banner_h = if two_row_risky { 48.0 } else { 28.0 };
    let overlay_rect = Rect::from_min_max(
        Pos2::new(body_rect.left() + 6.0, top_y),
        Pos2::new(
            (body_rect.right() - 6.0).max(body_rect.left() + 8.0),
            (top_y + banner_h).min(body_rect.bottom() - 2.0),
        ),
    );
    // Absorb clicks/drags across banner background so pointer never leaks into terminal underneath
    let _ = ui.interact(
        overlay_rect,
        ui.id().with(("quick_approve_bg", &pane.id)),
        Sense::click_and_drag(),
    );

    let (fill_col, stroke_col) = if is_risky {
        let crimson_bg = if p.is_light {
            Color32::from_rgb(0xFC, 0xE5, 0xE7)
        } else {
            Color32::from_rgb(0x3D, 0x11, 0x16)
        };
        (with_alpha(crimson_bg, 245), p.status_error)
    } else {
        (with_alpha(p.bg_card, 238), p.status_needs_you)
    };
    ui.painter_at(overlay_rect).rect(
        overlay_rect,
        CornerRadius::same(6),
        fill_col,
        Stroke::new(if is_risky { 1.5 } else { 1.0 }, stroke_col),
        egui::StrokeKind::Inside,
    );

    let ultra_compact = overlay_rect.width() < 185.0;
    let armed = is_risky
        && pane_ui
            .get(&pane.id)
            .and_then(|s| s.risky_approve_armed_sig.as_deref())
            == Some(snippet.as_str());

    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(overlay_rect.shrink2(Vec2::new(8.0, 2.0))),
        |ui| {
            let mut render_buttons = |ui: &mut Ui, action: &mut Option<GridAction>| {
                if ui.small_button("↵").on_hover_text("Send Enter").clicked() {
                    if let Some(st) = pane_ui.get_mut(&pane.id) {
                        st.risky_approve_armed_sig = None;
                    }
                    *action = Some(GridAction::QuickReply {
                        session_id: pane.session_id.clone(),
                        bytes: b"\r".to_vec(),
                    });
                }
                if ui.small_button("✕ n").on_hover_text("Deny (n)").clicked() {
                    if let Some(st) = pane_ui.get_mut(&pane.id) {
                        st.risky_approve_armed_sig = None;
                    }
                    *action = Some(GridAction::QuickReply {
                        session_id: pane.session_id.clone(),
                        bytes: b"n\r".to_vec(),
                    });
                }
                if is_risky {
                    if armed {
                        let lbl = if overlay_rect.width() < 210.0 {
                            "⚠ Confirm"
                        } else {
                            "⚠ Confirm Risky Approve"
                        };
                        let btn = egui::Button::new(
                            RichText::new(lbl).color(p.fg_on_accent).strong(),
                        )
                        .fill(p.status_error);
                        if ui
                            .add(btn)
                            .on_hover_text(format!("Confirm risky command approval: {}", verdict.reason))
                            .clicked()
                        {
                            if let Some(st) = pane_ui.get_mut(&pane.id) {
                                st.risky_approve_armed_sig = None;
                            }
                            *action = Some(GridAction::QuickReply {
                                session_id: pane.session_id.clone(),
                                bytes: b"y\r".to_vec(),
                            });
                        }
                    } else {
                        let lbl = if ultra_compact {
                            "⚠ y"
                        } else {
                            "⚠ Risky Approve"
                        };
                        if ui
                            .small_button(RichText::new(lbl).color(p.status_error).strong())
                            .on_hover_text(format!("Step 1/2 — Click to arm confirmation ({})", verdict.reason))
                            .clicked()
                        {
                            pane_ui
                                .entry(pane.id.clone())
                                .or_default()
                                .risky_approve_armed_sig = Some(snippet.clone());
                        }
                    }
                } else {
                    let approve_lbl = if ultra_compact {
                        "✓ y"
                    } else {
                        "✓ Approve (y)"
                    };
                    if ui
                        .small_button(RichText::new(approve_lbl).color(p.status_working).strong())
                        .on_hover_text("Approve (y)")
                        .clicked()
                    {
                        *action = Some(GridAction::QuickReply {
                            session_id: pane.session_id.clone(),
                            bytes: b"y\r".to_vec(),
                        });
                    }
                }
            };

            if two_row_risky {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("⚠ {:?}: {}", verdict.level, verdict.reason))
                                .color(p.status_error)
                                .size(10.5)
                                .strong(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&verdict.reason);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_buttons(ui, action);
                    });
                });
            } else {
                ui.horizontal_centered(|ui| {
                    if is_risky {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("⚠ {:?}: {}", verdict.level, verdict.reason))
                                    .color(p.status_error)
                                    .size(10.5)
                                    .strong(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&verdict.reason);
                    } else if overlay_rect.width() > 260.0 {
                        ui.label(
                            RichText::new("▲ Confirmation needed")
                                .color(p.status_needs_you)
                                .size(11.0)
                                .strong(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        render_buttons(ui, action);
                    });
                });
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn render_floating_pane(
    ui: &mut Ui,
    grid_rect: Rect,
    frect: Rect,
    pane: &PaneState,
    is_active: bool,
    pty_mgr: &PtyManager,
    capture_keyboard: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    drag_state: &mut DragSnapState,
) -> Option<GridAction> {
    let mut action: Option<GridAction> = None;
    let p = palette();

    let is_dormant = matches!(pane.lifecycle, PaneLifecycle::Dormant { .. });
    let sess_opt = if is_dormant {
        None
    } else {
        pty_mgr.get(&pane.session_id)
    };
    let reviewed_focus = is_active && capture_keyboard;
    if reviewed_focus {
        if let Some(ref s) = sess_opt {
            s.mark_reviewed();
        }
    }
    let activity = match &pane.lifecycle {
        PaneLifecycle::Dormant {
            last_exit: Some(code),
            ..
        } => AgentActivityState::Exited(*code),
        PaneLifecycle::Dormant {
            last_exit: None, ..
        } => AgentActivityState::Idle,
        PaneLifecycle::Live => sess_opt
            .as_ref()
            .map(|s| s.activity_state(reviewed_focus))
            .unwrap_or(AgentActivityState::Idle),
    };
    let is_fallback = sess_opt
        .as_ref()
        .map(|s| s.is_fallback_shell)
        .unwrap_or(false);

    // Register solid background click/drag blocker BEFORE floating controls so clicks never bleed through header/border gaps!
    let bg_blocker = ui.interact(
        frect,
        ui.id().with(("float_bg_block", &pane.id)),
        Sense::click_and_drag(),
    );

    let border_col = if activity == AgentActivityState::NeedsYou {
        p.status_needs_you
    } else if is_active {
        p.accent_primary
    } else {
        border_muted()
    };

    let painter = ui.painter_at(frect);
    draw_elevated_card(
        &painter,
        frect,
        11,
        p.bg_surface,
        Stroke::new(1.4, border_col),
        155,
    );

    let header_rect = Rect::from_min_max(
        Pos2::new(frect.left() + 1.0, frect.top() + 1.0),
        Pos2::new(
            (frect.right() - 1.0).max(frect.left() + 2.0),
            (frect.top() + 30.0).min(frect.bottom() - 1.0),
        ),
    );
    let body_rect = Rect::from_min_max(
        Pos2::new(frect.left() + 1.0, header_rect.bottom()),
        Pos2::new(
            (frect.right() - 1.0).max(frect.left() + 2.0),
            (frect.bottom() - 1.0).max(header_rect.bottom()),
        ),
    );

    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: 10,
            ne: 10,
            sw: 0,
            se: 0,
        },
        p.bg_card,
    );

    let move_reserve = 156.0;
    let move_zone = Rect::from_min_max(
        header_rect.min,
        Pos2::new(
            (header_rect.right() - move_reserve).max(header_rect.left() + 20.0),
            header_rect.bottom(),
        ),
    );
    let move_resp = ui.interact(
        move_zone,
        ui.id().with(("float_move", &pane.id)),
        Sense::click_and_drag(),
    );
    if move_resp.hovered() {
        ui.ctx().set_cursor_icon(if move_resp.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    if move_resp.dragged() {
        let d = move_resp.drag_delta();
        let mut r = pane.floating_rect;
        r.x = safe_clamp(r.x + d.x, 0.0, (grid_rect.width() - frect.width()).max(0.0));
        r.y = safe_clamp(r.y + d.y, 0.0, (grid_rect.height() - frect.height()).max(0.0));
        action = Some(GridAction::UpdateFloatRect(pane.id.clone(), r));
    }

    let mut snap_drag_started = false;
    let mut float_rename_from_menu = false;
    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(10.0, 3.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                let left_w = (header_rect.width() - move_reserve - 10.0).max(24.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, header_rect.height() - 6.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_clip_rect(Rect::from_min_max(
                            ui.max_rect().min,
                            Pos2::new(
                                (header_rect.right() - move_reserve)
                                    .max(ui.max_rect().left() + 10.0),
                                header_rect.bottom(),
                            ),
                        ));
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui_status_orb(ui, activity);
                        if let Some(cidx) = pane.color_idx {
                            let (pill_rect, _) =
                                ui.allocate_exact_size(Vec2::new(4.0, 12.0), Sense::hover());
                            ui.painter().rect_filled(
                                pill_rect,
                                CornerRadius::same(2),
                                crate::theme::crew_color(cidx),
                            );
                        }
                        ui_icon(ui, Icon::FloatWindow, 11.5, p.accent_primary);
                        let label_txt = pane
                            .custom_title
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| pane.agent.display_name());
                        let title_resp = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(label_txt)
                                        .color(p.fg_primary)
                                        .size(12.0)
                                        .strong(),
                                )
                                .selectable(false)
                                .sense(Sense::click_and_drag()),
                            )
                            .on_hover_text("Double-click or right-click to rename");
                        if title_resp.hovered() {
                            ui.ctx().set_cursor_icon(if title_resp.dragged() {
                                CursorIcon::Grabbing
                            } else {
                                CursorIcon::PointingHand
                            });
                        }
                        if title_resp.double_clicked() {
                            action = Some(GridAction::OpenRename(pane.id.clone()));
                        }
                        if title_resp.dragged() {
                            let d = title_resp.drag_delta();
                            let mut r = pane.floating_rect;
                            r.x = safe_clamp(
                                r.x + d.x,
                                0.0,
                                (grid_rect.width() - frect.width()).max(0.0),
                            );
                            r.y = safe_clamp(
                                r.y + d.y,
                                0.0,
                                (grid_rect.height() - frect.height()).max(0.0),
                            );
                            action = Some(GridAction::UpdateFloatRect(pane.id.clone(), r));
                        }
                        title_resp.context_menu(|ui| {
                            if ui.button("Rename...").clicked() {
                                float_rename_from_menu = true;
                                ui.close_menu();
                            }
                        });
                        render_header_policy_and_telemetry(
                            ui,
                            pane,
                            sess_opt.as_ref(),
                            header_rect.width(),
                            &p,
                        );
                        if is_fallback {
                            ui.add(
                                egui::Label::new(
                                    RichText::new("(shell)")
                                        .color(p.status_needs_you)
                                        .size(10.0),
                                )
                                .selectable(false),
                            );
                        }
                        if header_rect.width() >= 260.0 {
                            if let Some(handle_txt) = pane
                                .role_alias
                                .as_deref()
                                .and_then(crate::crew::identity::normalize_handle_display)
                            {
                                let handle_col = pane
                                    .color_idx
                                    .map(crate::theme::crew_color)
                                    .unwrap_or(p.accent_bright);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(handle_txt)
                                            .color(handle_col)
                                            .size(10.0),
                                    )
                                    .selectable(false),
                                );
                            }
                        }
                        if let Some(ref alias) = pane.profile_alias {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("· {alias}"))
                                        .color(p.accent_secondary)
                                        .size(10.5),
                                )
                                .selectable(false),
                            );
                        }
                        if let Some(ref wt) = pane.worktree_branch {
                            ui_icon(ui, Icon::Worktree, 10.5, p.accent_primary);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(wt)
                                        .color(p.accent_primary)
                                        .monospace()
                                        .size(10.0),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        }
                    },
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, 10.5, p.fg_muted, "Close") {
                        action = Some(GridAction::ClosePane(pane.id.clone()));
                    }
                    if icon_button(
                        ui,
                        Icon::HandOff,
                        10.5,
                        p.fg_muted,
                        "Hand Off Session Context",
                    ) {
                        action = Some(GridAction::OpenHandoff(pane.id.clone()));
                    }
                    if ui
                        .small_button("Dock")
                        .on_hover_text("Dock into Tiling Grid (Alt+F)")
                        .clicked()
                    {
                        action = Some(GridAction::ToggleFloat(pane.id.clone()));
                    }
                    let snap_btn = ui
                        .add(
                            egui::Label::new(RichText::new("Snap").color(p.accent_primary).small())
                                .sense(Sense::drag()),
                        )
                        .on_hover_text("Drag onto grid to snap or swap");
                    if snap_btn.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    }
                    if snap_btn.drag_started() {
                        if let Some(pos) = snap_btn.interact_pointer_pos() {
                            drag_state.dragged_pane_id = Some(pane.id.clone());
                            drag_state.start_pos = pos;
                            drag_state.is_dragging = true;
                            snap_drag_started = true;
                        }
                    }
                });
            });
        },
    );

    move_resp.context_menu(|ui| {
        if ui.button("Rename...").clicked() {
            float_rename_from_menu = true;
            ui.close_menu();
        }
    });
    if float_rename_from_menu {
        action = Some(GridAction::OpenRename(pane.id.clone()));
    }

    match &pane.lifecycle {
        PaneLifecycle::Dormant {
            last_exit,
            snapshot_lines,
        } => {
            render_dormant_pane_body(
                ui,
                body_rect,
                pane,
                is_active,
                *last_exit,
                snapshot_lines,
                &p,
                &mut action,
            );
        }
        PaneLifecycle::Live => {
            if let Some(ref sess) = sess_opt {
                sess.set_visible(true);
                let term_act = render_terminal_pane(
                    ui,
                    body_rect,
                    sess,
                    pane.font_size,
                    is_active,
                    capture_keyboard,
                    pane_ui,
                    &pane.id,
                );
                if let Some(mapped) = map_terminal_action(term_act, &pane.id, is_active) {
                    action = Some(mapped);
                }
            }

            // Floating panes also get the NeedsYou Quick-Approve overlay!
            let search_open = pane_ui.get(&pane.id).is_some_and(|s| s.search_open);
            render_quick_approve_overlay(
                ui,
                body_rect,
                pane,
                sess_opt.as_ref(),
                activity,
                search_open,
                pane_ui,
                &mut action,
            );
        }
    }

    let resize_grip = Rect::from_min_max(
        Pos2::new(
            (frect.right() - 16.0).max(frect.left()),
            (frect.bottom() - 16.0).max(frect.top()),
        ),
        frect.max,
    );
    let r_resp = ui.interact(
        resize_grip,
        ui.id().with(("float_resize", &pane.id)),
        Sense::drag(),
    );
    if r_resp.hovered() || r_resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
    }
    if r_resp.dragged() {
        let d = r_resp.drag_delta();
        let mut r = pane.floating_rect;
        let max_w = (grid_rect.width() - r.x - 4.0).max(160.0_f32.min(grid_rect.width()));
        let max_h = (grid_rect.height() - r.y - 4.0).max(120.0_f32.min(grid_rect.height()));
        r.width = safe_clamp(r.width + d.x, 280.0_f32.min(max_w), max_w);
        r.height = safe_clamp(r.height + d.y, 180.0_f32.min(max_h), max_h);
        action = Some(GridAction::UpdateFloatRect(pane.id.clone(), r));
    }
    // Paint subtle diagonal resize corner indicator
    let grip_col = if r_resp.hovered() || r_resp.dragged() {
        p.accent_primary
    } else {
        with_alpha(p.fg_muted, 130)
    };
    let g_painter = ui.painter_at(frect);
    for off in [4.0_f32, 8.0, 12.0] {
        g_painter.line_segment(
            [
                Pos2::new(frect.right() - off, frect.bottom() - 2.5),
                Pos2::new(frect.right() - 2.5, frect.bottom() - off),
            ],
            Stroke::new(1.1, grip_col),
        );
    }

    // Ensure any drag, resize, snap, or background click on an unfocused floating pane always focuses it!
    if !is_active
        && (bg_blocker.clicked()
            || bg_blocker.drag_started()
            || move_resp.clicked()
            || move_resp.drag_started()
            || r_resp.drag_started()
            || snap_drag_started)
    {
        action = Some(GridAction::FocusPane(pane.id.clone()));
    }

    action
}

fn compute_snap_target(
    pos: Pos2,
    grid_rect: Rect,
    tiled_rects: &[(String, Rect)],
    src_id: &str,
) -> Option<SnapTarget> {
    if !grid_rect.contains(pos) {
        return None;
    }

    let edge = 26.0;
    if pos.x - grid_rect.left() < edge {
        return Some(SnapTarget {
            target_pane_id: None,
            position: SnapPosition::WorkspaceLeft,
            rect: Rect::from_min_max(
                grid_rect.min,
                Pos2::new(grid_rect.center().x, grid_rect.bottom()),
            ),
        });
    }
    if grid_rect.right() - pos.x < edge {
        return Some(SnapTarget {
            target_pane_id: None,
            position: SnapPosition::WorkspaceRight,
            rect: Rect::from_min_max(
                Pos2::new(grid_rect.center().x, grid_rect.top()),
                grid_rect.max,
            ),
        });
    }
    if pos.y - grid_rect.top() < edge {
        return Some(SnapTarget {
            target_pane_id: None,
            position: SnapPosition::WorkspaceTop,
            rect: Rect::from_min_max(
                grid_rect.min,
                Pos2::new(grid_rect.right(), grid_rect.center().y),
            ),
        });
    }
    if grid_rect.bottom() - pos.y < edge {
        return Some(SnapTarget {
            target_pane_id: None,
            position: SnapPosition::WorkspaceBottom,
            rect: Rect::from_min_max(
                Pos2::new(grid_rect.left(), grid_rect.center().y),
                grid_rect.max,
            ),
        });
    }

    for (pid, r) in tiled_rects {
        if pid == src_id || !r.contains(pos) {
            continue;
        }
        let rx = (pos.x - r.left()) / r.width().max(1.0);
        let ry = (pos.y - r.top()) / r.height().max(1.0);

        let (position, preview) = if rx < 0.25 {
            (
                SnapPosition::Left,
                Rect::from_min_max(r.min, Pos2::new(r.center().x, r.bottom())),
            )
        } else if rx > 0.75 {
            (
                SnapPosition::Right,
                Rect::from_min_max(Pos2::new(r.center().x, r.top()), r.max),
            )
        } else if ry < 0.25 {
            (
                SnapPosition::Top,
                Rect::from_min_max(r.min, Pos2::new(r.right(), r.center().y)),
            )
        } else if ry > 0.75 {
            (
                SnapPosition::Bottom,
                Rect::from_min_max(Pos2::new(r.left(), r.center().y), r.max),
            )
        } else {
            (SnapPosition::Swap, *r)
        };

        return Some(SnapTarget {
            target_pane_id: Some(pid.clone()),
            position,
            rect: preview,
        });
    }

    None
}

fn render_empty_launchpad(
    ui: &mut Ui,
    rect: Rect,
    detected_agents: &[AgentInfo],
) -> GridAction {
    let mut action = GridAction::None;
    let p = palette();

    let card_w = 820.0_f32.min((rect.width() - 16.0).max(rect.width().min(120.0)));
    let card_h = 680.0_f32.min((rect.height() - 12.0).max(rect.height().min(100.0)));
    let center_rect = Rect::from_center_size(rect.center(), Vec2::new(card_w, card_h));
    let cols: usize = if card_w >= 540.0 {
        4
    } else if card_w >= 360.0 {
        2
    } else {
        1
    };
    let vertical_squads = card_w < 460.0;
    let pad_x: i8 = if card_w < 460.0 {
        12
    } else if card_w < 680.0 {
        16
    } else {
        22
    };
    let pad_y: i8 = if card_h < 500.0 { 10 } else { 14 };
    let compact_cards = cols == 4 && card_w < 700.0;

    let all_launch_agents: [AgentType; 8] = [
        AgentType::ALL_AGENTS[0],
        AgentType::ALL_AGENTS[1],
        AgentType::ALL_AGENTS[2],
        AgentType::ALL_AGENTS[3],
        AgentType::ALL_AGENTS[4],
        AgentType::ALL_AGENTS[5],
        AgentType::ALL_AGENTS[6],
        AgentType::Custom,
    ];

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("empty_launchpad_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, border_muted()))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(pad_x, pad_y))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui_icon(
                                    ui,
                                    Icon::Logo,
                                    if compact_cards { 20.0 } else { 24.0 },
                                    p.accent_primary,
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("Command Your Agent Fleet")
                                        .color(p.fg_primary)
                                        .size(if compact_cards { 16.5 } else { 18.5 })
                                        .strong(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            "Launch a single CLI agent, deploy a multi-agent squad preset, or dispatch briefs from the Board.",
                                        )
                                        .color(p.fg_muted)
                                        .size(if compact_cards { 11.0 } else { 12.0 }),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(if compact_cards { 6.0 } else { 9.0 });

                                // 1. All 7 AI CLIs + System Shell Quick Launch Grid (4×2 / 2×4 / 1×8)
                                let grid_spacing = if compact_cards { 7.0 } else { 9.0 };
                                let inner_w = (card_w - (pad_x as f32) * 2.0 - 4.0).max(160.0);
                                let btn_w = ((inner_w - grid_spacing * (cols.saturating_sub(1) as f32))
                                    / cols as f32)
                                    .max(96.0);
                                let card_pad_x: i8 = if compact_cards { 8 } else { 10 };
                                let card_pad_y: i8 = if compact_cards { 6 } else { 8 };

                                egui::Grid::new("launchpad_single_agents")
                                    .num_columns(cols)
                                    .spacing(Vec2::splat(grid_spacing))
                                    .show(ui, |ui| {
                                        for (idx, &agent) in all_launch_agents.iter().enumerate() {
                                            let is_det = agent == AgentType::Custom
                                                || detected_agents
                                                    .iter()
                                                    .find(|a| a.id == agent)
                                                    .map(|a| a.detected)
                                                    .unwrap_or(false);
                                            let resp = egui::Frame::new()
                                                .fill(p.bg_card)
                                                .stroke(Stroke::new(1.0, border_subtle()))
                                                .corner_radius(CornerRadius::same(10))
                                                .inner_margin(Margin::symmetric(
                                                    card_pad_x,
                                                    card_pad_y,
                                                ))
                                                .show(ui, |ui| {
                                                    ui.set_width(
                                                        (btn_w - (card_pad_x as f32) * 2.0)
                                                            .max(72.0),
                                                    );
                                                    ui.set_min_height(if compact_cards {
                                                        46.0
                                                    } else {
                                                        54.0
                                                    });
                                                    ui.vertical(|ui| {
                                                        let card_inner_w = (btn_w - (card_pad_x as f32) * 2.0).max(72.0);
                                                        let badge_reserve = if btn_w >= 165.0 { 52.0 } else { 16.0 };
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x = 4.0;
                                                            ui.allocate_ui_with_layout(
                                                                Vec2::new(
                                                                    (card_inner_w - badge_reserve).max(36.0),
                                                                    18.0,
                                                                ),
                                                                egui::Layout::left_to_right(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                                    ui_icon(
                                                                        ui,
                                                                        Icon::Terminal,
                                                                        if compact_cards {
                                                                            11.5
                                                                        } else {
                                                                            13.0
                                                                        },
                                                                        agent.accent_color(),
                                                                    );
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(
                                                                                agent.display_name(),
                                                                            )
                                                                            .color(p.fg_primary)
                                                                            .size(if compact_cards {
                                                                                11.2
                                                                            } else {
                                                                                12.5
                                                                            })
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
                                                                    let (badge, col) =
                                                                        if agent == AgentType::Custom {
                                                                            if btn_w >= 165.0 {
                                                                                ("● Native", p.fg_secondary)
                                                                            } else {
                                                                                ("●", p.fg_secondary)
                                                                            }
                                                                        } else if is_det {
                                                                            if btn_w >= 165.0 {
                                                                                ("● Ready", p.status_working)
                                                                            } else {
                                                                                ("●", p.status_working)
                                                                            }
                                                                        } else if btn_w >= 165.0 {
                                                                            ("○ Shell", p.fg_dim)
                                                                        } else {
                                                                            ("○", p.fg_dim)
                                                                        };
                                                                    ui.label(
                                                                        RichText::new(badge)
                                                                            .color(col)
                                                                            .monospace()
                                                                            .size(9.5),
                                                                    );
                                                                },
                                                            );
                                                        });
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(agent.description())
                                                                    .color(p.fg_muted)
                                                                    .size(if compact_cards {
                                                                        9.5
                                                                    } else {
                                                                        10.5
                                                                    }),
                                                            )
                                                            .wrap()
                                                            .selectable(false),
                                                        );
                                                    });
                                                })
                                                .response
                                                .interact(Sense::click());

                                            if resp.hovered() {
                                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            if resp.clicked() {
                                                action = GridAction::QuickLaunch(agent);
                                            }
                                            if cols == 1 || (idx + 1) % cols == 0 {
                                                ui.end_row();
                                            }
                                        }
                                    });

                                ui.add_space(if compact_cards { 6.0 } else { 9.0 });

                                // 2. BridgeMind 1-Click Squad Presets Strip
                                ui.horizontal(|ui| {
                                    ui_icon(ui, Icon::Bolt, 12.0, p.accent_primary);
                                    ui.label(
                                        RichText::new("1-CLICK SQUAD TOPOLOGIES")
                                            .color(p.fg_muted)
                                            .monospace()
                                            .size(10.0)
                                            .strong(),
                                    );
                                });
                                ui.add_space(4.0);

                                let presets = [
                                    SquadPreset::PairAgyClaude,
                                    SquadPreset::TriadFullStack,
                                    SquadPreset::QuadSwarm,
                                ];
                                let mut render_squad_card = |ui: &mut Ui, preset: SquadPreset, w: f32| {
                                    let r = egui::Frame::new()
                                        .fill(p.bg_base)
                                        .stroke(Stroke::new(1.0, border_subtle()))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(9, 6))
                                        .show(ui, |ui| {
                                            ui.set_width((w - 18.0).max(60.0));
                                            ui.set_min_height(if compact_cards { 46.0 } else { 52.0 });
                                            ui.label(
                                                RichText::new(preset.title())
                                                    .color(p.accent_primary)
                                                    .size(if compact_cards { 11.0 } else { 11.5 })
                                                    .strong(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(preset.subtitle())
                                                        .color(p.fg_muted)
                                                        .size(9.5),
                                                )
                                                .wrap(),
                                            );
                                        })
                                        .response
                                        .interact(Sense::click());
                                    if r.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if r.clicked() {
                                        action = GridAction::LaunchSquad(preset);
                                    }
                                };

                                if vertical_squads {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 6.0;
                                        for preset in presets {
                                            render_squad_card(ui, preset, inner_w);
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let w = ((inner_w - 16.0) / 3.0).max(80.0);
                                        for preset in presets {
                                            render_squad_card(ui, preset, w);
                                        }
                                    });
                                }

                                ui.add_space(if compact_cards { 6.0 } else { 9.0 });
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    let adv = egui::Button::new(
                                        RichText::new("+ Custom Session & Worktree... (Alt+N)")
                                            .color(p.fg_on_accent)
                                            .strong(),
                                    )
                                    .fill(p.accent_primary);
                                    if ui.add(adv).clicked() {
                                        action = GridAction::OpenLauncher;
                                    }

                                    if ui.button("Native Shell").clicked() {
                                        action = GridAction::QuickLaunch(AgentType::Custom);
                                    }

                                    if ui.button("New Project Wizard (Alt+O)").clicked() {
                                        action = GridAction::OpenNewProject;
                                    }
                                });
                            });
                        });
                });
            });
    });

    action
}
