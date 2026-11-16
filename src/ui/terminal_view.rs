use egui::{
    Color32, CornerRadius, Event, EventFilter, FontFamily, FontId, Key, Modifiers, Pos2, Rect,
    Sense, Stroke, Ui, Vec2,
};
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::Arc;

use crate::managers::pty::TerminalSession;
use crate::theme::{
    border_muted, border_subtle, draw_box, palette, vt100_color_to_egui, with_alpha, ThemePalette,
};

#[derive(Default, Clone)]
pub struct PaneUiState {
    pub search_open: bool,
    pub search_focus_requested: bool,
    pub search_query: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub current_match_idx: usize,
    pub selection_start: Option<(u16, u16)>,
    pub selection_end: Option<(u16, u16)>,
    pub is_selecting: bool,
    pub scroll_accum_px: f32,
    cached_regex_key: Option<(String, bool, bool, bool)>,
    cached_regex: Option<Result<Regex, String>>,
}

pub enum TerminalAction {
    None,
    Focus,
    Restart,
    ZoomDelta(f32),
}

pub fn terminal_canvas_id(pane_id: &str) -> egui::Id {
    egui::Id::new(("aqro_term_canvas_focus", pane_id))
}

pub fn render_terminal_pane(
    ui: &mut Ui,
    rect: Rect,
    session: &Arc<TerminalSession>,
    font_size: f32,
    is_active: bool,
    capture_keyboard: bool,
    pane_ui: &mut HashMap<String, PaneUiState>,
    pane_id: &str,
) -> TerminalAction {
    let mut action = TerminalAction::None;
    let state = pane_ui.entry(pane_id.to_string()).or_default();

    let p = palette();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, p.bg_terminal);

    let pad = 6.0_f32.min(rect.width() * 0.1).min(rect.height() * 0.1);
    let inner = rect.shrink(pad);
    if inner.width() < 20.0 || inner.height() < 14.0 {
        return action;
    }

    let font_id = FontId::new(font_size, FontFamily::Monospace);
    let (cell_w, cell_h) = ui.fonts(|f| {
        let w = f.glyph_width(&font_id, 'M').max(6.0);
        let h = (f.row_height(&font_id) * 1.15).max(12.0);
        (w, h)
    });

    let cols = ((inner.width() / cell_w).floor() as u16).max(10);
    let rows = ((inner.height() / cell_h).floor() as u16).max(3);
    session.resize(cols, rows);

    let interact_id = terminal_canvas_id(pane_id);
    let response = ui.interact(rect, interact_id, Sense::click_and_drag());

    if response.clicked() || response.drag_started() {
        ui.memory_mut(|m| m.request_focus(interact_id));
        action = TerminalAction::Focus;
    }

    let search_input_id = ui.id().with(("term_search_in", pane_id));
    let search_has_focus = ui.ctx().memory(|m| m.has_focus(search_input_id));

    // Lock Tab / Arrow / Escape focus navigation onto the active terminal canvas so egui never steals Tab!
    if is_active && capture_keyboard && !search_has_focus && !state.search_focus_requested {
        ui.memory_mut(|m| {
            if m.focused().is_none() || m.has_focus(interact_id) {
                m.request_focus(interact_id);
                m.set_focus_lock_filter(
                    interact_id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            }
        });
    }

    let pos_to_cell = |pos: Pos2| -> (u16, u16) {
        let col = (((pos.x - inner.left()) / cell_w).floor().max(0.0) as u16)
            .min(cols.saturating_sub(1));
        let row = (((pos.y - inner.top()) / cell_h).floor().max(0.0) as u16)
            .min(rows.saturating_sub(1));
        (row, col)
    };

    if response.drag_started() {
        if let Some(pos) = response.interact_pointer_pos() {
            let cell = pos_to_cell(pos);
            state.selection_start = Some(cell);
            state.selection_end = Some(cell);
            state.is_selecting = true;
        }
    } else if response.dragged() && state.is_selecting {
        if let Some(pos) = response.interact_pointer_pos() {
            state.selection_end = Some(pos_to_cell(pos));
        }
    } else if response.drag_stopped() {
        state.is_selecting = false;
    } else if response.clicked() {
        state.selection_start = None;
        state.selection_end = None;
    }

    // Smooth fractional trackpad + mouse wheel scrollback (and alternate-screen wheel forwarding!)
    if response.hovered() {
        let ctrl_zoom = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if ctrl_zoom && scroll_y.abs() > 4.0 {
            action = TerminalAction::ZoomDelta(if scroll_y > 0.0 { 1.0 } else { -1.0 });
        } else if scroll_y.abs() > 0.1 {
            state.scroll_accum_px += scroll_y;
            let step = cell_h.max(14.0);
            let lines = (state.scroll_accum_px / step).trunc() as i32;
            if lines != 0 {
                state.scroll_accum_px -= (lines as f32) * step;
                let (in_alt_screen, app_cursor) = session
                    .parser
                    .lock()
                    .map(|pr| {
                        (
                            pr.screen().alternate_screen(),
                            pr.screen().application_cursor(),
                        )
                    })
                    .unwrap_or((false, false));
                if in_alt_screen {
                    let seq: &[u8] = if lines > 0 {
                        if app_cursor { b"\x1bOA" } else { b"\x1b[A" }
                    } else if app_cursor {
                        b"\x1bOB"
                    } else {
                        b"\x1b[B"
                    };
                    for _ in 0..lines.unsigned_abs().min(8) {
                        session.write_bytes(seq);
                    }
                } else {
                    session.scroll_by(lines);
                }
            }
        }
    }

    // Pre-compile search regex OUTSIDE parser.lock() only when query or flags change!
    let mut regex_err: Option<String> = None;
    let active_regex: Option<Regex> = if state.search_open && !state.search_query.is_empty() {
        let key = (
            state.search_query.clone(),
            state.match_case,
            state.whole_word,
            state.use_regex,
        );
        if state.cached_regex_key.as_ref() != Some(&key) {
            let pat = if state.use_regex {
                state.search_query.clone()
            } else if state.whole_word {
                format!(r"\b{}\b", regex::escape(&state.search_query))
            } else {
                regex::escape(&state.search_query)
            };
            let compiled = RegexBuilder::new(&pat)
                .case_insensitive(!state.match_case)
                .size_limit(256 * 1024)
                .build()
                .map_err(|e| e.to_string());
            state.cached_regex_key = Some(key);
            state.cached_regex = Some(compiled);
        }
        match state.cached_regex.as_ref() {
            Some(Ok(re)) => Some(re.clone()),
            Some(Err(e)) => {
                regex_err = Some(e.clone());
                None
            }
            None => None,
        }
    } else {
        None
    };

    let mut selected_text = String::new();
    let mut total_matches = 0usize;
    let mut scrollback_offset = 0usize;

    if let Ok(parser) = session.parser.lock() {
        let screen = parser.screen();
        scrollback_offset = screen.scrollback();
        let (vis_rows, vis_cols) = screen.size();
        let draw_rows = vis_rows.min(rows);
        let draw_cols = vis_cols.min(cols);

        let sel_range = normalized_selection(state.selection_start, state.selection_end);

        let mut search_spans: Vec<(u16, u16, u16)> = Vec::new();
        if let Some(ref re) = active_regex {
            for r in 0..draw_rows {
                let mut line_str = String::with_capacity(draw_cols as usize);
                let mut byte_to_col: Vec<u16> = Vec::with_capacity(draw_cols as usize + 8);
                for c in 0..draw_cols {
                    let ch = screen
                        .cell(r, c)
                        .and_then(|cell| {
                            if cell.is_wide_continuation() {
                                None
                            } else {
                                cell.contents().chars().next()
                            }
                        })
                        .unwrap_or(' ');
                    for _ in 0..ch.len_utf8() {
                        byte_to_col.push(c);
                    }
                    line_str.push(ch);
                }
                byte_to_col.push(draw_cols);

                for m in re.find_iter(&line_str) {
                    let c_start = byte_to_col.get(m.start()).copied().unwrap_or(0);
                    let c_end = byte_to_col
                        .get(m.end())
                        .copied()
                        .unwrap_or(draw_cols)
                        .max(c_start.saturating_add(1))
                        .min(draw_cols);
                    search_spans.push((r, c_start, c_end));
                }
            }
            total_matches = search_spans.len();
            if total_matches > 0 && state.current_match_idx >= total_matches {
                state.current_match_idx = 0;
            }
        }

        // Batched GPU Cell Rendering
        for r in 0..draw_rows {
            let y = inner.top() + (r as f32) * cell_h;

            // 1) Batched Background Rectangles
            let mut c = 0u16;
            while c < draw_cols {
                let bg = cell_colors(screen, r, c, &p).1;
                if bg == p.bg_terminal {
                    c += 1;
                    continue;
                }
                let start_c = c;
                c += 1;
                while c < draw_cols && cell_colors(screen, r, c, &p).1 == bg {
                    c += 1;
                }
                let bg_rect = Rect::from_min_max(
                    Pos2::new(inner.left() + (start_c as f32) * cell_w, y),
                    Pos2::new(inner.left() + (c as f32) * cell_w, y + cell_h),
                );
                painter.rect_filled(bg_rect, CornerRadius::ZERO, bg);
            }

            // 2) Selection Highlight Overlay & Text Extraction
            if let Some(((sr, sc), (er, ec))) = sel_range {
                if r >= sr && r <= er {
                    let row_start = if r == sr { sc } else { 0 };
                    let row_end = if r == er {
                        (ec + 1).min(draw_cols)
                    } else {
                        draw_cols
                    };
                    if row_start < row_end {
                        let sel_rect = Rect::from_min_max(
                            Pos2::new(inner.left() + (row_start as f32) * cell_w, y),
                            Pos2::new(inner.left() + (row_end as f32) * cell_w, y + cell_h),
                        );
                        painter.rect_filled(
                            sel_rect,
                            CornerRadius::ZERO,
                            with_alpha(p.accent_primary, 68),
                        );

                        for col_i in row_start..row_end {
                            if let Some(cell) = screen.cell(r, col_i) {
                                if cell.is_wide_continuation() {
                                    continue;
                                }
                                let s = cell.contents();
                                if s.is_empty() {
                                    selected_text.push(' ');
                                } else {
                                    selected_text.push_str(&s);
                                }
                            } else {
                                selected_text.push(' ');
                            }
                        }
                        if r < er {
                            selected_text = selected_text.trim_end_matches(' ').to_string();
                            selected_text.push('\n');
                        }
                    }
                }
            }

            // 3) Batched Foreground Text Runs
            let mut tc = 0u16;
            while tc < draw_cols {
                let Some(cell) = screen.cell(r, tc) else {
                    tc += 1;
                    continue;
                };
                if cell.is_wide_continuation() {
                    tc += 1;
                    continue;
                }
                let txt = cell.contents();
                if txt.is_empty() || txt == " " {
                    if cell.underline() {
                        let (fg, _) = cell_colors(screen, r, tc, &p);
                        let ux0 = inner.left() + (tc as f32) * cell_w;
                        painter.line_segment(
                            [
                                Pos2::new(ux0, y + cell_h - 1.5),
                                Pos2::new(ux0 + cell_w, y + cell_h - 1.5),
                            ],
                            Stroke::new(1.0, fg),
                        );
                    }
                    tc += 1;
                    continue;
                }

                let (fg, _) = cell_colors(screen, r, tc, &p);
                let underline = cell.underline();
                let bold = cell.bold();

                let run_start = tc;
                let mut run_text = txt;
                tc += if cell.is_wide() { 2 } else { 1 };

                if !cell.is_wide() {
                    while tc < draw_cols {
                        let Some(nc) = screen.cell(r, tc) else { break };
                        if nc.is_wide() || nc.is_wide_continuation() {
                            break;
                        }
                        let (nfg, _) = cell_colors(screen, r, tc, &p);
                        if nfg != fg || nc.underline() != underline || nc.bold() != bold {
                            break;
                        }
                        let ntxt = nc.contents();
                        if ntxt.is_empty() {
                            run_text.push(' ');
                        } else {
                            run_text.push_str(&ntxt);
                        }
                        tc += 1;
                    }
                }

                let draw_color = if bold && fg == p.fg_primary {
                    Color32::WHITE
                } else {
                    fg
                };

                let pos = Pos2::new(inner.left() + (run_start as f32) * cell_w, y);
                painter.text(
                    pos,
                    egui::Align2::LEFT_TOP,
                    &run_text,
                    font_id.clone(),
                    draw_color,
                );

                if underline {
                    let ux0 = inner.left() + (run_start as f32) * cell_w;
                    let ux1 = inner.left() + (tc as f32) * cell_w;
                    painter.line_segment(
                        [Pos2::new(ux0, y + cell_h - 1.5), Pos2::new(ux1, y + cell_h - 1.5)],
                        Stroke::new(1.0, draw_color),
                    );
                }
            }
        }

        // 4) Search Match Highlights
        for (idx, &(mr, mc0, mc1)) in search_spans.iter().enumerate() {
            let mrect = Rect::from_min_max(
                Pos2::new(
                    inner.left() + (mc0 as f32) * cell_w,
                    inner.top() + (mr as f32) * cell_h,
                ),
                Pos2::new(
                    inner.left() + (mc1 as f32) * cell_w,
                    inner.top() + ((mr + 1) as f32) * cell_h,
                ),
            );
            let is_cur = idx == state.current_match_idx;
            let fill = if is_cur {
                with_alpha(p.accent_bright, 95)
            } else {
                with_alpha(p.accent_primary, 45)
            };
            let stroke = if is_cur {
                Stroke::new(1.2, p.accent_bright)
            } else {
                Stroke::new(1.0, with_alpha(p.accent_primary, 125))
            };
            draw_box(&painter, mrect, 2, fill, stroke);
        }

        // 5) Terminal Cursor
        if scrollback_offset == 0 && !screen.hide_cursor() {
            let (cr, cc) = screen.cursor_position();
            if cr < draw_rows && cc < draw_cols {
                let cx = inner.left() + (cc as f32) * cell_w;
                let cy = inner.top() + (cr as f32) * cell_h;
                if is_active {
                    let bar = Rect::from_min_max(
                        Pos2::new(cx, cy + 1.0),
                        Pos2::new(cx + 2.2, cy + cell_h - 1.0),
                    );
                    painter.rect_filled(bar, CornerRadius::same(1), p.accent_primary);
                } else {
                    let hollow = Rect::from_min_max(
                        Pos2::new(cx + 0.5, cy + 1.0),
                        Pos2::new(cx + cell_w - 0.5, cy + cell_h - 1.0),
                    );
                    painter.rect_stroke(
                        hollow,
                        CornerRadius::same(1),
                        Stroke::new(1.0, with_alpha(p.accent_primary, 115)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
    }

    // Right-click quick copy/paste context menu
    response.context_menu(|ui| {
        let trimmed_sel = selected_text.trim_end().to_string();
        if ui
            .add_enabled(
                !trimmed_sel.is_empty(),
                egui::Button::new("Copy Selection (Ctrl+Shift+C)"),
            )
            .clicked()
        {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(trimmed_sel);
            }
            ui.close_menu();
        }
        if ui.button("Paste Clipboard (Ctrl+V)").clicked() {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(txt) = cb.get_text() {
                    session.paste_text(&txt);
                }
            }
            ui.close_menu();
        }
        if ui.button("Find in Pane (Ctrl+F)").clicked() {
            state.search_open = true;
            state.search_focus_requested = true;
            ui.close_menu();
        }
        if ui.button("Clear Buffer").clicked() {
            session.clear_display();
            ui.close_menu();
        }
    });

    // Keyboard Input Routing for Active Focused Terminal
    if is_active && capture_keyboard {
        let toggle_find = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::F) || i.consume_key(Modifiers::CTRL, Key::F)
        });
        if toggle_find {
            state.search_open = !state.search_open;
            if state.search_open {
                state.search_focus_requested = true;
            }
        }

        if !search_has_focus && !state.search_focus_requested {
            let clear_sel = handle_terminal_keyboard_events(ui, session, &selected_text);
            if clear_sel {
                state.selection_start = None;
                state.selection_end = None;
            }
        }
    }

    // Scrollback indicator pill
    if scrollback_offset > 0 && rect.height() > 48.0 {
        let sb_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.bottom() - 28.0),
            Vec2::new(175.0_f32.min(rect.width() - 16.0), 20.0),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(sb_rect), |ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_muted()))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(p.accent_primary, format!("↑ {scrollback_offset} lines"));
                        if ui.small_button("Bottom").clicked() {
                            session.reset_scrollback();
                        }
                    });
                });
        });
    }

    // Floating In-Pane Search Bar Overlay (Dynamic Theme)
    if state.search_open && rect.width() > 120.0 {
        let bar_w = 355.0_f32.min((rect.width() - 16.0).max(96.0));
        let bar_rect = Rect::from_min_size(
            Pos2::new(rect.right() - bar_w - 8.0, rect.top() + 6.0),
            Vec2::new(bar_w, 32.0),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, p.accent_primary))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.search_query)
                                .id(search_input_id)
                                .desired_width((bar_w - 190.0).max(60.0))
                                .hint_text("Find in terminal..."),
                        );
                        if state.search_focus_requested {
                            resp.request_focus();
                            state.search_focus_requested = false;
                        }
                        if resp.has_focus() {
                            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                                state.search_open = false;
                                ui.memory_mut(|m| m.request_focus(interact_id));
                            } else if ui.input(|i| i.key_pressed(Key::Enter)) && total_matches > 0 {
                                if ui.input(|i| i.modifiers.shift) {
                                    state.current_match_idx =
                                        (state.current_match_idx + total_matches - 1)
                                            % total_matches;
                                } else {
                                    state.current_match_idx =
                                        (state.current_match_idx + 1) % total_matches;
                                }
                            }
                        }

                        if let Some(ref err) = regex_err {
                            ui.colored_label(p.status_error, "ERR")
                                .on_hover_text(err);
                        } else if !state.search_query.is_empty() {
                            let col = if total_matches == 0 {
                                p.status_error
                            } else {
                                p.accent_primary
                            };
                            let lbl = if total_matches == 0 {
                                "0".to_string()
                            } else {
                                format!("{}/{}", state.current_match_idx + 1, total_matches)
                            };
                            ui.colored_label(col, lbl);
                        }

                        if ui
                            .selectable_label(state.match_case, "Aa")
                            .on_hover_text("Match Case")
                            .clicked()
                        {
                            state.match_case = !state.match_case;
                        }
                        if ui
                            .selectable_label(state.whole_word, "W")
                            .on_hover_text("Whole Word")
                            .clicked()
                        {
                            state.whole_word = !state.whole_word;
                        }
                        if ui
                            .selectable_label(state.use_regex, ".*")
                            .on_hover_text("Regular Expression")
                            .clicked()
                        {
                            state.use_regex = !state.use_regex;
                        }
                        if ui.small_button("✕").on_hover_text("Close (Esc)").clicked() {
                            state.search_open = false;
                            ui.memory_mut(|m| m.request_focus(interact_id));
                        }
                    });
                });
        });
    }

    // Bottom-Right Quick Toolbar on Hover
    if rect.width() > 160.0
        && rect.height() > 54.0
        && session.is_exited().is_none()
        && rect.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or(Pos2::new(-999.0, -999.0))))
    {
        let tools_rect = Rect::from_min_size(
            Pos2::new(rect.right() - 132.0, rect.bottom() - 28.0),
            Vec2::new(124.0, 22.0),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(tools_rect), |ui| {
            egui::Frame::new()
                .fill(with_alpha(p.bg_surface, 232))
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(4, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if ui.small_button("🔍").on_hover_text("Find (Ctrl+F)").clicked() {
                            state.search_open = !state.search_open;
                            state.search_focus_requested = state.search_open;
                        }
                        if ui.small_button("⌫").on_hover_text("Clear Display").clicked() {
                            session.clear_display();
                        }
                        if ui.small_button("−").on_hover_text("Zoom Out").clicked() {
                            action = TerminalAction::ZoomDelta(-1.0);
                        }
                        if ui.small_button("+").on_hover_text("Zoom In").clicked() {
                            action = TerminalAction::ZoomDelta(1.0);
                        }
                    });
                });
        });
    }

    // Process Exited Recovery Banner
    if let Some(code) = session.is_exited() {
        if rect.height() > 48.0 {
            let banner_rect = Rect::from_min_max(
                Pos2::new(rect.left() + 10.0, rect.bottom() - 42.0),
                Pos2::new((rect.right() - 10.0).max(rect.left() + 20.0), rect.bottom() - 8.0),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(banner_rect), |ui| {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, p.status_needs_you))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                p.status_needs_you,
                                format!("● Process exited (code {code})"),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let btn = egui::Button::new(
                                        egui::RichText::new("↺ Restart Session")
                                            .color(p.bg_base)
                                            .strong(),
                                    )
                                    .fill(p.accent_primary);
                                    if ui.add(btn).clicked() {
                                        action = TerminalAction::Restart;
                                    }
                                },
                            );
                        });
                    });
            });
        }
    }

    action
}

fn cell_colors(screen: &vt100::Screen, row: u16, col: u16, p: &ThemePalette) -> (Color32, Color32) {
    let Some(cell) = screen.cell(row, col) else {
        return (p.fg_primary, p.bg_terminal);
    };
    let fg = vt100_color_to_egui(cell.fgcolor(), true);
    let bg = vt100_color_to_egui(cell.bgcolor(), false);
    if cell.inverse() {
        (bg, fg)
    } else {
        (fg, bg)
    }
}

fn normalized_selection(
    start: Option<(u16, u16)>,
    end: Option<(u16, u16)>,
) -> Option<((u16, u16), (u16, u16))> {
    let (s, e) = (start?, end?);
    if s == e {
        return None;
    }
    if s <= e {
        Some((s, e))
    } else {
        Some((e, s))
    }
}

/// Returns `true` if the active text selection should be cleared (e.g., after Ctrl+C copies it)
fn handle_terminal_keyboard_events(
    ui: &mut Ui,
    session: &Arc<TerminalSession>,
    selected_text: &str,
) -> bool {
    let app_cursor = session
        .parser
        .lock()
        .map(|pr| pr.screen().application_cursor())
        .unwrap_or(false);

    let events = ui.input(|i| i.events.clone());
    let current_mods = ui.input(|i| i.modifiers);
    let has_paste_event = events.iter().any(|e| matches!(e, Event::Paste(_)));

    let mut clear_selection = false;
    let mut sent_sigint = false;

    for ev in events {
        match ev {
            Event::Paste(txt) => {
                if !txt.is_empty() {
                    session.reset_scrollback();
                    session.paste_text(&txt);
                }
            }
            Event::Copy => {
                let trimmed = selected_text.trim_end();
                if !trimmed.is_empty() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(trimmed.to_string());
                    }
                    // Clear selection after Ctrl+C copy so a second Ctrl+C sends SIGINT cleanly
                    clear_selection = true;
                } else if !current_mods.shift && !sent_sigint {
                    // Only send SIGINT when Shift is NOT held (Ctrl+Shift+C on empty selection is a safe no-op!)
                    session.reset_scrollback();
                    session.write_bytes(&[0x03]);
                    sent_sigint = true;
                }
            }
            Event::Cut => {
                // Forward Ctrl+X (0x18) to terminal apps (nano, readline, CLI agents)
                session.reset_scrollback();
                session.write_bytes(&[0x18]);
            }
            Event::Text(txt) => {
                if txt.is_empty() {
                    continue;
                }
                // Allow plain text OR Windows AltGr international characters (ctrl + alt without command)
                let is_plain = !current_mods.alt && !current_mods.ctrl && !current_mods.command;
                let is_altgr = current_mods.ctrl && current_mods.alt && !current_mods.command;
                if is_plain || is_altgr {
                    session.reset_scrollback();
                    session.write_str(&txt);
                }
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                // Leave Alt+* (without Ctrl/AltGr) shortcuts to global Hyprland tiling manager
                if modifiers.alt && !modifiers.ctrl {
                    continue;
                }
                if modifiers.alt && modifiers.ctrl {
                    continue;
                }

                if modifiers.ctrl || modifiers.command {
                    // Ctrl+Shift+C -> copy selection only (never SIGINT!)
                    if modifiers.shift && key == Key::C {
                        let trimmed = selected_text.trim_end();
                        if !trimmed.is_empty() {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(trimmed.to_string());
                            }
                        }
                        continue;
                    }
                    // Ctrl+V / Ctrl+Shift+V -> only read arboard if egui didn't already emit Event::Paste!
                    if key == Key::V {
                        if !has_paste_event {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                if let Ok(txt) = cb.get_text() {
                                    session.reset_scrollback();
                                    session.paste_text(&txt);
                                }
                            }
                        }
                        continue;
                    }
                    // Reserved global app shortcuts
                    if matches!(
                        key,
                        Key::K | Key::O | Key::B | Key::F | Key::Slash | Key::Num1 | Key::Num2 | Key::Num3
                    ) || (modifiers.shift && key == Key::P)
                    {
                        continue;
                    }

                    if key == Key::C {
                        let trimmed = selected_text.trim_end();
                        if !trimmed.is_empty() {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(trimmed.to_string());
                            }
                            clear_selection = true;
                        } else if !sent_sigint {
                            session.reset_scrollback();
                            session.write_bytes(&[0x03]);
                            sent_sigint = true;
                        }
                        continue;
                    }

                    if let Some(ctrl_byte) = key_to_ctrl_byte(key) {
                        session.reset_scrollback();
                        session.write_bytes(&[ctrl_byte]);
                        continue;
                    }
                }

                if let Some(seq) = encode_special_key(key, modifiers, app_cursor) {
                    session.reset_scrollback();
                    session.write_bytes(seq);
                }
            }
            _ => {}
        }
    }

    clear_selection
}

fn key_to_ctrl_byte(key: Key) -> Option<u8> {
    match key {
        Key::A => Some(1),
        Key::B => Some(2),
        Key::C => Some(3),
        Key::D => Some(4),
        Key::E => Some(5),
        Key::F => Some(6),
        Key::G => Some(7),
        Key::H => Some(8),
        Key::I => Some(9),
        Key::J => Some(10),
        Key::K => Some(11),
        Key::L => Some(12),
        Key::M => Some(13),
        Key::N => Some(14),
        Key::O => Some(15),
        Key::P => Some(16),
        Key::Q => Some(17),
        Key::R => Some(18),
        Key::S => Some(19),
        Key::T => Some(20),
        Key::U => Some(21),
        Key::V => Some(22),
        Key::W => Some(23),
        Key::X => Some(24),
        Key::Y => Some(25),
        Key::Z => Some(26),
        Key::OpenBracket => Some(27),
        Key::Backslash => Some(28),
        Key::CloseBracket => Some(29),
        _ => None,
    }
}

fn encode_special_key(key: Key, modifiers: Modifiers, app_cursor: bool) -> Option<&'static [u8]> {
    match key {
        Key::Enter => Some(b"\r"),
        Key::Backspace => Some(b"\x7f"),
        Key::Tab => {
            if modifiers.shift {
                Some(b"\x1b[Z")
            } else {
                Some(b"\t")
            }
        }
        Key::Escape => Some(b"\x1b"),
        Key::ArrowUp => Some(if app_cursor { b"\x1bOA" } else { b"\x1b[A" }),
        Key::ArrowDown => Some(if app_cursor { b"\x1bOB" } else { b"\x1b[B" }),
        Key::ArrowRight => Some(if app_cursor { b"\x1bOC" } else { b"\x1b[C" }),
        Key::ArrowLeft => Some(if app_cursor { b"\x1bOD" } else { b"\x1b[D" }),
        Key::Home => Some(b"\x1b[H"),
        Key::End => Some(b"\x1b[F"),
        Key::PageUp => Some(b"\x1b[5~"),
        Key::PageDown => Some(b"\x1b[6~"),
        Key::Insert => Some(b"\x1b[2~"),
        Key::Delete => Some(b"\x1b[3~"),
        Key::F1 => Some(b"\x1bOP"),
        Key::F2 => Some(b"\x1bOQ"),
        Key::F3 => Some(b"\x1bOR"),
        Key::F4 => Some(b"\x1bOS"),
        Key::F5 => Some(b"\x1b[15~"),
        Key::F6 => Some(b"\x1b[17~"),
        Key::F7 => Some(b"\x1b[18~"),
        Key::F8 => Some(b"\x1b[19~"),
        Key::F9 => Some(b"\x1b[20~"),
        Key::F10 => Some(b"\x1b[21~"),
        Key::F11 => Some(b"\x1b[23~"),
        Key::F12 => Some(b"\x1b[24~"),
        _ => None,
    }
}
