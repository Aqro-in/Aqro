use egui::{
    CornerRadius, CursorIcon, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use std::collections::HashMap;

use crate::managers::pty::PtyManager;
use crate::theme::{border_muted, border_subtle, draw_box, draw_elevated_card, palette, with_alpha};
use crate::types::{
    AgentActivityState, AgentInfo, AgentType, LayoutNode, PaneRect, PaneState, SnapPosition,
    SnapTarget, SplitDirection, SquadPreset, Workspace,
};
use crate::ui::icons::{icon_button, ui_icon, ui_status_orb, Icon};
use crate::ui::terminal_view::{render_terminal_pane, PaneUiState, TerminalAction};

#[derive(Default, Clone)]
pub struct DragSnapState {
    pub dragged_pane_id: Option<String>,
    pub start_pos: Pos2,
    pub is_dragging: bool,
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
        let pad_rect = grid_rect.shrink(6.0_f32.min(grid_rect.width() * 0.1));
        if let Some(act) = render_pane_chrome_and_terminal(
            ui,
            pad_rect,
            max_pane,
            true,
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
            &mut tiled_rects,
            &mut action,
        );
    }

    // Floating Windows Layer (panic-safe clamping on arbitrarily small viewports)
    for fp in floating_panes {
        let max_w = (grid_rect.width() - 12.0).max(120.0);
        let max_h = (grid_rect.height() - 12.0).max(90.0);
        let fw = safe_clamp(fp.floating_rect.width, 280.0_f32.min(max_w), max_w);
        let fh = safe_clamp(fp.floating_rect.height, 180.0_f32.min(max_h), max_h);
        let fx = safe_clamp(
            grid_rect.left() + fp.floating_rect.x,
            grid_rect.left(),
            (grid_rect.right() - 140.0).max(grid_rect.left()),
        );
        let fy = safe_clamp(
            grid_rect.top() + fp.floating_rect.y,
            grid_rect.top(),
            (grid_rect.bottom() - 90.0).max(grid_rect.top()),
        );
        let frect = Rect::from_min_size(Pos2::new(fx, fy), Vec2::new(fw, fh));

        let is_active = ws.active_pane_id.as_deref() == Some(&fp.id);
        if let Some(act) = render_floating_pane(
            ui,
            grid_rect,
            frect,
            fp,
            is_active,
            pty_mgr,
            capture_keyboard,
            pane_ui,
            drag_state,
        ) {
            action = act;
        }
    }

    // Interactive Drag-to-Snap Overlay
    if let Some(src_id) = drag_state.dragged_pane_id.clone() {
        let ptr_pos = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());

        if let Some(pos) = ptr_pos {
            if !drag_state.is_dragging && pos.distance(drag_state.start_pos) > 7.0 {
                drag_state.is_dragging = true;
            }
        }

        let mut snap: Option<SnapTarget> = None;
        if drag_state.is_dragging {
            if let Some(pos) = ptr_pos {
                snap = compute_snap_target(pos, padded_grid, &tiled_rects, &src_id);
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

        if released {
            if drag_state.is_dragging {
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
            let (first_rect, handle_rect, second_rect) = if is_horiz {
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
                (r1, hr, r2)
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
                (r1, hr, r2)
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
                tiled_rects,
                out_action,
            );

            let split_resp =
                ui.interact(handle_rect, ui.id().with(("split_div", id)), Sense::drag());
            if split_resp.hovered() || split_resp.dragged() {
                ui.ctx().set_cursor_icon(if is_horiz {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
            }
            if split_resp.dragged() {
                if let Some(pos) = split_resp.interact_pointer_pos() {
                    let new_ratio = if is_horiz {
                        (pos.x - rect.left()) / rect.width().max(1.0)
                    } else {
                        (pos.y - rect.top()) / rect.height().max(1.0)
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
                            Pos2::new(cx, (handle_rect.bottom() - 6.0).max(handle_rect.top() + 6.0)),
                        ],
                        Stroke::new(2.0, p.accent_primary),
                    );
                } else {
                    let cy = handle_rect.center().y;
                    painter.line_segment(
                        [
                            Pos2::new(handle_rect.left() + 6.0, cy),
                            Pos2::new((handle_rect.right() - 6.0).max(handle_rect.left() + 6.0), cy),
                        ],
                        Stroke::new(2.0, p.accent_primary),
                    );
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
                tiled_rects,
                out_action,
            );
        }
    }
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

    let sess_opt = pty_mgr.get(&pane.session_id);
    if is_active {
        if let Some(ref s) = sess_opt {
            s.mark_reviewed();
        }
    }
    let activity = sess_opt
        .as_ref()
        .map(|s| s.activity_state(is_active))
        .unwrap_or(AgentActivityState::Idle);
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

    let show_split_btns = header_rect.width() >= 210.0;
    let btn_reserve = if show_split_btns { 128.0 } else { 56.0 };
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
    if drag_resp.clicked() {
        action = Some(GridAction::FocusPane(pane.id.clone()));
    }
    if drag_resp.double_clicked() {
        action = Some(GridAction::ToggleMaximize(pane.id.clone()));
    }
    if drag_resp.drag_started() {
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

    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(7.0, 2.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui_status_orb(ui, activity);
                let label_txt = if compact_hdr {
                    pane.agent.short_badge()
                } else {
                    pane.agent.display_name()
                };
                ui.label(
                    RichText::new(label_txt)
                        .color(if is_active {
                            p.fg_primary
                        } else {
                            p.fg_secondary
                        })
                        .size(11.5)
                        .strong(),
                );
                if is_fallback && !compact_hdr {
                    ui.label(
                        RichText::new("(shell)")
                            .color(p.status_needs_you)
                            .size(10.0),
                    );
                }
                if !compact_hdr {
                    if let Some(alias) = &pane.profile_alias {
                        ui.label(
                            RichText::new(format!("· {alias}"))
                                .color(p.accent_secondary)
                                .size(10.5),
                        );
                    }
                    if let Some(ref wt) = pane.worktree_branch {
                        ui_icon(ui, Icon::Worktree, 10.5, p.accent_primary);
                        ui.label(
                            RichText::new(wt)
                                .color(p.accent_primary)
                                .monospace()
                                .size(10.0),
                        );
                    } else if header_rect.width() >= 310.0 {
                        ui.label(
                            RichText::new(format!("— {short_cwd}"))
                                .color(p.fg_muted)
                                .monospace()
                                .size(10.5),
                        );
                    }
                }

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

    if let Some(sess) = sess_opt {
        match render_terminal_pane(
            ui,
            body_rect,
            &sess,
            pane.font_size,
            is_active,
            capture_keyboard,
            pane_ui,
            &pane.id,
        ) {
            TerminalAction::None => {}
            TerminalAction::Focus => {
                if !is_active {
                    action = Some(GridAction::FocusPane(pane.id.clone()));
                }
            }
            TerminalAction::Restart => {
                action = Some(GridAction::RestartPane(pane.id.clone()));
            }
            TerminalAction::ZoomDelta(d) => {
                action = Some(GridAction::ZoomPane(pane.id.clone(), d));
            }
        }
    }

    // Herdr Floating Overlay Quick-Approve Bar (zero impact on PTY dimensions!)
    if activity == AgentActivityState::NeedsYou && body_rect.height() > 36.0 {
        let overlay_rect = Rect::from_min_max(
            Pos2::new(body_rect.left() + 6.0, body_rect.top() + 4.0),
            Pos2::new(
                (body_rect.right() - 6.0).max(body_rect.left() + 8.0),
                (body_rect.top() + 30.0).min(body_rect.bottom() - 2.0),
            ),
        );
        ui.painter_at(overlay_rect).rect(
            overlay_rect,
            CornerRadius::same(6),
            with_alpha(p.bg_card, 238),
            Stroke::new(1.0, p.status_needs_you),
            egui::StrokeKind::Inside,
        );
        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(overlay_rect.shrink2(Vec2::new(8.0, 2.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    if overlay_rect.width() > 260.0 {
                        ui.label(
                            RichText::new("▲ Confirmation needed")
                                .color(p.status_needs_you)
                                .size(11.0)
                                .strong(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("↵").on_hover_text("Send Enter").clicked() {
                            action = Some(GridAction::QuickReply {
                                session_id: pane.session_id.clone(),
                                bytes: b"\r".to_vec(),
                            });
                        }
                        if ui.small_button("✕ n").on_hover_text("Deny (n)").clicked() {
                            action = Some(GridAction::QuickReply {
                                session_id: pane.session_id.clone(),
                                bytes: b"n\r".to_vec(),
                            });
                        }
                        if ui
                            .small_button(
                                RichText::new("✓ Approve (y)")
                                    .color(p.status_working)
                                    .strong(),
                            )
                            .clicked()
                        {
                            action = Some(GridAction::QuickReply {
                                session_id: pane.session_id.clone(),
                                bytes: b"y\r".to_vec(),
                            });
                        }
                    });
                });
            },
        );
    }

    if is_dragged {
        ui.painter_at(rect)
            .rect_filled(rect, CornerRadius::same(10), with_alpha(p.bg_base, 130));
    }

    action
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

    let painter = ui.painter_at(frect);
    draw_elevated_card(
        &painter,
        frect,
        11,
        p.bg_surface,
        Stroke::new(
            1.4,
            if is_active {
                p.accent_primary
            } else {
                border_muted()
            },
        ),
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

    painter.rect_filled(header_rect, CornerRadius::same(10), p.bg_card);

    let move_zone = Rect::from_min_max(
        header_rect.min,
        Pos2::new(
            (header_rect.right() - 130.0).max(header_rect.left() + 20.0),
            header_rect.bottom(),
        ),
    );
    let move_resp = ui.interact(
        move_zone,
        ui.id().with(("float_move", &pane.id)),
        Sense::click_and_drag(),
    );
    if move_resp.clicked() || move_resp.drag_started() {
        action = Some(GridAction::FocusPane(pane.id.clone()));
    }
    if move_resp.dragged() {
        let d = move_resp.drag_delta();
        let mut r = pane.floating_rect;
        r.x = safe_clamp(r.x + d.x, 0.0, (grid_rect.width() - 160.0).max(0.0));
        r.y = safe_clamp(r.y + d.y, 0.0, (grid_rect.height() - 80.0).max(0.0));
        action = Some(GridAction::UpdateFloatRect(pane.id.clone(), r));
    }

    ui.allocate_new_ui(
        egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(10.0, 3.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui_icon(ui, Icon::FloatWindow, 12.0, p.accent_primary);
                ui.label(
                    RichText::new(format!("{} (Floating)", pane.agent.display_name()))
                        .color(p.fg_primary)
                        .size(12.0)
                        .strong(),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, 10.5, p.fg_muted, "Close") {
                        action = Some(GridAction::ClosePane(pane.id.clone()));
                    }
                    if ui
                        .small_button("Dock")
                        .on_hover_text("Dock into Tiling Grid (Alt+F)")
                        .clicked()
                    {
                        action = Some(GridAction::ToggleFloat(pane.id.clone()));
                    }
                    let snap_btn = ui.add(
                        egui::Label::new(RichText::new("Snap").color(p.accent_primary).small())
                            .sense(Sense::drag()),
                    );
                    if snap_btn.drag_started() {
                        if let Some(pos) = snap_btn.interact_pointer_pos() {
                            drag_state.dragged_pane_id = Some(pane.id.clone());
                            drag_state.start_pos = pos;
                            drag_state.is_dragging = true;
                        }
                    }
                });
            });
        },
    );

    if let Some(sess) = pty_mgr.get(&pane.session_id) {
        match render_terminal_pane(
            ui,
            body_rect,
            &sess,
            pane.font_size,
            is_active,
            capture_keyboard,
            pane_ui,
            &pane.id,
        ) {
            TerminalAction::Focus if !is_active => {
                action = Some(GridAction::FocusPane(pane.id.clone()));
            }
            TerminalAction::Restart => {
                action = Some(GridAction::RestartPane(pane.id.clone()));
            }
            TerminalAction::ZoomDelta(d) => {
                action = Some(GridAction::ZoomPane(pane.id.clone(), d));
            }
            _ => {}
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
        let max_w = (grid_rect.width() - 16.0).max(160.0);
        let max_h = (grid_rect.height() - 16.0).max(120.0);
        r.width = safe_clamp(r.width + d.x, 280.0_f32.min(max_w), max_w);
        r.height = safe_clamp(r.height + d.y, 180.0_f32.min(max_h), max_h);
        action = Some(GridAction::UpdateFloatRect(pane.id.clone(), r));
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

    let card_w = 620.0_f32.min((rect.width() - 28.0).max(260.0));
    let card_h = 468.0_f32.min((rect.height() - 20.0).max(220.0));
    let center_rect = Rect::from_center_size(rect.center(), Vec2::new(card_w, card_h));

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("empty_launchpad_scroll")
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, border_muted()))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(26, 22))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui_icon(ui, Icon::Logo, 26.0, p.accent_primary);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Command Your Agent Fleet")
                                        .color(p.fg_primary)
                                        .size(19.0)
                                        .strong(),
                                );
                                ui.label(
                                    RichText::new(
                                        "Launch a single CLI agent, deploy a multi-agent squad preset, or dispatch briefs from the Board.",
                                    )
                                    .color(p.fg_muted)
                                    .size(12.5),
                                );
                                ui.add_space(16.0);

                                // 1. Single Agent Quick Launch Grid with live CLI detection badges
                                egui::Grid::new("launchpad_single_agents")
                                    .num_columns(2)
                                    .spacing(Vec2::new(10.0, 10.0))
                                    .show(ui, |ui| {
                                        for (idx, &agent) in AgentType::ALL_AGENTS.iter().enumerate()
                                        {
                                            let is_det = detected_agents
                                                .iter()
                                                .find(|a| a.id == agent)
                                                .map(|a| a.detected)
                                                .unwrap_or(false);
                                            let btn_w = ((card_w - 72.0) * 0.5).max(110.0);
                                            let resp = egui::Frame::new()
                                                .fill(p.bg_card)
                                                .stroke(Stroke::new(1.0, border_subtle()))
                                                .corner_radius(CornerRadius::same(10))
                                                .inner_margin(Margin::symmetric(14, 10))
                                                .show(ui, |ui| {
                                                    ui.set_min_width((btn_w - 28.0).max(80.0));
                                                    ui.vertical(|ui| {
                                                        ui.horizontal(|ui| {
                                                            ui_icon(
                                                                ui,
                                                                Icon::Terminal,
                                                                13.5,
                                                                agent.accent_color(),
                                                            );
                                                            ui.label(
                                                                RichText::new(agent.display_name())
                                                                    .color(p.fg_primary)
                                                                    .size(13.0)
                                                                    .strong(),
                                                            );
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    let (badge, col) = if is_det {
                                                                        ("● Ready", p.status_working)
                                                                    } else {
                                                                        ("○ Shell", p.fg_dim)
                                                                    };
                                                                    ui.label(
                                                                        RichText::new(badge)
                                                                            .color(col)
                                                                            .monospace()
                                                                            .size(10.0),
                                                                    );
                                                                },
                                                            );
                                                        });
                                                        ui.label(
                                                            RichText::new(agent.description())
                                                                .color(p.fg_muted)
                                                                .size(11.0),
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
                                            if idx % 2 == 1 {
                                                ui.end_row();
                                            }
                                        }
                                    });

                                ui.add_space(14.0);

                                // 2. BridgeMind 1-Click Squad Presets Strip
                                ui.horizontal(|ui| {
                                    ui_icon(ui, Icon::Bolt, 12.5, p.accent_primary);
                                    ui.label(
                                        RichText::new("1-CLICK SQUAD TOPOLOGIES")
                                            .color(p.fg_muted)
                                            .monospace()
                                            .size(10.5)
                                            .strong(),
                                    );
                                });
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    for preset in [
                                        SquadPreset::PairAgyClaude,
                                        SquadPreset::TriadFullStack,
                                        SquadPreset::QuadSwarm,
                                    ] {
                                        let w = ((card_w - 80.0) / 3.0).max(80.0);
                                        let r = egui::Frame::new()
                                            .fill(p.bg_base)
                                            .stroke(Stroke::new(1.0, border_subtle()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::symmetric(10, 8))
                                            .show(ui, |ui| {
                                                ui.set_width((w - 20.0).max(60.0));
                                                ui.label(
                                                    RichText::new(preset.title())
                                                        .color(p.accent_primary)
                                                        .size(11.5)
                                                        .strong(),
                                                );
                                                ui.label(
                                                    RichText::new(preset.subtitle())
                                                        .color(p.fg_muted)
                                                        .size(10.0),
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
                                    }
                                });

                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    let adv = egui::Button::new(
                                        RichText::new("+ Custom Session & Worktree... (Alt+N)")
                                            .color(p.bg_base)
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
