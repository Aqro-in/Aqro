use egui::{
    Color32, CornerRadius, CursorIcon, Event, EventFilter, FontFamily, FontId, Key, Modifiers,
    PointerButton, Pos2, Rect, Sense, Stroke, Ui, Vec2,
};
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::Arc;

use crate::managers::pty::TerminalSession;
use crate::theme::{
    border_muted, border_subtle, draw_box, palette, vt100_color_to_egui, with_alpha, ThemePalette,
};
use crate::ui::keyboard_encoder::{encode_special_key, key_to_ctrl_byte};
use crate::ui::link_detector::{
    resolve_link_file, scan_line_links, validate_safe_external_url, TerminalLinkKind,
};

#[derive(Clone, Debug)]
pub struct SearchMatch {
    /// Distance in physical lines above the bottom row of the active screen (`0` = bottom row).
    pub lines_from_bottom: usize,
    pub col_start: u16,
    pub col_end: u16,
}

#[derive(Clone, Debug)]
enum HoveredLinkTarget {
    Url(String),
    File {
        path: String,
        line: usize,
        col: Option<usize>,
    },
}

#[derive(Clone, Debug)]
struct HoveredTerminalLink {
    row: u16,
    col_start: u16,
    col_end: u16,
    tooltip: String,
    target: HoveredLinkTarget,
}

#[derive(Default, Clone)]
pub struct PaneUiState {
    pub search_open: bool,
    pub search_focus_requested: bool,
    pub search_was_focused: bool,
    pub terminal_was_focused: bool,
    pub search_query: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub current_match_idx: usize,
    pub search_jump_requested: bool,
    pub selection_start: Option<(u16, u16)>,
    pub selection_end: Option<(u16, u16)>,
    pub is_selecting: bool,
    pub scroll_accum_px: f32,
    pub scroll_accum_x_px: f32,
    pub last_mouse_cell: Option<(u16, u16)>,
    pub mouse_buttons_held: u8,
    pub last_active_mouse_button: Option<u8>,
    pub risky_approve_armed_sig: Option<String>,
    cached_regex_key: Option<(String, bool, bool, bool)>,
    cached_regex: Option<Result<Regex, String>>,
    #[allow(clippy::type_complexity)]
    cached_search_key: Option<(String, String, bool, bool, bool, u64, u16, u16)>,
    cached_search_matches: Vec<SearchMatch>,
    cached_total_sb: usize,
}

pub enum TerminalAction {
    None,
    Focus,
    Restart,
    ZoomDelta(f32),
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
}

pub fn terminal_canvas_id(pane_id: &str) -> egui::Id {
    egui::Id::new(("aqro_term_canvas_focus", pane_id))
}

#[inline]
fn is_ctrl_mod(modifiers: Modifiers) -> bool {
    modifiers.ctrl || (modifiers.command && !modifiers.mac_cmd)
}

#[inline]
fn mouse_mod_bits(modifiers: Modifiers) -> u8 {
    let mut bits = 0u8;
    if modifiers.shift {
        bits |= 4;
    }
    if modifiers.alt {
        bits |= 8;
    }
    if is_ctrl_mod(modifiers) {
        bits |= 16;
    }
    bits
}

fn encode_mouse_sequence(
    enc: vt100::MouseProtocolEncoding,
    btn_code: u8,
    col: u16,
    row: u16,
    pressed: bool,
) -> Option<Vec<u8>> {
    let col1 = col.saturating_add(1);
    let row1 = row.saturating_add(1);
    match enc {
        vt100::MouseProtocolEncoding::Sgr => {
            let suffix = if pressed { 'M' } else { 'm' };
            Some(format!("\x1b[<{btn_code};{col1};{row1}{suffix}").into_bytes())
        }
        vt100::MouseProtocolEncoding::Utf8 => {
            let mut out = vec![0x1b, b'[', b'M'];
            let encode_coord = |val: u16, buf: &mut Vec<u8>| -> bool {
                let Some(ch) = char::from_u32(32 + u32::from(val)) else {
                    return false;
                };
                let mut tmp = [0u8; 4];
                buf.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                true
            };
            if !encode_coord(u16::from(btn_code), &mut out)
                || !encode_coord(col1, &mut out)
                || !encode_coord(row1, &mut out)
            {
                return None;
            }
            Some(out)
        }
        vt100::MouseProtocolEncoding::Default => {
            if col1 > 223 || row1 > 223 {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                32u8.saturating_add(btn_code),
                32 + col1 as u8,
                32 + row1 as u8,
            ])
        }
    }
}

fn extract_row_with_col_map(
    screen: &vt100::Screen,
    row: u16,
    draw_cols: u16,
) -> (String, Vec<u16>, Vec<u16>) {
    let mut text = String::with_capacity(draw_cols as usize);
    let mut char_start_col = Vec::with_capacity(draw_cols as usize);
    let mut char_end_col = Vec::with_capacity(draw_cols as usize);

    for c in 0..draw_cols {
        let Some(cell) = screen.cell(row, c) else {
            char_start_col.push(c);
            char_end_col.push((c + 1).min(draw_cols));
            text.push(' ');
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let width = if cell.is_wide() { 2u16 } else { 1u16 };
        let end_c = (c + width).min(draw_cols);
        let cell_txt = cell.contents();
        if cell_txt.is_empty() {
            char_start_col.push(c);
            char_end_col.push(end_c);
            text.push(' ');
        } else {
            for ch in cell_txt.chars() {
                char_start_col.push(c);
                char_end_col.push(end_c);
                text.push(ch);
            }
        }
    }

    (text, char_start_col, char_end_col)
}

fn scan_row_matches(
    screen: &vt100::Screen,
    phys_row: u16,
    draw_cols: u16,
    re: &Regex,
    lines_from_bottom: usize,
    out: &mut Vec<SearchMatch>,
) {
    let mut line_str = String::with_capacity(draw_cols as usize);
    let mut byte_start_col: Vec<u16> = Vec::with_capacity(draw_cols as usize + 8);
    let mut byte_end_col: Vec<u16> = Vec::with_capacity(draw_cols as usize + 8);

    for c in 0..draw_cols {
        let Some(cell) = screen.cell(phys_row, c) else {
            byte_start_col.push(c);
            byte_end_col.push((c + 1).min(draw_cols));
            line_str.push(' ');
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let width = if cell.is_wide() { 2u16 } else { 1u16 };
        let end_c = (c + width).min(draw_cols);
        let cell_txt = cell.contents();
        let cell_slice = if cell_txt.is_empty() { " " } else { cell_txt.as_str() };
        for _ in 0..cell_slice.len() {
            byte_start_col.push(c);
            byte_end_col.push(end_c);
        }
        line_str.push_str(cell_slice);
    }

    for m in re.find_iter(&line_str) {
        if m.start() >= m.end() {
            continue;
        }
        let c_start = byte_start_col.get(m.start()).copied().unwrap_or(0);
        let c_end = byte_end_col
            .get(m.end().saturating_sub(1))
            .copied()
            .unwrap_or(draw_cols)
            .max(c_start.saturating_add(1))
            .min(draw_cols);
        out.push(SearchMatch {
            lines_from_bottom,
            col_start: c_start,
            col_end: c_end,
        });
    }
}

fn collect_all_vt100_matches(
    parser: &mut vt100::Parser,
    re: &Regex,
    vis_rows: u16,
    draw_cols: u16,
) -> (Vec<SearchMatch>, usize) {
    let prev_sb = parser.screen().scrollback();
    parser.set_scrollback(usize::MAX);
    let total_sb = parser.screen().scrollback();
    // In debug builds, vt100 0.15.2's Grid::visible_rows subtracts rows_len - scrollback_offset without saturating.
    let max_scannable_sb = if cfg!(debug_assertions) {
        total_sb.min(vis_rows as usize)
    } else {
        total_sb
    };

    let mut matches = Vec::new();
    let step = (vis_rows as usize).max(1);
    let mut remaining = max_scannable_sb;
    while remaining > 0 {
        let chunk = remaining.min(step);
        parser.set_scrollback(remaining);
        let screen = parser.screen();
        for r in 0..chunk {
            let lfb = remaining + (vis_rows as usize) - 1 - r;
            scan_row_matches(screen, r as u16, draw_cols, re, lfb, &mut matches);
        }
        remaining -= chunk;
    }

    parser.set_scrollback(0);
    let screen = parser.screen();
    for r in 0..vis_rows {
        let lfb = (vis_rows - 1 - r) as usize;
        scan_row_matches(screen, r, draw_cols, re, lfb, &mut matches);
    }

    parser.set_scrollback(prev_sb);
    (matches, total_sb)
}

fn compute_jump_scrollback(lfb: usize, vis_rows: u16, total_sb: usize) -> usize {
    let vr = vis_rows as usize;
    let raw = if lfb < vr {
        0
    } else {
        lfb.saturating_sub(vr / 2)
    };
    let max_sb = if cfg!(debug_assertions) {
        total_sb.min(vr)
    } else {
        total_sb
    };
    raw.min(max_sb)
}

#[allow(clippy::too_many_arguments)]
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
    let search_input_id = ui.id().with(("term_search_in", pane_id));
    let (search_has_focus, any_widget_focused) =
        ui.ctx()
            .memory(|m| (m.has_focus(search_input_id), m.focused().is_some()));

    // Handle F6 / Shift+F6 region cycling BEFORE focus_lock_filter or PTY forwarding can swallow it.
    let mut f6_cycle: Option<bool> = None;
    if is_active && (capture_keyboard || search_has_focus) {
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::SHIFT, Key::F6) {
                f6_cycle = Some(true);
            } else if i.consume_key(Modifiers::NONE, Key::F6) {
                f6_cycle = Some(false);
            }
        });
    }
    if let Some(reverse) = f6_cycle {
        action = TerminalAction::RequestRegionCycle { reverse };
        ui.memory_mut(|m| {
            if m.has_focus(interact_id) {
                m.surrender_focus(interact_id);
            }
            if m.has_focus(search_input_id) {
                m.surrender_focus(search_input_id);
            }
        });
    }

    // Handle Escape inside In-Pane Search BEFORE Focus::begin_pass drop steals/leaks \x1b to PTY!
    // Only fall back to search_was_focused when focus just became None (dropped by begin_pass),
    // so an open modal TextEdit keeps its own Escape handling.
    let mut search_escaped_this_frame = false;
    if state.search_open
        && (search_has_focus || (state.search_was_focused && !any_widget_focused))
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        state.search_open = false;
        state.search_was_focused = false;
        search_escaped_this_frame = true;
        ui.memory_mut(|m| m.request_focus(interact_id));
    }

    let wants_terminal_focus = f6_cycle.is_none()
        && is_active
        && capture_keyboard
        && !search_has_focus
        && !state.search_focus_requested;
    if wants_terminal_focus {
        // Prevent Frame-2 Tab focus leak if focus_lock_filter wasn't armed on Frame 1 yet
        let tab_pressed = ui.input(|i| i.key_pressed(Key::Tab));
        if tab_pressed && state.terminal_was_focused {
            ui.memory_mut(|m| {
                if m.has_focus(interact_id) && !m.had_focus_last_frame(interact_id) {
                    m.surrender_focus(interact_id);
                }
            });
        }
    }

    let response = ui.interact(rect, interact_id, Sense::click_and_drag());

    if response.clicked() || response.drag_started() {
        ui.memory_mut(|m| m.request_focus(interact_id));
        action = TerminalAction::Focus;
    }

    // Lock Tab / Arrow / Escape focus navigation onto the active terminal canvas so egui never steals Tab!
    if wants_terminal_focus {
        let mut needs_lock_repaint = false;
        ui.memory_mut(|m| {
            if m.focused().is_none() || m.has_focus(interact_id) {
                m.request_focus(interact_id);
                if m.had_focus_last_frame(interact_id) {
                    m.set_focus_lock_filter(
                        interact_id,
                        EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        },
                    );
                } else {
                    needs_lock_repaint = true;
                }
            }
        });
        if needs_lock_repaint {
            ui.ctx().request_repaint();
        }
    }

    let pos_to_cell = |pos: Pos2| -> (u16, u16) {
        let col = (((pos.x - inner.left()) / cell_w).floor().max(0.0) as u16)
            .min(cols.saturating_sub(1));
        let row = (((pos.y - inner.top()) / cell_h).floor().max(0.0) as u16)
            .min(rows.saturating_sub(1));
        (row, col)
    };

    let current_mods = ui.input(|i| i.modifiers);
    let ctrl_held = is_ctrl_mod(current_mods);

    let (in_alt_screen, app_cursor, mouse_mode, mouse_enc) = session
        .parser
        .lock()
        .map(|pr| {
            let s = pr.screen();
            (
                s.alternate_screen(),
                s.application_cursor(),
                s.mouse_protocol_mode(),
                s.mouse_protocol_encoding(),
            )
        })
        .unwrap_or((
            false,
            false,
            vt100::MouseProtocolMode::None,
            vt100::MouseProtocolEncoding::Default,
        ));

    // Shift temporarily bypasses TUI mouse reporting to allow local text selection & context menu!
    let mouse_reporting = mouse_mode != vt100::MouseProtocolMode::None && !current_mods.shift;

    if mouse_reporting {
        state.is_selecting = false;
    } else {
        state.mouse_buttons_held = 0;
        state.last_active_mouse_button = None;
        state.last_mouse_cell = None;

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
    }

    // Smooth fractional trackpad + mouse wheel scrollback (with SGR 1006 / alt-screen wheel forwarding!)
    if response.hovered() {
        let scroll_delta = ui.input(|i| i.smooth_scroll_delta);
        let scroll_y = scroll_delta.y;
        let scroll_x = scroll_delta.x;
        if ctrl_held && scroll_y.abs() > 4.0 {
            action = TerminalAction::ZoomDelta(if scroll_y > 0.0 { 1.0 } else { -1.0 });
        } else {
            let (cell_r, cell_c) = ui
                .input(|i| i.pointer.hover_pos())
                .map(pos_to_cell)
                .unwrap_or((0, 0));
            let mods_bits = mouse_mod_bits(current_mods);

            if scroll_y.abs() > 0.1 {
                state.scroll_accum_px += scroll_y;
                let step = cell_h.max(14.0);
                let lines = (state.scroll_accum_px / step).trunc() as i32;
                if lines != 0 {
                    state.scroll_accum_px -= (lines as f32) * step;
                    if mouse_reporting {
                        let btn: u8 = (if lines > 0 { 64 } else { 65 }) | mods_bits;
                        let count = lines.unsigned_abs().min(8);
                        if let Some(seq) = encode_mouse_sequence(mouse_enc, btn, cell_c, cell_r, true)
                        {
                            for _ in 0..count {
                                session.write_bytes(&seq);
                            }
                        }
                    } else if in_alt_screen && mouse_mode == vt100::MouseProtocolMode::None {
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

            if mouse_reporting && scroll_x.abs() > 0.1 {
                state.scroll_accum_x_px += scroll_x;
                let h_step = (cell_w * 3.0).max(18.0);
                let h_ticks = (state.scroll_accum_x_px / h_step).trunc() as i32;
                if h_ticks != 0 {
                    state.scroll_accum_x_px -= (h_ticks as f32) * h_step;
                    let btn: u8 = (if h_ticks > 0 { 66 } else { 67 }) | mods_bits;
                    let count = h_ticks.unsigned_abs().min(8);
                    if let Some(seq) = encode_mouse_sequence(mouse_enc, btn, cell_c, cell_r, true) {
                        for _ in 0..count {
                            session.write_bytes(&seq);
                        }
                    }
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
        state.cached_search_key = None;
        state.cached_search_matches.clear();
        state.cached_total_sb = 0;
        None
    };

    let hovered_cell_if_ctrl = if ctrl_held && response.hovered() {
        ui.input(|i| i.pointer.hover_pos())
            .filter(|pos| inner.contains(*pos))
            .map(pos_to_cell)
    } else {
        None
    };

    let mut selected_text = String::new();
    let mut total_matches = 0usize;
    let mut scrollback_offset = 0usize;
    let mut total_scrollback_lines = 0usize;
    let mut hovered_link: Option<HoveredTerminalLink> = None;
    let mut grid_vis_rows = rows;

    let grid_gen = session.grid_generation();
    if let Ok(mut parser) = session.parser.lock() {
        let (vis_rows, vis_cols) = parser.screen().size();
        grid_vis_rows = vis_rows;
        let draw_rows = vis_rows.min(rows);
        let draw_cols = vis_cols.min(cols);

        // Full scrollback + visible screen search (cached by grid_generation & screen dims)
        if let Some(ref re) = active_regex {
            let search_key = (
                session.id.clone(),
                state.search_query.clone(),
                state.match_case,
                state.whole_word,
                state.use_regex,
                grid_gen,
                vis_rows,
                vis_cols,
            );
            if state.cached_search_key.as_ref() != Some(&search_key) {
                let (matches, total_sb) =
                    collect_all_vt100_matches(&mut parser, re, vis_rows, draw_cols);
                state.cached_search_key = Some(search_key);
                state.cached_search_matches = matches;
                state.cached_total_sb = total_sb;
            }
            total_matches = state.cached_search_matches.len();
            total_scrollback_lines = state.cached_total_sb;
            if total_matches > 0 && state.current_match_idx >= total_matches {
                state.current_match_idx = 0;
            }
            if state.search_jump_requested {
                state.search_jump_requested = false;
                if let Some(target) = state.cached_search_matches.get(state.current_match_idx) {
                    let target_sb = compute_jump_scrollback(
                        target.lines_from_bottom,
                        vis_rows,
                        state.cached_total_sb,
                    );
                    parser.set_scrollback(target_sb);
                }
            }
        }

        let screen = parser.screen();
        scrollback_offset = screen.scrollback();

        // Detect links ONLY on the single hovered viewport row when Ctrl/Command is held
        if let Some((hr, hc)) = hovered_cell_if_ctrl {
            if hr < draw_rows {
                let (row_text, char_start_col, char_end_col) =
                    extract_row_with_col_map(screen, hr, draw_cols);
                for detected in scan_line_links(&row_text) {
                    let Some(&g_start) = char_start_col.get(detected.col_start) else {
                        continue;
                    };
                    let g_end = detected
                        .col_end
                        .checked_sub(1)
                        .and_then(|idx| char_end_col.get(idx).copied())
                        .unwrap_or(draw_cols)
                        .max(g_start.saturating_add(1))
                        .min(draw_cols);
                    if hc < g_start || hc >= g_end {
                        continue;
                    }
                    match detected.kind {
                        TerminalLinkKind::Url(uri) => {
                            if validate_safe_external_url(&uri).is_ok() {
                                hovered_link = Some(HoveredTerminalLink {
                                    row: hr,
                                    col_start: g_start,
                                    col_end: g_end,
                                    tooltip: format!("Ctrl+Click to open: {uri}"),
                                    target: HoveredLinkTarget::Url(uri),
                                });
                                break;
                            }
                        }
                        TerminalLinkKind::FileLine { path, line, col } => {
                            if let Some(resolved) = resolve_link_file(&session.cwd, &path) {
                                let resolved_str = resolved.to_string_lossy().to_string();
                                hovered_link = Some(HoveredTerminalLink {
                                    row: hr,
                                    col_start: g_start,
                                    col_end: g_end,
                                    tooltip: format!(
                                        "{} · Ctrl+Click: Preview/Diff · Ctrl+Shift+Click: External Editor",
                                        detected.display
                                    ),
                                    target: HoveredLinkTarget::File {
                                        path: resolved_str,
                                        line,
                                        col,
                                    },
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }

        let sel_range = normalized_selection(state.selection_start, state.selection_end);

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
                    p.ansi_bright[7]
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

        // 4) Visible Search Match Highlights (mapped from scrollback + visible cache)
        let top_lfb = scrollback_offset + (vis_rows as usize).saturating_sub(1);
        for (idx, m) in state.cached_search_matches.iter().enumerate() {
            let row_offset = top_lfb as isize - m.lines_from_bottom as isize;
            if row_offset < 0 || (row_offset as u16) >= draw_rows {
                continue;
            }
            let mr = row_offset as u16;
            let mc0 = m.col_start.min(draw_cols);
            let mc1 = m.col_end.min(draw_cols);
            if mc1 <= mc0 {
                continue;
            }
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

    // Search Scrollbar Match Indicator Strip along right edge of `inner`
    if state.search_open && total_matches > 0 && inner.height() > 24.0 {
        let total_lines = (total_scrollback_lines + grid_vis_rows as usize).max(1);
        let track_rect = Rect::from_min_max(
            Pos2::new((rect.right() - 5.0).max(inner.right()), inner.top()),
            Pos2::new(rect.right() - 1.0, inner.bottom()),
        );
        painter.rect_filled(track_rect, CornerRadius::same(2), with_alpha(p.bg_card, 110));
        for (idx, m) in state.cached_search_matches.iter().enumerate() {
            let frac = 1.0 - (m.lines_from_bottom as f32 / total_lines as f32).clamp(0.0, 1.0);
            let tick_y = track_rect.top() + frac * (track_rect.height() - 2.0);
            let tick_col = if idx == state.current_match_idx {
                p.accent_bright
            } else {
                with_alpha(p.accent_primary, 175)
            };
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(track_rect.left(), tick_y), Vec2::new(4.0, 2.0)),
                CornerRadius::ZERO,
                tick_col,
            );
        }
    }

    // Ctrl+Hover Link Underline, Cursor, Tooltip & Click Dispatch
    let mut link_clicked = false;
    let link_hovered = hovered_link.is_some();
    if let Some(ref link) = hovered_link {
        let y = inner.top() + (link.row as f32 + 1.0) * cell_h - 1.5;
        let x0 = inner.left() + (link.col_start as f32) * cell_w;
        let x1 = inner.left() + (link.col_end as f32) * cell_w;
        painter.line_segment(
            [Pos2::new(x0, y), Pos2::new(x1, y)],
            Stroke::new(1.5, p.accent_bright),
        );
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        egui::show_tooltip_at_pointer(
            ui.ctx(),
            ui.layer_id(),
            ui.id().with(("term_link_tip", pane_id)),
            |ui| {
                ui.label(egui::RichText::new(&link.tooltip).size(11.5));
            },
        );
        if response.clicked() {
            link_clicked = true;
            action = match &link.target {
                HoveredLinkTarget::Url(uri) => TerminalAction::OpenUrl(uri.clone()),
                HoveredLinkTarget::File { path, line, col } => TerminalAction::OpenFileLink {
                    path: path.clone(),
                    line: *line,
                    col: *col,
                    external: current_mods.shift,
                },
            };
        }
    } else if mouse_reporting && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Default);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }

    // SGR 1006 / Default Mouse Reporting (button press, release, and deduplicated motion)
    if mouse_reporting && !link_clicked {
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            match ev {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let btn_num = match button {
                        PointerButton::Primary => {
                            if link_hovered {
                                continue;
                            }
                            0u8
                        }
                        PointerButton::Middle => 1u8,
                        PointerButton::Secondary => 2u8,
                        _ => continue,
                    };
                    let in_rect = rect.contains(pos);
                    let was_held = (state.mouse_buttons_held & (1 << btn_num)) != 0;
                    if pressed {
                        if !in_rect {
                            continue;
                        }
                        if !modifiers.shift {
                            state.selection_start = None;
                            state.selection_end = None;
                        }
                        state.mouse_buttons_held |= 1 << btn_num;
                        state.last_active_mouse_button = Some(btn_num);
                        let (row, col) = pos_to_cell(pos);
                        state.last_mouse_cell = Some((row, col));
                        let code = btn_num | mouse_mod_bits(modifiers);
                        if let Some(seq) = encode_mouse_sequence(mouse_enc, code, col, row, true) {
                            session.write_bytes(&seq);
                        }
                    } else {
                        if !in_rect && !was_held {
                            continue;
                        }
                        state.mouse_buttons_held &= !(1 << btn_num);
                        if state.mouse_buttons_held == 0 {
                            state.last_active_mouse_button = None;
                        }
                        if mouse_mode != vt100::MouseProtocolMode::Press {
                            let (row, col) = pos_to_cell(pos);
                            let code = if mouse_enc == vt100::MouseProtocolEncoding::Sgr {
                                btn_num | mouse_mod_bits(modifiers)
                            } else {
                                3 | mouse_mod_bits(modifiers)
                            };
                            if let Some(seq) =
                                encode_mouse_sequence(mouse_enc, code, col, row, false)
                            {
                                session.write_bytes(&seq);
                            }
                        }
                    }
                }
                Event::PointerMoved(pos) => {
                    let want_motion = match mouse_mode {
                        vt100::MouseProtocolMode::ButtonMotion => state.mouse_buttons_held != 0,
                        vt100::MouseProtocolMode::AnyMotion => {
                            rect.contains(pos) || state.mouse_buttons_held != 0
                        }
                        _ => false,
                    };
                    if !want_motion || (!rect.contains(pos) && state.mouse_buttons_held == 0) {
                        continue;
                    }
                    let cell = pos_to_cell(pos);
                    if state.last_mouse_cell != Some(cell) {
                        state.last_mouse_cell = Some(cell);
                        let base_btn = if state.mouse_buttons_held != 0 {
                            state.last_active_mouse_button.unwrap_or(0)
                        } else {
                            3
                        };
                        let code = (base_btn + 32) | mouse_mod_bits(current_mods);
                        if let Some(seq) =
                            encode_mouse_sequence(mouse_enc, code, cell.1, cell.0, true)
                        {
                            session.write_bytes(&seq);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Right-click quick copy/paste context menu (suppressed while TUI mouse reporting active unless Shift held)
    if !mouse_reporting || response.context_menu_opened() {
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
                        session.reset_scrollback();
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
    }

    // Keyboard Input Routing for Active Focused Terminal (and Ctrl+F close from inside Search!)
    if is_active && (capture_keyboard || search_has_focus) && f6_cycle.is_none() {
        let toggle_find = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::F) || i.consume_key(Modifiers::CTRL, Key::F)
        });
        if toggle_find {
            state.search_open = !state.search_open;
            if state.search_open {
                state.search_focus_requested = true;
            } else {
                state.search_was_focused = false;
                ui.memory_mut(|m| m.request_focus(interact_id));
            }
        }
    }

    if is_active
        && capture_keyboard
        && f6_cycle.is_none()
        && !search_has_focus
        && !state.search_focus_requested
        && !search_escaped_this_frame
    {
        let clear_sel = handle_terminal_keyboard_events(ui, session, &selected_text, app_cursor);
        if clear_sel {
            state.selection_start = None;
            state.selection_end = None;
        }
    }

    let is_exited = session.is_exited().is_some();
    let pointer_in_pane =
        rect.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or(Pos2::new(-999.0, -999.0))));
    let tools_visible = rect.width() > 160.0 && rect.height() > 54.0 && !is_exited && pointer_in_pane;

    // Scrollback indicator pill (stacks above Exit Banner or narrow Quick Toolbar so never occluded)
    if scrollback_offset > 0 && rect.height() > 48.0 {
        let sb_bottom = if is_exited {
            rect.bottom() - 48.0
        } else if tools_visible && rect.width() < 340.0 {
            rect.bottom() - 34.0
        } else {
            rect.bottom() - 8.0
        };
        if sb_bottom - 20.0 > rect.top() + 4.0 {
            let sb_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 10.0, sb_bottom - 20.0),
                Vec2::new(175.0_f32.min((rect.width() - 20.0).max(80.0)), 20.0),
            );
            let _ = ui.interact(
                sb_rect,
                ui.id().with(("sb_pill_block", pane_id)),
                Sense::click_and_drag(),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(sb_rect), |ui| {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, border_muted()))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                p.accent_primary,
                                format!("↑ {scrollback_offset} lines"),
                            );
                            if ui.small_button("Bottom").clicked() {
                                session.reset_scrollback();
                            }
                        });
                    });
            });
        }
    }

    // Floating In-Pane Search Bar Overlay (Dynamic Theme, 2-row responsive below 265px)
    if state.search_open && rect.width() > 120.0 {
        let bar_w = 360.0_f32.min((rect.width() - 16.0).max(104.0));
        let two_row = bar_w < 265.0;
        let bar_h = if two_row { 56.0 } else { 32.0 };
        let bar_rect = Rect::from_min_size(
            Pos2::new(rect.right() - bar_w - 8.0, rect.top() + 6.0),
            Vec2::new(bar_w, bar_h),
        );
        let _ = ui.interact(
            bar_rect,
            ui.id().with(("term_search_block", pane_id)),
            Sense::click_and_drag(),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bar_rect), |ui| {
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, p.accent_primary))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    if two_row {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.horizontal(|ui| {
                                render_search_input(
                                    ui,
                                    state,
                                    search_input_id,
                                    interact_id,
                                    (bar_w - 48.0).max(40.0),
                                    total_matches,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("✕")
                                            .on_hover_text("Close (Esc)")
                                            .clicked()
                                        {
                                            state.search_open = false;
                                            state.search_was_focused = false;
                                            ui.memory_mut(|m| m.request_focus(interact_id));
                                        }
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                render_search_flags(
                                    ui,
                                    state,
                                    &p,
                                    regex_err.as_deref(),
                                    total_matches,
                                );
                            });
                        });
                    } else {
                        ui.horizontal(|ui| {
                            render_search_input(
                                ui,
                                state,
                                search_input_id,
                                interact_id,
                                (bar_w - 195.0).max(60.0),
                                total_matches,
                            );
                            render_search_flags(
                                ui,
                                state,
                                &p,
                                regex_err.as_deref(),
                                total_matches,
                            );
                            if ui.small_button("✕").on_hover_text("Close (Esc)").clicked() {
                                state.search_open = false;
                                state.search_was_focused = false;
                                ui.memory_mut(|m| m.request_focus(interact_id));
                            }
                        });
                    }
                });
        });

        // Apply Enter / Shift+Enter match jump immediately so scrollback position updates this frame
        if state.search_jump_requested {
            if let Some(target) = state.cached_search_matches.get(state.current_match_idx) {
                let target_sb = compute_jump_scrollback(
                    target.lines_from_bottom,
                    grid_vis_rows,
                    state.cached_total_sb,
                );
                if let Ok(mut parser) = session.parser.lock() {
                    parser.set_scrollback(target_sb);
                }
                state.search_jump_requested = false;
                ui.ctx().request_repaint();
            } else {
                state.search_jump_requested = false;
            }
        }
    } else {
        state.search_was_focused = false;
    }

    // Bottom-Right Quick Toolbar on Hover (offset 20px from right so floating resize_grip is never overlapped!)
    if tools_visible {
        let tools_rect = Rect::from_min_size(
            Pos2::new(
                (rect.right() - 144.0).max(rect.left() + 8.0),
                rect.bottom() - 28.0,
            ),
            Vec2::new(124.0, 22.0),
        );
        let _ = ui.interact(
            tools_rect,
            ui.id().with(("quick_tools_block", pane_id)),
            Sense::click_and_drag(),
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

    // Process Exited Recovery Banner (leaves 20px on right for floating resize_grip)
    if let Some(code) = session.is_exited() {
        if rect.height() > 48.0 {
            let banner_rect = Rect::from_min_max(
                Pos2::new(rect.left() + 10.0, rect.bottom() - 42.0),
                Pos2::new((rect.right() - 20.0).max(rect.left() + 20.0), rect.bottom() - 8.0),
            );
            let _ = ui.interact(
                banner_rect,
                ui.id().with(("exit_banner_block", pane_id)),
                Sense::click_and_drag(),
            );
            let compact_banner = banner_rect.width() < 295.0;
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(banner_rect), |ui| {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, p.status_needs_you))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let status_txt = if compact_banner {
                                format!("● Exited ({code})")
                            } else {
                                format!("● Process exited (code {code})")
                            };
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(status_txt).color(p.status_needs_you),
                                )
                                .truncate(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let btn_lbl = if compact_banner {
                                        "↺ Restart"
                                    } else {
                                        "↺ Restart Session"
                                    };
                                    let btn = egui::Button::new(
                                        egui::RichText::new(btn_lbl)
                                            .color(p.fg_on_accent)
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

    state.terminal_was_focused = ui.ctx().memory(|m| m.has_focus(interact_id));
    action
}

fn render_search_input(
    ui: &mut Ui,
    state: &mut PaneUiState,
    search_input_id: egui::Id,
    interact_id: egui::Id,
    width: f32,
    total_matches: usize,
) {
    let resp = ui.add(
        egui::TextEdit::singleline(&mut state.search_query)
            .id(search_input_id)
            .desired_width(width)
            .hint_text("Find in terminal..."),
    );
    if state.search_focus_requested {
        resp.request_focus();
        state.search_focus_requested = false;
    }
    let enter_pressed =
        (resp.has_focus() || resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
    if resp.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.search_open = false;
        state.search_was_focused = false;
        ui.memory_mut(|m| m.request_focus(interact_id));
    } else if enter_pressed {
        resp.request_focus();
        if total_matches > 0 {
            if ui.input(|i| i.modifiers.shift) {
                state.current_match_idx =
                    (state.current_match_idx + total_matches - 1) % total_matches;
            } else {
                state.current_match_idx = (state.current_match_idx + 1) % total_matches;
            }
            state.search_jump_requested = true;
        }
    }
    state.search_was_focused = state.search_open && (resp.has_focus() || enter_pressed);
}

fn render_search_flags(
    ui: &mut Ui,
    state: &mut PaneUiState,
    p: &ThemePalette,
    regex_err: Option<&str>,
    total_matches: usize,
) {
    if let Some(err) = regex_err {
        ui.colored_label(p.status_error, "ERR").on_hover_text(err);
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
        .selectable_label(
            state.match_case,
            egui::RichText::new("Aa").color(if state.match_case {
                p.accent_bright
            } else {
                p.fg_secondary
            }),
        )
        .on_hover_text("Match Case")
        .clicked()
    {
        state.match_case = !state.match_case;
    }
    if ui
        .selectable_label(
            state.whole_word,
            egui::RichText::new("W").color(if state.whole_word {
                p.accent_bright
            } else {
                p.fg_secondary
            }),
        )
        .on_hover_text("Whole Word")
        .clicked()
    {
        state.whole_word = !state.whole_word;
    }
    if ui
        .selectable_label(
            state.use_regex,
            egui::RichText::new(".*").color(if state.use_regex {
                p.accent_bright
            } else {
                p.fg_secondary
            }),
        )
        .on_hover_text("Regular Expression")
        .clicked()
    {
        state.use_regex = !state.use_regex;
    }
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
    app_cursor: bool,
) -> bool {
    let events = ui.input(|i| i.events.clone());
    let current_mods = ui.input(|i| i.modifiers);
    let has_paste_event = events.iter().any(|e| matches!(e, Event::Paste(_)));
    let has_cut_event = events.iter().any(|e| matches!(e, Event::Cut));

    let mut clear_selection = false;
    let mut sent_sigint = false;
    let mut sent_cut = false;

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
                // Forward Ctrl+X (0x18) once to terminal apps (nano, readline, CLI agents)
                if !sent_cut {
                    session.reset_scrollback();
                    session.write_bytes(&[0x18]);
                    sent_cut = true;
                }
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
                // Leave Alt+Ctrl+* (AltGr / split resize) untouched for Event::Text / global handler
                if modifiers.alt && is_ctrl_mod(modifiers) {
                    continue;
                }
                // Leave Alt+<letter/number> shortcuts to global tiling manager, while forwarding Alt+Enter/Backspace/Nav/F-keys
                if modifiers.alt
                    && !is_ctrl_mod(modifiers)
                    && !matches!(
                        key,
                        Key::Enter
                            | Key::Backspace
                            | Key::Home
                            | Key::End
                            | Key::Insert
                            | Key::Delete
                            | Key::PageUp
                            | Key::PageDown
                            | Key::F1
                            | Key::F2
                            | Key::F3
                            | Key::F4
                            | Key::F5
                            | Key::F6
                            | Key::F7
                            | Key::F8
                            | Key::F9
                            | Key::F10
                            | Key::F11
                            | Key::F12
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight
                    )
                {
                    continue;
                }

                if is_ctrl_mod(modifiers) {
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
                    if key == Key::X && (has_cut_event || sent_cut) {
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

                    if let Some(seq) = encode_special_key(key, modifiers, app_cursor) {
                        session.reset_scrollback();
                        session.write_bytes(&seq);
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
                    session.write_bytes(&seq);
                }
            }
            _ => {}
        }
    }

    clear_selection
}
