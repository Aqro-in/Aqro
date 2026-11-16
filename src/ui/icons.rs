use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::theme::{palette, with_alpha};
use crate::types::AgentActivityState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Icon {
    Logo,
    Terminal,
    CodeGrid,
    KanbanBoard,
    ThreadView,
    Search,
    Plus,
    Folder,
    FolderPlus,
    GitBranch,
    Worktree,
    Sparkles,
    Layers,
    Users,
    Broadcast,
    Scratchpad,
    SplitH,
    SplitV,
    Maximize,
    Restore,
    FloatWindow,
    Equalize,
    Rotate,
    Check,
    Close,
    Minimize,
    Palette,
    Bolt,
    Help,
    External,
}

fn paint_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_rad: f32,
    end_rad: f32,
    steps: usize,
    stroke: Stroke,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let ang = start_rad + (end_rad - start_rad) * t;
        pts.push(Pos2::new(
            center.x + radius * ang.cos(),
            center.y + radius * ang.sin(),
        ));
    }
    painter.add(egui::Shape::line(pts, stroke));
}

/// Paints razor-sharp anti-aliased geometric vector icons directly on the GPU
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let r = s * 0.42;
    let sw = (s * 0.115).clamp(1.2, 1.8);
    let stroke = Stroke::new(sw, color);

    match icon {
        Icon::Logo => {
            let p1 = Pos2::new(c.x - r * 0.75, c.y - r * 0.55);
            let p2 = Pos2::new(c.x - r * 0.10, c.y);
            let p3 = Pos2::new(c.x - r * 0.75, c.y + r * 0.55);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.08, c.y + r * 0.55),
                    Pos2::new(c.x + r * 0.80, c.y + r * 0.55),
                ],
                stroke,
            );
        }
        Icon::Terminal => {
            let box_r = Rect::from_center_size(c, Vec2::new(r * 2.0, r * 1.65));
            painter.rect_stroke(box_r, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.5, c.y - r * 0.28),
                    Pos2::new(c.x - r * 0.1, c.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.1, c.y),
                    Pos2::new(c.x - r * 0.5, c.y + r * 0.28),
                ],
                stroke,
            );
        }
        Icon::CodeGrid => {
            let box_r = Rect::from_center_size(c, Vec2::new(r * 1.9, r * 1.7));
            painter.rect_stroke(box_r, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(c.x, box_r.top()), Pos2::new(c.x, box_r.bottom())],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y), Pos2::new(box_r.right(), c.y)],
                stroke,
            );
        }
        Icon::KanbanBoard => {
            let w = r * 0.46;
            let left_col = Rect::from_min_size(
                Pos2::new(c.x - r * 0.92, c.y - r * 0.8),
                Vec2::new(w, r * 1.6),
            );
            let mid_col = Rect::from_min_size(
                Pos2::new(c.x - w * 0.5, c.y - r * 0.8),
                Vec2::new(w, r * 1.15),
            );
            let right_col = Rect::from_min_size(
                Pos2::new(c.x + r * 0.92 - w, c.y - r * 0.8),
                Vec2::new(w, r * 1.4),
            );
            for col in [left_col, mid_col, right_col] {
                painter.rect_stroke(col, egui::CornerRadius::same(1), stroke, StrokeKind::Inside);
            }
        }
        Icon::ThreadView => {
            for (i, len_k) in [(-0.55_f32, 1.7_f32), (0.0, 1.25), (0.55, 1.55)] {
                let y = c.y + r * i;
                painter.line_segment(
                    [
                        Pos2::new(c.x - r * 0.85, y),
                        Pos2::new(c.x - r * 0.85 + r * len_k, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Search => {
            let cc = Pos2::new(c.x - r * 0.16, c.y - r * 0.16);
            painter.circle_stroke(cc, r * 0.58, stroke);
            painter.line_segment(
                [
                    Pos2::new(cc.x + r * 0.41, cc.y + r * 0.41),
                    Pos2::new(c.x + r * 0.82, c.y + r * 0.82),
                ],
                stroke,
            );
        }
        Icon::Plus => {
            painter.line_segment([Pos2::new(c.x - r * 0.7, c.y), Pos2::new(c.x + r * 0.7, c.y)], stroke);
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.7), Pos2::new(c.x, c.y + r * 0.7)], stroke);
        }
        Icon::Folder | Icon::FolderPlus => {
            // Crisp single-outline folder silhouette with top-left tab
            let pts = vec![
                Pos2::new(c.x - r * 0.90, c.y - r * 0.72),
                Pos2::new(c.x - r * 0.22, c.y - r * 0.72),
                Pos2::new(c.x - r * 0.02, c.y - r * 0.44),
                Pos2::new(c.x + r * 0.90, c.y - r * 0.44),
                Pos2::new(c.x + r * 0.90, c.y + r * 0.74),
                Pos2::new(c.x - r * 0.90, c.y + r * 0.74),
                Pos2::new(c.x - r * 0.90, c.y - r * 0.72),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            if icon == Icon::FolderPlus {
                let pc = Pos2::new(c.x, c.y + r * 0.16);
                painter.line_segment([Pos2::new(pc.x - r * 0.28, pc.y), Pos2::new(pc.x + r * 0.28, pc.y)], stroke);
                painter.line_segment([Pos2::new(pc.x, pc.y - r * 0.28), Pos2::new(pc.x, pc.y + r * 0.28)], stroke);
            }
        }
        Icon::GitBranch | Icon::Worktree => {
            let top_l = Pos2::new(c.x - r * 0.45, c.y - r * 0.62);
            let bot_l = Pos2::new(c.x - r * 0.45, c.y + r * 0.62);
            let top_r = Pos2::new(c.x + r * 0.52, c.y - r * 0.32);
            painter.circle_stroke(top_l, r * 0.24, stroke);
            painter.circle_stroke(bot_l, r * 0.24, stroke);
            painter.circle_stroke(top_r, r * 0.24, stroke);
            painter.line_segment(
                [Pos2::new(top_l.x, top_l.y + r * 0.24), Pos2::new(bot_l.x, bot_l.y - r * 0.24)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(bot_l.x, c.y + r * 0.12), Pos2::new(top_r.x, top_r.y + r * 0.24)],
                stroke,
            );
        }
        Icon::Sparkles => {
            painter.line_segment([Pos2::new(c.x, c.y - r * 0.85), Pos2::new(c.x, c.y + r * 0.85)], stroke);
            painter.line_segment([Pos2::new(c.x - r * 0.85, c.y), Pos2::new(c.x + r * 0.85, c.y)], stroke);
            painter.line_segment(
                [Pos2::new(c.x - r * 0.42, c.y - r * 0.42), Pos2::new(c.x + r * 0.42, c.y + r * 0.42)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x + r * 0.42, c.y - r * 0.42), Pos2::new(c.x - r * 0.42, c.y + r * 0.42)],
                stroke,
            );
        }
        Icon::Layers => {
            let pts = [
                Pos2::new(c.x, c.y - r * 0.75),
                Pos2::new(c.x + r * 0.85, c.y - r * 0.25),
                Pos2::new(c.x, c.y + r * 0.25),
                Pos2::new(c.x - r * 0.85, c.y - r * 0.25),
            ];
            for i in 0..4 {
                painter.line_segment([pts[i], pts[(i + 1) % 4]], stroke);
            }
            painter.line_segment(
                [Pos2::new(c.x - r * 0.85, c.y + r * 0.25), Pos2::new(c.x, c.y + r * 0.75)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y + r * 0.75), Pos2::new(c.x + r * 0.85, c.y + r * 0.25)],
                stroke,
            );
        }
        Icon::Users => {
            // Primary person head + curved shoulder arc + secondary companion
            painter.circle_stroke(Pos2::new(c.x - r * 0.20, c.y - r * 0.34), r * 0.34, stroke);
            paint_arc(
                painter,
                Pos2::new(c.x - r * 0.20, c.y + r * 0.82),
                r * 0.64,
                std::f32::consts::PI * 1.12,
                std::f32::consts::PI * 1.88,
                10,
                stroke,
            );
            painter.circle_stroke(Pos2::new(c.x + r * 0.48, c.y - r * 0.26), r * 0.24, stroke);
            paint_arc(
                painter,
                Pos2::new(c.x + r * 0.48, c.y + r * 0.78),
                r * 0.44,
                std::f32::consts::PI * 1.25,
                std::f32::consts::PI * 1.92,
                8,
                stroke,
            );
        }
        Icon::Broadcast => {
            painter.circle_filled(c, r * 0.22, color);
            painter.circle_stroke(c, r * 0.56, stroke);
            painter.circle_stroke(c, r * 0.88, Stroke::new(sw * 0.85, with_alpha(color, 160)));
        }
        Icon::Scratchpad => {
            let doc = Rect::from_center_size(c, Vec2::new(r * 1.5, r * 1.85));
            painter.rect_stroke(doc, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            for dy in [-0.35_f32, 0.05, 0.42] {
                painter.line_segment(
                    [
                        Pos2::new(doc.left() + r * 0.3, c.y + r * dy),
                        Pos2::new(doc.right() - r * 0.3, c.y + r * dy),
                    ],
                    stroke,
                );
            }
        }
        Icon::SplitH => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.8, r * 1.6));
            painter.rect_stroke(b, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([Pos2::new(c.x, b.top()), Pos2::new(c.x, b.bottom())], stroke);
        }
        Icon::SplitV => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.8, r * 1.6));
            painter.rect_stroke(b, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([Pos2::new(b.left(), c.y), Pos2::new(b.right(), c.y)], stroke);
        }
        Icon::Maximize => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.6, r * 1.6));
            painter.rect_stroke(b, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        Icon::Restore => {
            let b1 = Rect::from_center_size(
                Pos2::new(c.x - r * 0.18, c.y + r * 0.18),
                Vec2::new(r * 1.35, r * 1.25),
            );
            let b2 = Rect::from_center_size(
                Pos2::new(c.x + r * 0.22, c.y - r * 0.22),
                Vec2::new(r * 1.35, r * 1.25),
            );
            painter.rect_stroke(
                b2,
                egui::CornerRadius::same(2),
                Stroke::new(sw * 0.85, with_alpha(color, 160)),
                StrokeKind::Inside,
            );
            painter.rect_filled(b1, egui::CornerRadius::same(2), palette().bg_card);
            painter.rect_stroke(b1, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        Icon::FloatWindow => {
            // Picture-in-picture detached window icon
            let outer = Rect::from_center_size(c, Vec2::new(r * 1.8, r * 1.55));
            painter.rect_stroke(outer, egui::CornerRadius::same(2), stroke, StrokeKind::Inside);
            let pip = Rect::from_min_max(
                Pos2::new(c.x + r * 0.05, c.y - r * 0.05),
                Pos2::new(outer.right() - r * 0.20, outer.bottom() - r * 0.20),
            );
            painter.rect_filled(pip, egui::CornerRadius::same(1), color);
        }
        Icon::Equalize => {
            for dx in [-0.45_f32, 0.45] {
                painter.line_segment(
                    [
                        Pos2::new(c.x + r * dx, c.y - r * 0.75),
                        Pos2::new(c.x + r * dx, c.y + r * 0.75),
                    ],
                    stroke,
                );
            }
        }
        Icon::Rotate => {
            // Open 290-degree arc + crisp arrowhead at tip
            let rad = r * 0.70;
            let start = -std::f32::consts::FRAC_PI_4;
            let end = start + std::f32::consts::PI * 1.58;
            paint_arc(painter, c, rad, start, end, 16, stroke);
            let tip = Pos2::new(c.x + rad * start.cos(), c.y + rad * start.sin());
            painter.line_segment([tip, Pos2::new(tip.x - r * 0.36, tip.y - r * 0.06)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.05, tip.y - r * 0.38)], stroke);
        }
        Icon::Check => {
            let p1 = Pos2::new(c.x - r * 0.65, c.y + r * 0.05);
            let p2 = Pos2::new(c.x - r * 0.15, c.y + r * 0.55);
            let p3 = Pos2::new(c.x + r * 0.72, c.y - r * 0.48);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
        }
        Icon::Close => {
            let d = r * 0.62;
            painter.line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], stroke);
            painter.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], stroke);
        }
        Icon::Minimize => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.65, c.y), Pos2::new(c.x + r * 0.65, c.y)],
                stroke,
            );
        }
        Icon::Palette => {
            painter.circle_stroke(c, r * 0.76, stroke);
            painter.circle_filled(Pos2::new(c.x - r * 0.25, c.y - r * 0.2), r * 0.16, color);
            painter.circle_filled(Pos2::new(c.x + r * 0.26, c.y - r * 0.15), r * 0.16, color);
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.28), r * 0.16, color);
        }
        Icon::Bolt => {
            // Closed lightning bolt polygon
            let pts = vec![
                Pos2::new(c.x + r * 0.14, c.y - r * 0.86),
                Pos2::new(c.x - r * 0.54, c.y + r * 0.06),
                Pos2::new(c.x + r * 0.04, c.y + r * 0.06),
                Pos2::new(c.x - r * 0.14, c.y + r * 0.86),
                Pos2::new(c.x + r * 0.54, c.y - r * 0.06),
                Pos2::new(c.x - r * 0.04, c.y - r * 0.06),
                Pos2::new(c.x + r * 0.14, c.y - r * 0.86),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Help => {
            // Pure geometric '?' circle + hook + stem + dot (font-independent, zero glyph overflow)
            painter.circle_stroke(c, r * 0.82, stroke);
            paint_arc(
                painter,
                Pos2::new(c.x, c.y - r * 0.22),
                r * 0.24,
                std::f32::consts::PI * 1.05,
                std::f32::consts::PI * 2.22,
                10,
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.18, c.y - r * 0.06),
                    Pos2::new(c.x, c.y + r * 0.16),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.44), sw * 0.72, color);
        }
        Icon::External => {
            let p1 = Pos2::new(c.x - r * 0.55, c.y + r * 0.55);
            let p2 = Pos2::new(c.x + r * 0.55, c.y - r * 0.55);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([Pos2::new(c.x - r * 0.05, p2.y), p2], stroke);
            painter.line_segment([Pos2::new(p2.x, c.y + r * 0.05), p2], stroke);
        }
    }
}

/// Renders an inline icon widget inside horizontal layouts
pub fn ui_icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_icon(ui.painter(), rect, icon, color);
    }
    resp
}

/// Sleek Apple-grade icon button with smooth hover surface & pointer cursor
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, color: Color32, tooltip: &str) -> bool {
    let p = palette();
    let pad = 6.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size + pad * 2.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter().rect(
                rect,
                egui::CornerRadius::same(6),
                p.bg_hover,
                Stroke::new(1.0, with_alpha(p.accent_primary, 80)),
                StrokeKind::Inside,
            );
        }
        let icon_col = if resp.hovered() { p.fg_primary } else { color };
        paint_icon(ui.painter(), rect.shrink(pad), icon, icon_col);
    }
    let resp = if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    };
    resp.clicked()
}

/// Herdr-inspired Animated Status Orb (`Working` pulse, `NeedsYou` beacon, `Done` glow, `Idle` dot)
pub fn ui_status_orb(ui: &mut Ui, state: AgentActivityState) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let c = rect.center();
    let col = state.color();
    let t = ui.input(|i| i.time) as f32;

    match state {
        AgentActivityState::Working => {
            let phase = ((t * 3.8).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            let halo_r = 3.2 + phase * 2.8;
            let halo_a = ((1.0 - phase) * 110.0) as u8;
            ui.painter()
                .circle_filled(c, halo_r, with_alpha(col, halo_a));
            ui.painter().circle_filled(c, 3.0, col);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
        }
        AgentActivityState::NeedsYou => {
            let phase = ((t * 5.2).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            ui.painter()
                .circle_filled(c, 5.4, with_alpha(col, (50.0 + phase * 90.0) as u8));
            ui.painter().circle_filled(c, 3.4, col);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
        }
        AgentActivityState::Done => {
            ui.painter().circle_filled(c, 4.6, with_alpha(col, 50));
            ui.painter().circle_filled(c, 3.0, col);
        }
        AgentActivityState::Idle => {
            ui.painter()
                .circle_stroke(c, 2.8, Stroke::new(1.2, with_alpha(col, 200)));
        }
        AgentActivityState::Exited(_) => {
            ui.painter().circle_filled(c, 3.0, col);
        }
    }
}
