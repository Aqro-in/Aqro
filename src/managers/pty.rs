use portable_pty::{native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize};
use regex::Regex;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::managers::agents::resolve_binary_path;
use crate::managers::{apply_no_window, system32_exe};
use crate::types::{AgentActivityState, AgentType, SessionTelemetrySummary};

pub const SCROLLBACK_LINES: usize = 10_000;
const INPUT_CHANNEL_CAPACITY: usize = 2048;
const EXIT_PRESENT_BIT: u64 = 1 << 32;

#[derive(Clone, PartialEq, Eq)]
struct TranscriptRow {
    text: String,
    wrapped: bool,
}

struct PtyInput {
    data: Vec<u8>,
    submit_cr: bool,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn hash_str_fnv1a(s: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// Sanitizes pasted text to prevent Pastejacking (`\x1b[201~` bracketed-paste breakout & raw C0 injection)
pub fn sanitize_paste_payload(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\x1b' | '\u{009b}' | '\0' | '\x07' | '\x08' | '\x7f' => {
                // Strip ESC, 8-bit CSI, NUL, BEL, BS, DEL
            }
            c if c.is_control() && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

struct TelemetryHints {
    estimated_cost_usd: Option<f64>,
    tokens_hint: Option<String>,
    last_scanned_gen: u64,
    last_scanned_ms: u64,
}

impl TelemetryHints {
    fn new() -> Self {
        Self {
            estimated_cost_usd: None,
            tokens_hint: None,
            last_scanned_gen: u64::MAX,
            last_scanned_ms: 0,
        }
    }
}

pub struct TerminalSession {
    pub id: String,
    pub pid: Option<u32>,
    #[allow(dead_code)]
    pub agent: AgentType,
    pub is_fallback_shell: bool,
    #[allow(dead_code)]
    pub fallback_reason: Option<String>,
    pub cwd: String,
    pub started_at: Instant,
    pub parser: Mutex<vt100::Parser>,
    input_tx: Mutex<Option<SyncSender<PtyInput>>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    child: Mutex<Option<Box<dyn Child + Send + Sync>>>,
    ctx: egui::Context,
    pub exited: Mutex<Option<u32>>,
    size: Mutex<(u16, u16)>,
    history_lines: Mutex<VecDeque<TranscriptRow>>,
    last_raw_output_ms: AtomicU64,
    last_output_ms: AtomicU64,
    burst_bytes: AtomicUsize,
    unreviewed_done: AtomicBool,
    needs_attention: AtomicBool,
    attention_since_ms: AtomicU64,
    active_prompt_sig: AtomicU64,
    dismissed_prompt_sig: AtomicU64,
    input_gen: AtomicU64,
    last_input_ms: AtomicU64,
    observed_exit: AtomicU64,
    exit_finalized: AtomicBool,
    has_exit_watcher: AtomicBool,
    last_exit_poll_ms: AtomicU64,
    is_visible: AtomicBool,
    grid_generation: AtomicU64,
    turn_count: AtomicU32,
    active_working_ms: AtomicU64,
    ended_wall_secs: AtomicU64,
    telemetry_hints: Mutex<TelemetryHints>,
}

struct ExitWatcherReset(Weak<TerminalSession>);

impl Drop for ExitWatcherReset {
    fn drop(&mut self) {
        if let Some(sess) = self.0.upgrade() {
            sess.has_exit_watcher.store(false, Ordering::Release);
        }
    }
}

impl TerminalSession {
    fn record_user_input(&self) {
        self.input_gen.fetch_add(1, Ordering::AcqRel);
        self.last_input_ms.store(now_epoch_ms(), Ordering::Release);
        let sig = self.active_prompt_sig.load(Ordering::Acquire);
        if sig != 0 {
            self.dismissed_prompt_sig.store(sig, Ordering::Release);
        }
        self.needs_attention.store(false, Ordering::Release);
        self.attention_since_ms.store(0, Ordering::Release);
        self.unreviewed_done.store(false, Ordering::Release);
        self.burst_bytes.store(0, Ordering::Release);
    }

    fn send_input(&self, data: Vec<u8>, submit_cr: bool) {
        if self.has_observed_exit() || self.is_exited().is_some() {
            return;
        }
        if let Ok(guard) = self.input_tx.lock() {
            if let Some(ref tx) = *guard {
                let _ = tx.try_send(PtyInput { data, submit_cr });
            }
        }
    }

    fn release_io_handles(&self) {
        if let Ok(mut tx) = self.input_tx.lock() {
            *tx = None;
        }
        if let Ok(mut m) = self.master.lock() {
            *m = None;
        }
    }

    fn has_observed_exit(&self) -> bool {
        (self.observed_exit.load(Ordering::Acquire) & EXIT_PRESENT_BIT) != 0
    }

    fn observed_exit_code(&self) -> Option<u32> {
        let val = self.observed_exit.load(Ordering::Acquire);
        if (val & EXIT_PRESENT_BIT) != 0 {
            Some((val & 0xFFFF_FFFF) as u32)
        } else {
            None
        }
    }

    /// Non-blocking child status probe via `try_wait()` (never acquires `killer` or waits on ConPTY EOF).
    fn poll_child_exit_status(&self, throttled: bool) -> Option<u32> {
        if let Some(code) = self.observed_exit_code() {
            return Some(code);
        }
        if throttled {
            let now = now_epoch_ms();
            let prev = self.last_exit_poll_ms.load(Ordering::Acquire);
            if now.saturating_sub(prev) < 40 {
                return None;
            }
            if self
                .last_exit_poll_ms
                .compare_exchange(prev, now, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return None;
            }
        }

        let Ok(mut guard) = self.child.try_lock() else {
            return None;
        };
        let Some(ref mut child) = *guard else {
            return self.observed_exit_code();
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.exit_code();
                self.observed_exit
                    .store(EXIT_PRESENT_BIT | u64::from(code), Ordering::Release);
                // Reap/clear child handle immediately so `try_wait` is never polled again
                *guard = None;
                Some(code)
            }
            _ => None,
        }
    }

    fn finalize_exit(&self, code: u32) {
        if self.exit_finalized.swap(true, Ordering::AcqRel) {
            return;
        }
        let elapsed_secs = self.started_at.elapsed().as_secs();
        let _ = self.ended_wall_secs.compare_exchange(
            u64::MAX,
            elapsed_secs,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        self.observed_exit
            .store(EXIT_PRESENT_BIT | u64::from(code), Ordering::Release);
        self.needs_attention.store(false, Ordering::Release);
        self.attention_since_ms.store(0, Ordering::Release);
        if let Ok(mut ex) = self.exited.lock() {
            *ex = Some(code);
        }
        if let Ok(mut p) = self.parser.lock() {
            let msg = format!(
                "\r\n\x1b[38;5;244m[Session exited with code {code}]\x1b[0m\r\n"
            );
            process_with_scrollback_capture(&mut p, &self.history_lines, msg.as_bytes());
        }
        self.grid_generation.fetch_add(1, Ordering::AcqRel);
        self.release_io_handles();
        self.ctx.request_repaint();
    }

    /// Non-blocking PTY stdin dispatch — never stalls the GPU UI thread even if child pipe is full
    pub fn write_bytes(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.is_exited().is_some() {
            return;
        }
        self.record_user_input();
        if !bytes.starts_with(b"\x1b[") && (bytes.contains(&b'\r') || bytes.contains(&b'\n')) {
            self.turn_count.fetch_add(1, Ordering::AcqRel);
        }
        self.send_input(bytes.to_vec(), false);
    }

    pub fn write_str(&self, text: &str) {
        self.write_bytes(text.as_bytes());
    }

    /// Securely pastes text honoring Bracketed Paste mode with Pastejacking sanitization
    pub fn paste_text(&self, text: &str) {
        self.paste_and_submit(text, false);
    }

    /// Pastes sanitized text (inside `\x1b[200~...\x1b[201~` if active) and optionally sends Enter `\r` OUTSIDE bracketed paste!
    pub fn paste_and_submit(&self, text: &str, submit_enter: bool) {
        if self.is_exited().is_some() {
            return;
        }
        let clean = sanitize_paste_payload(text);
        let trimmed = clean.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() && !submit_enter {
            return;
        }

        self.record_user_input();
        if submit_enter {
            self.turn_count.fetch_add(1, Ordering::AcqRel);
        }

        let bracketed = self
            .parser
            .lock()
            .map(|p| p.screen().bracketed_paste())
            .unwrap_or(false);

        if !trimmed.is_empty() {
            let payload = if bracketed {
                let normalized = trimmed.replace("\r\n", "\n").replace('\r', "\n");
                let mut payload = Vec::with_capacity(normalized.len() + 16);
                payload.extend_from_slice(b"\x1b[200~");
                payload.extend_from_slice(normalized.as_bytes());
                payload.extend_from_slice(b"\x1b[201~");
                payload
            } else {
                trimmed
                    .replace("\r\n", "\r")
                    .replace('\n', "\r")
                    .into_bytes()
            };
            self.send_input(payload, submit_enter);
        } else if submit_enter {
            self.send_input(Vec::new(), true);
        }
    }

    pub fn mark_reviewed(&self) {
        self.unreviewed_done.store(false, Ordering::Release);
        self.burst_bytes.store(0, Ordering::Release);
    }

    /// Returns the epoch seconds of the most recent PTY output chunk, if any output was received.
    pub fn last_output_epoch_secs(&self) -> Option<i64> {
        let ms = self.last_raw_output_ms.load(Ordering::Acquire);
        if ms == 0 {
            None
        } else {
            Some((ms / 1000) as i64)
        }
    }

    pub fn is_ready_for_brief(&self) -> bool {
        let up = self.started_at.elapsed().as_millis() as u64;
        if up < 900 {
            return false;
        }
        let last = self.last_raw_output_ms.load(Ordering::Acquire);
        if last > 0 {
            // Wait for streaming startup output to pause >=350ms; never fire prematurely mid-stream at 3.2s
            now_epoch_ms().saturating_sub(last) >= 350
        } else {
            up > 3200
        }
    }

    pub fn activity_state(&self, is_truly_visible_and_focused: bool) -> AgentActivityState {
        if let Some(code) = self.is_exited() {
            return AgentActivityState::Exited(code);
        }

        let now = now_epoch_ms();
        let last = self.last_output_ms.load(Ordering::Acquire);
        let elapsed_ms = now.saturating_sub(last);
        let uptime_ms = self.started_at.elapsed().as_millis() as u64;

        if self.needs_attention.load(Ordering::Acquire) {
            let attn_since = self.attention_since_ms.load(Ordering::Acquire);
            let attn_age = if attn_since > 0 {
                now.saturating_sub(attn_since)
            } else {
                0
            };
            // Surface NeedsYou when quiet >=250ms OR once prompt has persisted >=450ms (even under spinner ticks)
            if elapsed_ms >= 250 || attn_age >= 450 {
                return AgentActivityState::NeedsYou;
            }
        }

        if last > 0 && elapsed_ms < 1100 && uptime_ms > 900 {
            return AgentActivityState::Working;
        }

        if is_truly_visible_and_focused {
            self.unreviewed_done.store(false, Ordering::Release);
            self.burst_bytes.store(0, Ordering::Release);
        } else if self.unreviewed_done.load(Ordering::Acquire) {
            return AgentActivityState::Done;
        }

        AgentActivityState::Idle
    }

    /// Reads scrollback history + active screen lines at scrollback=0, joining wrapped lines cleanly
    pub fn extract_clean_transcript(&self, max_lines: usize) -> Vec<String> {
        let (is_alt, active_rows) = {
            let Ok(mut parser) = self.parser.lock() else {
                return Vec::new();
            };
            let prev_sb = parser.screen().scrollback();
            if prev_sb > 0 {
                parser.set_scrollback(0);
            }
            let screen = parser.screen();
            let (rows, cols) = screen.size();
            let is_alt = screen.alternate_screen();
            let active = read_physical_rows(screen, 0, rows, cols);
            if prev_sb > 0 {
                parser.set_scrollback(prev_sb);
            }
            (is_alt, active)
        };

        let mut lines = Vec::new();
        let mut current = String::new();

        if !is_alt {
            if let Ok(history) = self.history_lines.lock() {
                for row in history.iter() {
                    current.push_str(&row.text);
                    if !row.wrapped {
                        let trimmed = current.trim_end().to_string();
                        if !trimmed.is_empty() {
                            lines.push(trimmed);
                        }
                        current.clear();
                    }
                }
            }
        }

        for row in active_rows {
            current.push_str(&row.text);
            if !row.wrapped {
                let trimmed = current.trim_end().to_string();
                if !trimmed.is_empty() {
                    lines.push(trimmed);
                }
                current.clear();
            }
        }
        if !current.is_empty() {
            let trimmed = current.trim_end().to_string();
            if !trimmed.is_empty() {
                lines.push(trimmed);
            }
        }

        if lines.len() > max_lines {
            lines.split_off(lines.len() - max_lines)
        } else {
            lines
        }
    }

    /// Reads scrollback history + active clean lines up to `max_lines`.
    pub fn extract_scrollback_tail(&self, max_lines: usize) -> Vec<String> {
        self.extract_clean_transcript(max_lines)
    }

    /// Returns the last 3 non-empty lines around the active prompt for Policy checks & Kanban Card Detail Drawer.
    pub fn prompt_preview_snippet(&self) -> String {
        self.extract_clean_transcript(3)
            .into_iter()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn set_visible(&self, visible: bool) {
        self.is_visible.store(visible, Ordering::Release);
    }

    pub fn grid_generation(&self) -> u64 {
        self.grid_generation.load(Ordering::Acquire)
    }

    fn refresh_and_read_telemetry_hints(&self, force: bool) -> (Option<f64>, Option<String>) {
        let cur_gen = self.grid_generation();
        let now = now_epoch_ms();
        let should_scan = if let Ok(hints) = self.telemetry_hints.lock() {
            if !force
                && (hints.last_scanned_gen == cur_gen
                    || (hints.last_scanned_gen != u64::MAX
                        && now.saturating_sub(hints.last_scanned_ms) < 350))
            {
                return (hints.estimated_cost_usd, hints.tokens_hint.clone());
            }
            true
        } else {
            false
        };

        if !should_scan {
            return (None, None);
        }

        let lines = self.extract_clean_transcript(32);
        let (scanned_cost, scanned_tokens) = scan_telemetry_hints(&lines);

        if let Ok(mut hints) = self.telemetry_hints.lock() {
            if let Some(c) = scanned_cost {
                hints.estimated_cost_usd = Some(c);
            }
            if let Some(t) = scanned_tokens {
                hints.tokens_hint = Some(t);
            }
            hints.last_scanned_gen = cur_gen;
            hints.last_scanned_ms = now;
            (hints.estimated_cost_usd, hints.tokens_hint.clone())
        } else {
            (scanned_cost, scanned_tokens)
        }
    }

    pub fn telemetry_summary(&self) -> SessionTelemetrySummary {
        let ended = self.ended_wall_secs.load(Ordering::Acquire);
        let wall_elapsed_secs = if ended != u64::MAX {
            ended
        } else {
            self.started_at.elapsed().as_secs()
        };
        let active_working_secs = self.active_working_ms.load(Ordering::Acquire) / 1000;
        let turn_count = self.turn_count.load(Ordering::Acquire);
        let (estimated_cost_usd, tokens_hint) = self.refresh_and_read_telemetry_hints(false);
        SessionTelemetrySummary {
            wall_elapsed_secs,
            active_working_secs,
            turn_count,
            estimated_cost_usd,
            tokens_hint,
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let cols = cols.clamp(12, 500);
        let rows = rows.clamp(4, 300);

        if let Ok(mut cur) = self.size.lock() {
            if *cur == (cols, rows) {
                return;
            }
            *cur = (cols, rows);
        }

        if let Ok(master_guard) = self.master.lock() {
            if let Some(ref master) = *master_guard {
                let _ = master.resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
        }
        if let Ok(mut parser) = self.parser.lock() {
            parser.set_size(rows, cols);
            #[cfg(debug_assertions)]
            {
                if parser.screen().scrollback() > rows as usize {
                    parser.set_scrollback(rows as usize);
                }
            }
        }
        self.grid_generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn clear_display(&self) {
        if let Ok(mut parser) = self.parser.lock() {
            parser.set_scrollback(0);
            parser.process(b"\x1b[2J\x1b[H");
        }
        if let Ok(mut history) = self.history_lines.lock() {
            history.clear();
        }
        self.grid_generation.fetch_add(1, Ordering::AcqRel);
        self.needs_attention.store(false, Ordering::Release);
        self.attention_since_ms.store(0, Ordering::Release);
        self.active_prompt_sig.store(0, Ordering::Release);
        self.dismissed_prompt_sig.store(0, Ordering::Release);
        self.unreviewed_done.store(false, Ordering::Release);
        self.burst_bytes.store(0, Ordering::Release);
    }

    pub fn scroll_by(&self, delta_lines: i32) {
        let Ok(mut parser) = self.parser.lock() else {
            return;
        };
        let cur = parser.screen().scrollback();
        let next = if delta_lines > 0 {
            cur.saturating_add(delta_lines as usize)
        } else {
            cur.saturating_sub(delta_lines.unsigned_abs() as usize)
        };
        #[cfg(debug_assertions)]
        let next = {
            // vt100 0.15.2 Grid::visible_rows subtracts rows_len - scrollback_offset without saturating
            let max_safe = parser.screen().size().0 as usize;
            next.min(max_safe)
        };
        parser.set_scrollback(next);
    }

    pub fn reset_scrollback(&self) {
        if let Ok(mut parser) = self.parser.lock() {
            if parser.screen().scrollback() > 0 {
                parser.set_scrollback(0);
            }
        }
    }

    pub fn is_exited(&self) -> Option<u32> {
        if let Ok(g) = self.exited.lock() {
            if let Some(code) = *g {
                return Some(code);
            }
        }
        if !self.has_exit_watcher.load(Ordering::Acquire) {
            if let Some(code) = self.poll_child_exit_status(true) {
                self.finalize_exit(code);
                return Some(code);
            }
        }
        None
    }

    pub fn terminate(&self) {
        self.release_io_handles();
        // Skip external PID kill if already exited to prevent PID reuse collateral kills
        if self.has_observed_exit() || self.is_exited().is_some() {
            return;
        }
        if let Some(pid) = self.pid {
            #[cfg(target_os = "windows")]
            {
                let mut tk = Command::new(system32_exe("taskkill.exe"));
                tk.args(["/PID", &pid.to_string(), "/F", "/T"]);
                apply_no_window(&mut tk);
                let _ = tk.output();
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = Command::new("kill")
                    .args(["-9", &format!("-{pid}")])
                    .output();
            }
        }
        if let Ok(mut k) = self.killer.lock() {
            let _ = k.kill();
        }
    }
}

fn read_physical_rows(
    screen: &vt100::Screen,
    row_start: u16,
    row_end: u16,
    cols: u16,
) -> Vec<TranscriptRow> {
    let mut out = Vec::with_capacity(row_end.saturating_sub(row_start) as usize);
    for r in row_start..row_end {
        let mut row_txt = String::with_capacity(cols as usize);
        for c in 0..cols {
            if let Some(cell) = screen.cell(r, c) {
                if cell.is_wide_continuation() {
                    continue;
                }
                let s = cell.contents();
                if s.is_empty() {
                    row_txt.push(' ');
                } else {
                    row_txt.push_str(&s);
                }
            }
        }
        out.push(TranscriptRow {
            text: row_txt,
            wrapped: screen.row_wrapped(r),
        });
    }
    out
}

fn find_scroll_delta(before: &[TranscriptRow], after: &[TranscriptRow]) -> usize {
    let n = before.len().min(after.len());
    if n < 2 {
        return 0;
    }
    for k in 1..n {
        let cmp_len = n - k;
        if before[k..k + cmp_len] == after[..cmp_len] {
            return k;
        }
    }
    0
}

/// Processes incoming PTY bytes in bounded batches, capturing scrolled-off lines into `history`
/// without calling `set_scrollback(off > rows)` (safe against vt100 0.15.2 underflow) and without
/// resetting `vt100`'s scrollback pinning when `user_sb > 0`.
fn process_with_scrollback_capture(
    parser: &mut vt100::Parser,
    history: &Mutex<VecDeque<TranscriptRow>>,
    bytes: &[u8],
) {
    let (rows, cols) = parser.screen().size();
    let max_nl = ((rows as usize) / 2).clamp(1, 8);
    let max_bytes = ((rows as usize / 2).max(1)) * (cols as usize).max(12);

    let mut user_sb = parser.screen().scrollback();
    let mut offset = 0usize;

    while offset < bytes.len() {
        let mut nl_count = 0usize;
        let mut end = offset;
        while end < bytes.len() && (end - offset) < max_bytes {
            let b = bytes[end];
            end += 1;
            if b == b'\n' || b == b'\x0b' || b == b'\x0c' {
                nl_count += 1;
                if nl_count >= max_nl {
                    break;
                }
            }
        }
        let sub = &bytes[offset..end];
        offset = end;

        let alt_before = parser.screen().alternate_screen();
        parser.set_scrollback(usize::MAX);
        let sb_before = parser.screen().scrollback();
        let before_snapshot = if !alt_before && sb_before >= SCROLLBACK_LINES {
            parser.set_scrollback(0);
            Some(read_physical_rows(parser.screen(), 0, rows, cols))
        } else {
            parser.set_scrollback(0);
            None
        };

        parser.process(sub);

        let alt_after = parser.screen().alternate_screen();
        if !alt_before && !alt_after {
            parser.set_scrollback(usize::MAX);
            let sb_after = parser.screen().scrollback();
            let delta = if sb_before < SCROLLBACK_LINES {
                sb_after.saturating_sub(sb_before)
            } else if let Some(ref before_rows) = before_snapshot {
                parser.set_scrollback(0);
                let after_rows = read_physical_rows(parser.screen(), 0, rows, cols);
                find_scroll_delta(before_rows, &after_rows)
            } else {
                0
            };

            if delta > 0 {
                let readable = delta.min(rows as usize);
                parser.set_scrollback(readable);
                let newly_scrolled = read_physical_rows(parser.screen(), 0, readable as u16, cols);
                if let Ok(mut hist) = history.lock() {
                    for row in newly_scrolled {
                        hist.push_back(row);
                    }
                    while hist.len() > SCROLLBACK_LINES {
                        hist.pop_front();
                    }
                }
                if user_sb > 0 {
                    user_sb = user_sb.saturating_add(delta).min(sb_after);
                }
            }
        }
    }

    if user_sb > 0 {
        #[cfg(debug_assertions)]
        let restored = user_sb.min(rows as usize);
        #[cfg(not(debug_assertions))]
        let restored = user_sb;
        parser.set_scrollback(restored);
    } else {
        parser.set_scrollback(0);
    }
}

/// Inspects bottom ~12 rows + cursor window (joining wrapped lines) while filtering diff/code false positives
fn detect_prompt_attention(parser: &mut vt100::Parser) -> Option<u64> {
    let prev_sb = parser.screen().scrollback();
    if prev_sb > 0 {
        parser.set_scrollback(0);
    }
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let (cur_r, _) = screen.cursor_position();

    let start_r = rows.saturating_sub(12).min(cur_r.saturating_sub(2));
    let phys = read_physical_rows(screen, start_r, rows, cols);

    if prev_sb > 0 {
        parser.set_scrollback(prev_sb);
    }

    let mut logical_lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for row in phys {
        cur.push_str(&row.text);
        if !row.wrapped {
            let trimmed = cur.trim().to_string();
            if !trimmed.is_empty() {
                logical_lines.push(trimmed);
            }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        let trimmed = cur.trim().to_string();
        if !trimmed.is_empty() {
            logical_lines.push(trimmed);
        }
    }

    // Check only the last 8 non-empty logical lines so historical output higher up doesn't trigger
    for raw_line in logical_lines.iter().rev().take(8) {
        let raw_t = raw_line.trim();
        if raw_t.starts_with("@@")
            || raw_t.starts_with("+++")
            || raw_t.starts_with("---")
            || raw_t.starts_with("diff --git")
            || raw_t.starts_with("+ ")
            || raw_t.starts_with("- ")
            || raw_t.starts_with("//")
            || raw_t.starts_with("/*")
        {
            continue;
        }

        let inner = raw_t
            .trim_matches(|c| c == '│' || c == '┃' || c == '|' || c == ' ')
            .trim();
        if inner.contains("=>")
            || inner.contains("contains(")
            || inner.contains("\"[y/n]\"")
            || inner.contains("'[y/n]'")
            || inner.contains("fn ")
        {
            continue;
        }

        let low = inner.to_lowercase();
        if low.contains("[y/n]")
            || low.contains("(y/n)")
            || low.contains("y/n?")
            || low.contains("[yes/no]")
            || low.contains("(yes/no)")
            || low.contains("do you want to proceed")
            || low.contains("allow once")
            || low.contains("allow always")
            || low.contains("allow for this session")
            || low.contains("approve this")
            || low.contains("requires confirmation")
            || low.contains("press enter to continue")
            || low.contains("yes, allow")
        {
            return Some(hash_str_fnv1a(&low));
        }
    }

    None
}

pub struct PtyManager {
    sessions: HashMap<String, Arc<TerminalSession>>,
    pending_reaps: Vec<JoinHandle<()>>,
    ctx: egui::Context,
}

impl PtyManager {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            sessions: HashMap::new(),
            pending_reaps: Vec::new(),
            ctx,
        }
    }

    fn prune_reaps(&mut self) {
        let mut active = Vec::new();
        for h in self.pending_reaps.drain(..) {
            if h.is_finished() {
                let _ = h.join();
            } else {
                active.push(h);
            }
        }
        self.pending_reaps = active;
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<TerminalSession>> {
        self.sessions.get(session_id).cloned()
    }

    #[allow(dead_code)]
    pub fn active_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.is_exited().is_none())
            .count()
    }

    pub fn spawn(
        &mut self,
        agent: AgentType,
        cwd: &str,
        args: &[String],
        scoped_env: HashMap<String, String>,
        cols: u16,
        rows: u16,
    ) -> Result<Arc<TerminalSession>, String> {
        self.prune_reaps();
        let cols = cols.clamp(20, 500);
        let rows = rows.clamp(8, 300);

        let (mut cmd, mut banner_notice, mut is_fallback) = build_agent_command(agent, args)?;

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Failed to allocate native ConPTY: {e}"))?;

        let valid_cwd = if Path::new(cwd).is_dir() {
            cwd.to_string()
        } else {
            dirs::home_dir()
                .unwrap_or_else(|| std::path::PathBuf::from("."))
                .to_string_lossy()
                .to_string()
        };

        cmd.cwd(&valid_cwd);
        for (k, v) in &scoped_env {
            cmd.env(k, v);
        }

        let mut fallback_reason: Option<String> = None;
        let mut child = match pair.slave.spawn_command(cmd) {
            Ok(c) => c,
            Err(primary_err) => {
                is_fallback = true;
                let err_str = primary_err.to_string();
                fallback_reason = Some(err_str.clone());
                if banner_notice.is_none() {
                    banner_notice = Some(format!(
                        "\x1b[38;2;212;175;55m[Aqro]\x1b[0m Failed to spawn '{}' ({err_str}) — opened fallback shell.\r\n",
                        agent.as_str()
                    ));
                }
                let fallback_shell = if cfg!(target_os = "windows") {
                    system32_exe("powershell.exe")
                } else {
                    std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string())
                };
                let mut fb = CommandBuilder::new(fallback_shell);
                fb.cwd(&valid_cwd);
                apply_terminal_env(&mut fb, agent);
                for (k, v) in &scoped_env {
                    fb.env(k, v);
                }
                pair.slave
                    .spawn_command(fb)
                    .map_err(|e| format!("Spawn failed ({primary_err}); fallback failed: {e}"))?
            }
        };

        // Drop slave handle immediately so reader receives clean EOF when child exits!
        drop(pair.slave);

        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = match pair.master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("PTY reader clone error: {e}"));
            }
        };
        let mut writer = match pair.master.take_writer() {
            Ok(w) => w,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("PTY writer error: {e}"));
            }
        };

        // Dedicated non-blocking writer thread per session
        let (input_tx, input_rx) = mpsc::sync_channel::<PtyInput>(INPUT_CHANNEL_CAPACITY);
        std::thread::spawn(move || {
            while let Ok(msg) = input_rx.recv() {
                if !msg.data.is_empty()
                    && (writer.write_all(&msg.data).is_err() || writer.flush().is_err())
                {
                    break;
                }
                if msg.submit_cr && (writer.write_all(b"\r").is_err() || writer.flush().is_err()) {
                    break;
                }
            }
        });

        let mut parser = vt100::Parser::new(rows, cols, SCROLLBACK_LINES);
        if let Some(notice) = banner_notice {
            parser.process(notice.as_bytes());
        }

        let session_id = format!("pty-{}", uuid::Uuid::new_v4().simple());
        let session = Arc::new(TerminalSession {
            id: session_id.clone(),
            pid,
            agent,
            is_fallback_shell: is_fallback,
            fallback_reason,
            cwd: valid_cwd,
            started_at: Instant::now(),
            parser: Mutex::new(parser),
            input_tx: Mutex::new(Some(input_tx)),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            child: Mutex::new(Some(child)),
            ctx: self.ctx.clone(),
            exited: Mutex::new(None),
            size: Mutex::new((cols, rows)),
            history_lines: Mutex::new(VecDeque::new()),
            last_raw_output_ms: AtomicU64::new(0),
            last_output_ms: AtomicU64::new(0),
            burst_bytes: AtomicUsize::new(0),
            unreviewed_done: AtomicBool::new(false),
            needs_attention: AtomicBool::new(false),
            attention_since_ms: AtomicU64::new(0),
            active_prompt_sig: AtomicU64::new(0),
            dismissed_prompt_sig: AtomicU64::new(0),
            input_gen: AtomicU64::new(0),
            last_input_ms: AtomicU64::new(0),
            observed_exit: AtomicU64::new(0),
            exit_finalized: AtomicBool::new(false),
            has_exit_watcher: AtomicBool::new(true),
            last_exit_poll_ms: AtomicU64::new(0),
            is_visible: AtomicBool::new(true),
            grid_generation: AtomicU64::new(0),
            turn_count: AtomicU32::new(0),
            active_working_ms: AtomicU64::new(0),
            ended_wall_secs: AtomicU64::new(u64::MAX),
            telemetry_hints: Mutex::new(TelemetryHints::new()),
        });

        // Reader thread isolated with catch_unwind + visibility-aware repaint throttling; child exit tracked independently
        let session_weak = Arc::downgrade(&session);
        let ctx_clone = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut buf = [0u8; 16384];
                let mut last_repaint = Instant::now();

                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Some(sess) = session_weak.upgrade() else {
                                break;
                            };
                            let gen_before = sess.input_gen.load(Ordering::Acquire);

                            let matched_sig = if let Ok(mut p) = sess.parser.lock() {
                                process_with_scrollback_capture(
                                    &mut p,
                                    &sess.history_lines,
                                    &buf[..n],
                                );
                                detect_prompt_attention(&mut p)
                            } else {
                                None
                            };
                            sess.grid_generation.fetch_add(1, Ordering::AcqRel);

                            let now = now_epoch_ms();
                            sess.last_raw_output_ms.store(now, Ordering::Release);
                            if sess.started_at.elapsed().as_millis() > 900 {
                                let total = sess
                                    .burst_bytes
                                    .fetch_add(n, Ordering::Relaxed)
                                    .saturating_add(n);
                                let prev_out = sess.last_output_ms.swap(now, Ordering::AcqRel);
                                if prev_out > 0 {
                                    let gap = now.saturating_sub(prev_out);
                                    if gap <= 1500 {
                                        sess.active_working_ms.fetch_add(gap, Ordering::Relaxed);
                                    } else {
                                        sess.active_working_ms.fetch_add(100, Ordering::Relaxed);
                                    }
                                } else {
                                    sess.active_working_ms.fetch_add(100, Ordering::Relaxed);
                                }
                                if total > 180 {
                                    sess.unreviewed_done.store(true, Ordering::Release);
                                }
                            }

                            // Throttled stdout token/cost scan so background panes update telemetry hints
                            let needs_tel_scan = sess
                                .telemetry_hints
                                .lock()
                                .map(|h| {
                                    h.last_scanned_gen == u64::MAX
                                        || now.saturating_sub(h.last_scanned_ms) >= 350
                                })
                                .unwrap_or(false);
                            if needs_tel_scan {
                                let _ = sess.refresh_and_read_telemetry_hints(false);
                            }

                            match matched_sig {
                                None => {
                                    sess.active_prompt_sig.store(0, Ordering::Release);
                                    sess.dismissed_prompt_sig.store(0, Ordering::Release);
                                    sess.needs_attention.store(false, Ordering::Release);
                                    sess.attention_since_ms.store(0, Ordering::Release);
                                }
                                Some(sig) => {
                                    sess.active_prompt_sig.store(sig, Ordering::Release);
                                    let gen_after = sess.input_gen.load(Ordering::Acquire);
                                    let dismissed =
                                        sess.dismissed_prompt_sig.load(Ordering::Acquire);
                                    let since_input = now
                                        .saturating_sub(sess.last_input_ms.load(Ordering::Acquire));
                                    if gen_after != gen_before {
                                        sess.dismissed_prompt_sig.store(sig, Ordering::Release);
                                        sess.needs_attention.store(false, Ordering::Release);
                                        sess.attention_since_ms.store(0, Ordering::Release);
                                    } else if dismissed == sig && !(since_input >= 800 && n >= 64) {
                                        sess.needs_attention.store(false, Ordering::Release);
                                        sess.attention_since_ms.store(0, Ordering::Release);
                                    } else {
                                        if dismissed == sig {
                                            sess.dismissed_prompt_sig.store(0, Ordering::Release);
                                        }
                                        let was_needs =
                                            sess.needs_attention.swap(true, Ordering::AcqRel);
                                        if !was_needs {
                                            sess.attention_since_ms.store(now, Ordering::Release);
                                        }
                                    }
                                }
                            }

                            let min_repaint_ms: u128 = if sess.is_visible.load(Ordering::Relaxed) {
                                8
                            } else {
                                250
                            };
                            if last_repaint.elapsed().as_millis() >= min_repaint_ms {
                                ctx_clone.request_repaint();
                                last_repaint = Instant::now();
                            }
                        }
                        Err(_) => break,
                    }
                }

                if let Some(sess) = session_weak.upgrade() {
                    let taken_child = sess.child.lock().ok().and_then(|mut g| g.take());
                    let code = match taken_child {
                        Some(mut c) => {
                            let c_code = c.wait().map(|s| s.exit_code()).unwrap_or(0);
                            sess.observed_exit.store(
                                EXIT_PRESENT_BIT | u64::from(c_code),
                                Ordering::Release,
                            );
                            c_code
                        }
                        None => sess.observed_exit_code().unwrap_or(0),
                    };
                    sess.finalize_exit(code);
                }
            }));
        });

        // Poll `child.try_wait()` independently so Windows ConPTY exit is detected promptly
        // even when `reader.read` remains open until `ClosePseudoConsole` drops `master`.
        let watcher_weak = Arc::downgrade(&session);
        std::thread::spawn(move || {
            let _guard = ExitWatcherReset(watcher_weak.clone());
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                loop {
                    std::thread::sleep(Duration::from_millis(50));
                    let Some(sess) = watcher_weak.upgrade() else {
                        break;
                    };
                    if sess.exit_finalized.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(code) = sess.poll_child_exit_status(false) {
                        // Brief grace so buffered ConPTY VT output flushes before dropping HPCON
                        std::thread::sleep(Duration::from_millis(25));
                        if !sess.exit_finalized.load(Ordering::Acquire) {
                            let recent_output = now_epoch_ms()
                                .saturating_sub(sess.last_raw_output_ms.load(Ordering::Acquire))
                                < 15;
                            if recent_output {
                                std::thread::sleep(Duration::from_millis(20));
                            }
                            sess.finalize_exit(code);
                        }
                        break;
                    }
                }
            }));
        });

        self.sessions.insert(session_id, Arc::clone(&session));
        Ok(session)
    }

    pub fn kill(&mut self, session_id: &str) {
        self.prune_reaps();
        if let Some(sess) = self.sessions.remove(session_id) {
            if let Ok(mut tx) = sess.input_tx.lock() {
                *tx = None;
            }
            let h = std::thread::spawn(move || {
                sess.terminate();
            });
            self.pending_reaps.push(h);
        }
    }

    pub fn kill_batch(&mut self, session_ids: &[String]) {
        self.prune_reaps();
        let mut batch = Vec::new();
        for sid in session_ids {
            if let Some(sess) = self.sessions.remove(sid) {
                if let Ok(mut tx) = sess.input_tx.lock() {
                    *tx = None;
                }
                batch.push(sess);
            }
        }
        if batch.is_empty() {
            return;
        }
        let h = std::thread::spawn(move || {
            kill_sessions_batch(batch);
        });
        self.pending_reaps.push(h);
    }

    /// Batches all active PIDs into a single fast `taskkill` call and joins any pending reapers
    pub fn kill_all(&mut self) {
        let all: Vec<Arc<TerminalSession>> = self.sessions.drain().map(|(_, v)| v).collect();
        kill_sessions_batch(all);
        for h in self.pending_reaps.drain(..) {
            let _ = h.join();
        }
    }
}

fn kill_sessions_batch(all: Vec<Arc<TerminalSession>>) {
    if all.is_empty() {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        let mut tk = Command::new(system32_exe("taskkill.exe"));
        tk.args(["/F", "/T"]);
        let mut has_pids = false;
        for sess in &all {
            if !sess.has_observed_exit() && sess.is_exited().is_none() {
                if let Some(pid) = sess.pid {
                    tk.arg("/PID").arg(pid.to_string());
                    has_pids = true;
                }
            }
        }
        if has_pids {
            apply_no_window(&mut tk);
            let _ = tk.output();
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        for sess in &all {
            if !sess.has_observed_exit() && sess.is_exited().is_none() {
                if let Some(pid) = sess.pid {
                    let _ = Command::new("kill")
                        .args(["-9", &format!("-{pid}")])
                        .output();
                }
            }
        }
    }

    for sess in all {
        if !sess.has_observed_exit() && sess.is_exited().is_none() {
            if let Ok(mut k) = sess.killer.lock() {
                let _ = k.kill();
            }
        }
        sess.release_io_handles();
    }
}

impl Drop for PtyManager {
    fn drop(&mut self) {
        self.kill_all();
    }
}

fn is_safe_cmd_bin(bin_path: &str) -> bool {
    if bin_path.contains(['&', '|', '<', '>', '^', '%', '!', '"', ';', '\n', '\r', '\0']) {
        return false;
    }
    if !bin_path.contains(' ') && bin_path.contains(['(', ')']) {
        return false;
    }
    true
}

fn validate_custom_shell_args(args: &[String]) -> Result<(), String> {
    for arg in args {
        if arg.contains([
            '&', '|', '<', '>', '^', '%', '!', ';', '$', '`', '{', '}', '(', ')', '"', '\'',
            '\n', '\r', '\0', '\t',
        ]) {
            return Err(format!(
                "Rejected unsafe shell metacharacter in System Shell argument: '{arg}'"
            ));
        }
        let low = arg.to_ascii_lowercase();
        if !low.starts_with('-')
            || matches!(
                low.as_str(),
                "-c" | "-command"
                    | "-cmd"
                    | "-e"
                    | "-enc"
                    | "-encodedcommand"
                    | "-f"
                    | "-file"
            )
        {
            return Err(format!(
                "System Shell only permits interactive startup flags (e.g. -NoProfile), rejected: '{arg}'"
            ));
        }
    }
    Ok(())
}

fn scan_telemetry_hints(lines: &[String]) -> (Option<f64>, Option<String>) {
    static AIDER_COST_RE: OnceLock<Regex> = OnceLock::new();
    static LABELED_COST_RE: OnceLock<Regex> = OnceLock::new();
    static GENERAL_COST_RE: OnceLock<Regex> = OnceLock::new();
    static AIDER_TOKENS_RE: OnceLock<Regex> = OnceLock::new();
    static GENERAL_TOKENS_RE: OnceLock<Regex> = OnceLock::new();

    let aider_cost_re = AIDER_COST_RE.get_or_init(|| {
        Regex::new(r"(?i)Cost:\s*\$[0-9]+(?:\.[0-9]+)?\s+message,\s*\$([0-9]+(?:\.[0-9]+)?)\s+session")
            .expect("valid aider cost regex")
    });
    let labeled_cost_re = LABELED_COST_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:total\s+cost|session\s+cost|cost)\s*[:=]\s*\$([0-9]+(?:\.[0-9]+)?)")
            .expect("valid labeled cost regex")
    });
    let general_cost_re = GENERAL_COST_RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s(])\$([0-9]+\.[0-9]{2,6})(?:\s|$|[,;.)])")
            .expect("valid general cost regex")
    });
    let aider_tokens_re = AIDER_TOKENS_RE.get_or_init(|| {
        Regex::new(r"(?i)\bTokens:\s*([0-9][0-9.,]*\s*[kKmM]?\s*sent(?:(?:[^.\r\n]|\.[0-9])*received)?)")
            .expect("valid aider tokens regex")
    });
    let general_tokens_re = GENERAL_TOKENS_RE.get_or_init(|| {
        Regex::new(r"(?i)\b([0-9][0-9.,]*\s*[kKmM]?\s*tokens(?:\s*(?:used|total|in|out|sent|received))?)\b")
            .expect("valid general tokens regex")
    });

    let mut found_cost: Option<f64> = None;
    let mut found_tokens: Option<String> = None;

    for raw in lines.iter().rev() {
        let t = raw.trim();
        if t.is_empty()
            || t.starts_with("+ ")
            || t.starts_with("- ")
            || t.starts_with("@@")
            || t.starts_with("diff --git")
        {
            continue;
        }

        if found_cost.is_none() {
            let cap = aider_cost_re
                .captures(t)
                .or_else(|| labeled_cost_re.captures(t))
                .or_else(|| general_cost_re.captures(t));
            if let Some(m) = cap.and_then(|c| c.get(1)) {
                if let Ok(val) = m.as_str().parse::<f64>() {
                    if val.is_finite() && val >= 0.0 {
                        found_cost = Some(val);
                    }
                }
            }
        }

        if found_tokens.is_none() {
            let cap = aider_tokens_re
                .captures(t)
                .or_else(|| general_tokens_re.captures(t));
            if let Some(m) = cap.and_then(|c| c.get(1)) {
                let s = m.as_str().trim();
                if !s.is_empty() {
                    found_tokens = Some(s.to_string());
                }
            }
        }

        if found_cost.is_some() && found_tokens.is_some() {
            break;
        }
    }

    (found_cost, found_tokens)
}

fn agent_env_defaults(agent: AgentType) -> Vec<(&'static str, &'static str)> {
    match agent {
        AgentType::Codex
        | AgentType::Gemini
        | AgentType::Aider
        | AgentType::Agy
        | AgentType::Claude
        | AgentType::OpenCode
        | AgentType::Hermes
        | AgentType::Custom => vec![
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
        ],
    }
}

fn apply_terminal_env(cmd: &mut CommandBuilder, agent: AgentType) {
    for (k, v) in agent_env_defaults(agent) {
        cmd.env(k, v);
    }
}

fn build_agent_command(
    agent: AgentType,
    args: &[String],
) -> Result<(CommandBuilder, Option<String>, bool), String> {
    // Security: Validate custom CLI flags against shell/cmd metacharacters (CVE-2024-24576 BatBadBut defense)
    for arg in args {
        if arg.contains(['&', '|', '<', '>', '^', '%', '!', '\n', '\r', '\0']) {
            return Err(format!(
                "Rejected unsafe shell metacharacter in CLI argument: '{arg}'"
            ));
        }
    }

    if agent == AgentType::Custom {
        validate_custom_shell_args(args)?;
        #[cfg(target_os = "windows")]
        {
            let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
            c.arg("-NoLogo");
            apply_terminal_env(&mut c, agent);
            for a in args {
                c.arg(a);
            }
            return Ok((c, None, false));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string());
            let mut c = CommandBuilder::new(shell);
            apply_terminal_env(&mut c, agent);
            for a in args {
                c.arg(a);
            }
            return Ok((c, None, false));
        }
    }

    let binary_name = match agent {
        AgentType::Agy => "agy",
        AgentType::Claude => "claude",
        AgentType::OpenCode => "opencode",
        AgentType::Hermes => "hermes",
        AgentType::Codex => "codex",
        AgentType::Gemini => "gemini",
        AgentType::Aider => "aider",
        AgentType::Custom => "custom",
    };

    if let Some(bin_path) = resolve_binary_path(binary_name) {
        let lower = bin_path.to_lowercase();
        #[cfg(target_os = "windows")]
        {
            if lower.ends_with(".cmd") || lower.ends_with(".bat") {
                if !is_safe_cmd_bin(&bin_path) {
                    return Err(format!(
                        "Rejected unsafe characters in batch binary path: '{bin_path}'"
                    ));
                }
                for arg in args {
                    if arg.contains(['"', '(', ')', ';', '\t']) {
                        return Err(format!(
                            "Rejected unsafe batch argument character in '{arg}'"
                        ));
                    }
                }
                let mut c = CommandBuilder::new(system32_exe("cmd.exe"));
                c.args(["/D", "/S", "/C", "call", &bin_path]);
                apply_terminal_env(&mut c, agent);
                for a in args {
                    c.arg(a);
                }
                return Ok((c, None, false));
            } else if lower.ends_with(".ps1") {
                if bin_path.contains(['&', '|', '<', '>', '^', '%', '!', ';', '$', '`', '\n', '\r', '\0']) {
                    return Err(format!(
                        "Rejected unsafe characters in PowerShell script path: '{bin_path}'"
                    ));
                }
                for arg in args {
                    if arg.contains([';', '$', '`']) {
                        return Err(format!(
                            "Rejected unsafe PowerShell metacharacter in argument: '{arg}'"
                        ));
                    }
                }
                let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
                c.args(["-NoLogo", "-NoProfile", "-File", &bin_path]);
                apply_terminal_env(&mut c, agent);
                for a in args {
                    c.arg(a);
                }
                return Ok((c, None, false));
            }
        }

        let mut c = CommandBuilder::new(&bin_path);
        apply_terminal_env(&mut c, agent);
        for a in args {
            c.arg(a);
        }
        Ok((c, None, false))
    } else {
        let notice = format!(
            "\x1b[38;2;212;175;55m[Aqro]\x1b[0m '{}' CLI is not installed on PATH — opened fallback shell.\r\n",
            binary_name
        );
        #[cfg(target_os = "windows")]
        {
            let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
            c.arg("-NoLogo");
            apply_terminal_env(&mut c, agent);
            Ok((c, Some(notice), true))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string());
            let mut c = CommandBuilder::new(shell);
            apply_terminal_env(&mut c, agent);
            Ok((c, Some(notice), true))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_captures_scrollback_beyond_viewport_and_joins_wrapped_lines() {
        let mut parser = vt100::Parser::new(6, 20, SCROLLBACK_LINES);
        let history = Mutex::new(VecDeque::new());

        let mut stream = String::new();
        for i in 0..25 {
            stream.push_str(&format!("line-{i:02}\r\n"));
        }
        // Long line (>20 cols) to test soft wrap joining
        stream.push_str("wrapped-prefix-1234567890-suffix\r\n");

        process_with_scrollback_capture(&mut parser, &history, stream.as_bytes());
        let hist_len = history.lock().unwrap().len();
        assert!(hist_len >= 18, "Expected scrollback history >= 18 rows, got {hist_len}");

        let (tx, _rx) = mpsc::sync_channel(4);
        let killer: Box<dyn ChildKiller + Send + Sync> = Box::new(DummyKiller);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: 6,
                cols: 20,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();

        let sess = TerminalSession {
            id: "test".into(),
            pid: None,
            agent: AgentType::Custom,
            is_fallback_shell: false,
            fallback_reason: None,
            cwd: ".".into(),
            started_at: Instant::now(),
            parser: Mutex::new(parser),
            input_tx: Mutex::new(Some(tx)),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            child: Mutex::new(None),
            ctx: egui::Context::default(),
            exited: Mutex::new(None),
            size: Mutex::new((20, 6)),
            history_lines: history,
            last_raw_output_ms: AtomicU64::new(0),
            last_output_ms: AtomicU64::new(0),
            burst_bytes: AtomicUsize::new(0),
            unreviewed_done: AtomicBool::new(false),
            needs_attention: AtomicBool::new(false),
            attention_since_ms: AtomicU64::new(0),
            active_prompt_sig: AtomicU64::new(0),
            dismissed_prompt_sig: AtomicU64::new(0),
            input_gen: AtomicU64::new(0),
            last_input_ms: AtomicU64::new(0),
            observed_exit: AtomicU64::new(0),
            exit_finalized: AtomicBool::new(false),
            has_exit_watcher: AtomicBool::new(false),
            last_exit_poll_ms: AtomicU64::new(0),
            is_visible: AtomicBool::new(true),
            grid_generation: AtomicU64::new(0),
            turn_count: AtomicU32::new(0),
            active_working_ms: AtomicU64::new(0),
            ended_wall_secs: AtomicU64::new(u64::MAX),
            telemetry_hints: Mutex::new(TelemetryHints::new()),
        };

        let tx_lines = sess.extract_clean_transcript(100);
        assert!(tx_lines.iter().any(|l| l == "line-00"));
        assert!(tx_lines.iter().any(|l| l == "line-24"));
        assert!(
            tx_lines
                .iter()
                .any(|l| l == "wrapped-prefix-1234567890-suffix"),
            "Expected wrapped line to be joined cleanly, got: {tx_lines:?}"
        );
    }

    #[test]
    fn prompt_attention_ignores_diff_lines_and_finds_bottom_tui_dialog() {
        let mut parser = vt100::Parser::new(20, 80, SCROLLBACK_LINES);
        parser.process(
            b"+ if ans.contains(\"[y/n]\") {\r\n- // press enter to continue\r\n",
        );
        assert!(
            detect_prompt_attention(&mut parser).is_none(),
            "Diff/code lines must not trigger false-positive NeedsYou!"
        );

        // Simulate TUI dialog above 3-row footer with cursor parked at top-left
        parser.process(
            "\x1b[2J\x1b[13;1H│ Do you want to proceed?\r\n│ 1. Yes (Allow once)\r\n│ 2. No\r\n\x1b[20;1HStatus bar footer\x1b[1;1H"
                .as_bytes(),
        );
        assert!(
            detect_prompt_attention(&mut parser).is_some(),
            "TUI dialog in bottom 12 rows must trigger NeedsYou even when cursor is parked at (0,0)!"
        );
    }

    #[test]
    fn custom_shell_rejects_positional_command_injection() {
        assert!(validate_custom_shell_args(&["-NoProfile".into()]).is_ok());
        assert!(validate_custom_shell_args(&["echo".into(), "hi".into()]).is_err());
        assert!(validate_custom_shell_args(&["-Command".into(), "calc".into()]).is_err());
        assert!(validate_custom_shell_args(&["-NoProfile;calc".into()]).is_err());
    }

    fn make_test_session(
        child: Option<Box<dyn Child + Send + Sync>>,
        killer: Box<dyn ChildKiller + Send + Sync>,
    ) -> TerminalSession {
        let parser = vt100::Parser::new(6, 40, SCROLLBACK_LINES);
        let (tx, _rx) = mpsc::sync_channel(4);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: 6,
                cols: 40,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        TerminalSession {
            id: "test-mock".into(),
            pid: None,
            agent: AgentType::Custom,
            is_fallback_shell: false,
            fallback_reason: None,
            cwd: ".".into(),
            started_at: Instant::now(),
            parser: Mutex::new(parser),
            input_tx: Mutex::new(Some(tx)),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            child: Mutex::new(child),
            ctx: egui::Context::default(),
            exited: Mutex::new(None),
            size: Mutex::new((40, 6)),
            history_lines: Mutex::new(VecDeque::new()),
            last_raw_output_ms: AtomicU64::new(0),
            last_output_ms: AtomicU64::new(0),
            burst_bytes: AtomicUsize::new(0),
            unreviewed_done: AtomicBool::new(false),
            needs_attention: AtomicBool::new(false),
            attention_since_ms: AtomicU64::new(0),
            active_prompt_sig: AtomicU64::new(0),
            dismissed_prompt_sig: AtomicU64::new(0),
            input_gen: AtomicU64::new(0),
            last_input_ms: AtomicU64::new(0),
            observed_exit: AtomicU64::new(0),
            exit_finalized: AtomicBool::new(false),
            has_exit_watcher: AtomicBool::new(false),
            last_exit_poll_ms: AtomicU64::new(0),
            is_visible: AtomicBool::new(true),
            grid_generation: AtomicU64::new(0),
            turn_count: AtomicU32::new(0),
            active_working_ms: AtomicU64::new(0),
            ended_wall_secs: AtomicU64::new(u64::MAX),
            telemetry_hints: Mutex::new(TelemetryHints::new()),
        }
    }

    #[test]
    fn mock_child_exit_detected_without_eof_and_terminate_never_blocks_on_child() {
        let exited_flag = Arc::new(AtomicBool::new(false));
        let kills = Arc::new(AtomicUsize::new(0));
        let child = MockChild {
            exited: Arc::clone(&exited_flag),
            code: 7,
            kills: Arc::clone(&kills),
        };
        let killer = child.clone_killer();
        let sess = make_test_session(Some(Box::new(child)), killer);

        assert_eq!(sess.is_exited(), None);
        assert!(sess.input_tx.lock().unwrap().is_some());
        assert!(sess.master.lock().unwrap().is_some());

        // Child exits cleanly even while PTY pipe has not emitted EOF
        exited_flag.store(true, Ordering::Release);
        sess.last_exit_poll_ms.store(0, Ordering::Release);
        assert_eq!(sess.is_exited(), Some(7));
        assert_eq!(sess.activity_state(true), AgentActivityState::Exited(7));
        assert!(sess.input_tx.lock().unwrap().is_none());
        assert!(sess.master.lock().unwrap().is_none());

        // Duplicate exit finalization stays idempotent (single exit banner)
        sess.finalize_exit(7);
        let transcript = sess.extract_clean_transcript(100);
        let banner_count = transcript
            .iter()
            .filter(|l| l.contains("[Session exited with code 7]"))
            .count();
        assert_eq!(banner_count, 1, "Expected 1 exit banner, got: {transcript:?}");

        // `terminate()` must never acquire or block on `child` mutex
        let kills2 = Arc::new(AtomicUsize::new(0));
        let child2 = MockChild {
            exited: Arc::new(AtomicBool::new(false)),
            code: 0,
            kills: Arc::clone(&kills2),
        };
        let killer2 = child2.clone_killer();
        let sess2 = make_test_session(Some(Box::new(child2)), killer2);
        let _held_child = sess2.child.lock().unwrap();
        sess2.terminate();
        assert_eq!(kills2.load(Ordering::Acquire), 1);
        assert!(sess2.master.lock().unwrap().is_none());
        assert!(sess2.input_tx.lock().unwrap().is_none());
    }

    #[test]
    fn pty_spawn_clean_exit_transitions_is_exited_promptly() {
        let mut mgr = PtyManager::new(egui::Context::default());
        #[cfg(target_os = "windows")]
        let args = vec!["-NoProfile".to_string()];
        #[cfg(not(target_os = "windows"))]
        let args: Vec<String> = Vec::new();

        let sess = mgr
            .spawn(AgentType::Custom, ".", &args, HashMap::new(), 80, 24)
            .expect("custom shell PTY should spawn");

        let prompt_wait_start = Instant::now();
        while !sess.is_ready_for_brief() && prompt_wait_start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(25));
        }

        sess.write_str("echo CONPTY_DONE; exit 0\r");

        let exit_wait_start = Instant::now();
        while sess.is_exited().is_none() && exit_wait_start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }

        assert_eq!(sess.is_exited(), Some(0), "Expected clean exit 0 promptly");
        assert_eq!(*sess.exited.lock().unwrap(), Some(0));
        assert_eq!(sess.activity_state(true), AgentActivityState::Exited(0));
        assert!(sess.master.lock().unwrap().is_none());
        assert!(sess.input_tx.lock().unwrap().is_none());

        mgr.kill_all();
    }

    #[test]
    fn telemetry_summary_extracts_aider_and_general_hints_turns_and_active_secs() {
        let killer: Box<dyn ChildKiller + Send + Sync> = Box::new(DummyKiller);
        let sess = make_test_session(None, killer);

        sess.paste_and_submit("explain the architecture", true);
        sess.write_str("run tests\r");
        sess.paste_text("multi\nline\npaste_without_submit");
        sess.active_working_ms.store(4200, Ordering::Release);

        {
            let mut p = sess.parser.lock().unwrap();
            process_with_scrollback_capture(
                &mut p,
                &sess.history_lines,
                b"Tokens: 12k sent, 1.5k received. Cost: $0.04 message, $0.18 session.\r\n",
            );
        }

        let summary = sess.telemetry_summary();
        assert_eq!(summary.turn_count, 2);
        assert_eq!(summary.active_working_secs, 4);
        assert_eq!(summary.estimated_cost_usd, Some(0.18));
        assert_eq!(
            summary.tokens_hint.as_deref(),
            Some("12k sent, 1.5k received")
        );

        // Diff lines must not pollute cost hints; general dollar hint still works
        let diff_only = vec![
            "+ let price = $9.99;".to_string(),
            "- Cost: $8.88".to_string(),
            "Run complete ($0.42)".to_string(),
            "Total tokens: 33.1k tokens used".to_string(),
        ];
        let (cost2, tok2) = scan_telemetry_hints(&diff_only);
        assert_eq!(cost2, Some(0.42));
        assert_eq!(tok2.as_deref(), Some("33.1k tokens used"));
    }

    #[test]
    fn visibility_grid_generation_scrollback_tail_and_prompt_preview() {
        let killer: Box<dyn ChildKiller + Send + Sync> = Box::new(DummyKiller);
        let sess = make_test_session(None, killer);

        assert!(sess.is_visible.load(Ordering::Acquire));
        sess.set_visible(false);
        assert!(!sess.is_visible.load(Ordering::Acquire));
        sess.set_visible(true);
        assert!(sess.is_visible.load(Ordering::Acquire));

        let g0 = sess.grid_generation();
        sess.resize(100, 30);
        assert!(sess.grid_generation() > g0);

        {
            let mut p = sess.parser.lock().unwrap();
            let mut stream = String::new();
            for i in 0..10 {
                stream.push_str(&format!("out-{i:02}\r\n"));
            }
            stream.push_str("Bash: rm -rf ./build\r\n");
            stream.push_str("Do you want to proceed?\r\n");
            stream.push_str("[y/n]\r\n");
            process_with_scrollback_capture(&mut p, &sess.history_lines, stream.as_bytes());
        }

        let tail = sess.extract_scrollback_tail(5);
        assert_eq!(tail.len(), 5);
        assert_eq!(tail.last().map(String::as_str), Some("[y/n]"));

        let preview = sess.prompt_preview_snippet();
        assert_eq!(
            preview,
            "Bash: rm -rf ./build\nDo you want to proceed?\n[y/n]"
        );

        let g_before_clear = sess.grid_generation();
        sess.clear_display();
        assert!(sess.grid_generation() > g_before_clear);
        assert!(sess.extract_scrollback_tail(10).is_empty());
    }

    #[test]
    fn command_builders_support_codex_gemini_aider_and_inject_truecolor_env() {
        for agent in [
            AgentType::Codex,
            AgentType::Gemini,
            AgentType::Aider,
            AgentType::Claude,
            AgentType::Agy,
            AgentType::OpenCode,
            AgentType::Hermes,
            AgentType::Custom,
        ] {
            let defaults = agent_env_defaults(agent);
            assert!(defaults.contains(&("TERM", "xterm-256color")));
            assert!(defaults.contains(&("COLORTERM", "truecolor")));

            if agent != AgentType::Custom {
                assert!(build_agent_command(agent, &["--help".into()]).is_ok());
                assert!(build_agent_command(agent, &["--bad&arg".into()]).is_err());
            }
        }
    }

    #[derive(Debug)]
    struct DummyKiller;
    impl ChildKiller for DummyKiller {
        fn kill(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(DummyKiller)
        }
    }

    #[derive(Debug)]
    struct MockKiller(Arc<AtomicUsize>);
    impl ChildKiller for MockKiller {
        fn kill(&mut self) -> std::io::Result<()> {
            self.0.fetch_add(1, Ordering::AcqRel);
            Ok(())
        }
        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(MockKiller(Arc::clone(&self.0)))
        }
    }

    #[derive(Debug)]
    struct MockChild {
        exited: Arc<AtomicBool>,
        code: u32,
        kills: Arc<AtomicUsize>,
    }
    impl ChildKiller for MockChild {
        fn kill(&mut self) -> std::io::Result<()> {
            self.kills.fetch_add(1, Ordering::AcqRel);
            self.exited.store(true, Ordering::Release);
            Ok(())
        }
        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            Box::new(MockKiller(Arc::clone(&self.kills)))
        }
    }
    impl Child for MockChild {
        fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
            if self.exited.load(Ordering::Acquire) {
                Ok(Some(portable_pty::ExitStatus::with_exit_code(self.code)))
            } else {
                Ok(None)
            }
        }
        fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
            Ok(portable_pty::ExitStatus::with_exit_code(self.code))
        }
        fn process_id(&self) -> Option<u32> {
            None
        }
        #[cfg(windows)]
        fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
            None
        }
    }
}
