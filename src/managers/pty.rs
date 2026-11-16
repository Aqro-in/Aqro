use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::managers::agents::resolve_binary_path;
use crate::managers::{apply_no_window, system32_exe};
use crate::types::{AgentActivityState, AgentType};

pub const SCROLLBACK_LINES: usize = 10_000;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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

pub struct TerminalSession {
    pub id: String,
    pub pid: Option<u32>,
    #[allow(dead_code)]
    pub agent: AgentType,
    pub is_fallback_shell: bool,
    pub cwd: String,
    pub started_at: Instant,
    pub parser: Mutex<vt100::Parser>,
    input_tx: SyncSender<Vec<u8>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pub exited: Mutex<Option<u32>>,
    pub scroll_offset: Mutex<usize>,
    size: Mutex<(u16, u16)>,
    last_output_ms: AtomicU64,
    had_significant_burst: AtomicBool,
    unreviewed_done: AtomicBool,
    needs_attention: AtomicBool,
}

impl TerminalSession {
    /// Non-blocking PTY stdin dispatch — never stalls the GPU UI thread even if child pipe is full
    pub fn write_bytes(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.needs_attention.store(false, Ordering::Relaxed);
        self.unreviewed_done.store(false, Ordering::Relaxed);
        let _ = self.input_tx.try_send(bytes.to_vec());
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
        let clean = sanitize_paste_payload(text);
        let trimmed = clean.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() && !submit_enter {
            return;
        }

        self.needs_attention.store(false, Ordering::Relaxed);
        self.unreviewed_done.store(false, Ordering::Relaxed);

        let bracketed = self
            .parser
            .lock()
            .map(|p| p.screen().bracketed_paste())
            .unwrap_or(false);

        if !trimmed.is_empty() {
            if bracketed {
                let normalized = trimmed.replace("\r\n", "\n");
                let mut payload = Vec::with_capacity(normalized.len() + 16);
                payload.extend_from_slice(b"\x1b[200~");
                payload.extend_from_slice(normalized.as_bytes());
                payload.extend_from_slice(b"\x1b[201~");
                let _ = self.input_tx.try_send(payload);
            } else {
                let normalized = trimmed.replace("\r\n", "\r").replace('\n', "\r");
                let _ = self.input_tx.try_send(normalized.into_bytes());
            }
        }

        if submit_enter {
            let _ = self.input_tx.try_send(b"\r".to_vec());
        }
    }

    pub fn mark_reviewed(&self) {
        self.unreviewed_done.store(false, Ordering::Relaxed);
    }

    pub fn is_ready_for_brief(&self) -> bool {
        let last = self.last_output_ms.load(Ordering::Relaxed);
        let up = self.started_at.elapsed().as_millis() as u64;
        if up < 900 {
            return false;
        }
        // Either TUI finished initial startup render (quiet for >350ms) or 3.2s max elapsed
        (last > 0 && now_epoch_ms().saturating_sub(last) > 350) || up > 3200
    }

    pub fn activity_state(&self, is_truly_visible_and_focused: bool) -> AgentActivityState {
        if let Some(code) = self.is_exited() {
            return AgentActivityState::Exited(code);
        }

        let last = self.last_output_ms.load(Ordering::Relaxed);
        let elapsed_ms = now_epoch_ms().saturating_sub(last);
        let uptime_ms = self.started_at.elapsed().as_millis() as u64;

        if last > 0 && elapsed_ms < 1100 && uptime_ms > 900 {
            return AgentActivityState::Working;
        }

        if self.needs_attention.load(Ordering::Relaxed) && elapsed_ms >= 250 {
            return AgentActivityState::NeedsYou;
        }

        if is_truly_visible_and_focused {
            self.unreviewed_done.store(false, Ordering::Relaxed);
        } else if self.had_significant_burst.load(Ordering::Relaxed)
            && self.unreviewed_done.load(Ordering::Relaxed)
        {
            return AgentActivityState::Done;
        }

        AgentActivityState::Idle
    }

    /// Reads visible screen lines cleanly without mutating user scrollback state
    pub fn extract_clean_transcript(&self, max_lines: usize) -> Vec<String> {
        let Ok(parser) = self.parser.lock() else {
            return Vec::new();
        };
        let screen = parser.screen();
        let (rows, cols) = screen.size();
        let mut lines = Vec::new();
        for r in 0..rows {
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
            let trimmed = row_txt.trim_end().to_string();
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

    pub fn resize(&self, cols: u16, rows: u16) {
        let cols = cols.clamp(12, 500);
        let rows = rows.clamp(4, 300);

        if let Ok(mut cur) = self.size.lock() {
            if *cur == (cols, rows) {
                return;
            }
            *cur = (cols, rows);
        }

        if let Ok(master) = self.master.lock() {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        if let Ok(mut parser) = self.parser.lock() {
            parser.set_size(rows, cols);
        }
    }

    pub fn clear_display(&self) {
        if let Ok(mut parser) = self.parser.lock() {
            parser.process(b"\x1b[2J\x1b[H");
        }
        if let Ok(mut off) = self.scroll_offset.lock() {
            *off = 0;
        }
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
        parser.set_scrollback(next);
        let actual = parser.screen().scrollback();
        if let Ok(mut off) = self.scroll_offset.lock() {
            *off = actual;
        }
    }

    pub fn reset_scrollback(&self) {
        if let Ok(mut parser) = self.parser.lock() {
            if parser.screen().scrollback() > 0 {
                parser.set_scrollback(0);
            }
        }
        if let Ok(mut off) = self.scroll_offset.lock() {
            *off = 0;
        }
    }

    pub fn is_exited(&self) -> Option<u32> {
        self.exited.lock().ok().and_then(|g| *g)
    }

    pub fn terminate(&self) {
        // Skip external PID kill if already exited to prevent PID reuse collateral kills
        if self.is_exited().is_some() {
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
        }
        if let Ok(mut k) = self.killer.lock() {
            let _ = k.kill();
        }
    }
}

/// Inspects only the active cursor line & immediate bottom prompt line (avoiding stale scrolled `[y/n]` false positives)
fn detect_prompt_attention(parser: &mut vt100::Parser) -> bool {
    let prev_sb = parser.screen().scrollback();
    if prev_sb > 0 {
        parser.set_scrollback(0);
    }
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let (cur_r, _) = screen.cursor_position();

    let mut found = false;
    let start_r = cur_r.saturating_sub(2);
    let end_r = (cur_r + 2).min(rows);

    for r in start_r..end_r {
        let mut line = String::with_capacity(cols as usize);
        for c in 0..cols {
            if let Some(cell) = screen.cell(r, c) {
                let s = cell.contents();
                if s.is_empty() {
                    line.push(' ');
                } else {
                    line.push_str(&s);
                }
            }
        }
        let trimmed = line.trim().to_lowercase();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains("[y/n]")
            || trimmed.contains("(y/n)")
            || trimmed.contains("y/n?")
            || trimmed.contains("do you want to proceed")
            || trimmed.contains("allow once")
            || trimmed.contains("allow always")
            || trimmed.contains("approve this")
            || trimmed.contains("requires confirmation")
            || trimmed.contains("press enter to continue")
            || trimmed.contains("yes, allow")
        {
            found = true;
            break;
        }
    }

    if prev_sb > 0 {
        parser.set_scrollback(prev_sb);
    }
    found
}

pub struct PtyManager {
    sessions: HashMap<String, Arc<TerminalSession>>,
    ctx: egui::Context,
}

impl PtyManager {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            sessions: HashMap::new(),
            ctx,
        }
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
        let cols = cols.clamp(20, 500);
        let rows = rows.clamp(8, 300);

        // Security: Validate custom CLI flags against shell/cmd metacharacters (CVE-2024-24576 BatBadBut defense)
        for arg in args {
            if arg.contains(['&', '|', '<', '>', '^', '%', '!', '\n', '\r', '\0']) {
                return Err(format!(
                    "Rejected unsafe shell metacharacter in CLI argument: '{arg}'"
                ));
            }
        }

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

        let (mut cmd, banner_notice, mut is_fallback) = build_agent_command(agent, args);
        cmd.cwd(&valid_cwd);
        for (k, v) in &scoped_env {
            cmd.env(k, v);
        }

        let mut child = match pair.slave.spawn_command(cmd) {
            Ok(c) => c,
            Err(primary_err) => {
                is_fallback = true;
                let fallback_shell = if cfg!(target_os = "windows") {
                    system32_exe("powershell.exe")
                } else {
                    "bash".to_string()
                };
                let mut fb = CommandBuilder::new(fallback_shell);
                fb.cwd(&valid_cwd);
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
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("PTY reader clone error: {e}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("PTY writer error: {e}"))?;

        // Dedicated non-blocking writer thread per session
        let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(512);
        std::thread::spawn(move || {
            while let Ok(chunk) = input_rx.recv() {
                if writer.write_all(&chunk).is_err() || writer.flush().is_err() {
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
            cwd: valid_cwd,
            started_at: Instant::now(),
            parser: Mutex::new(parser),
            input_tx,
            master: Mutex::new(pair.master),
            killer: Mutex::new(killer),
            exited: Mutex::new(None),
            scroll_offset: Mutex::new(0),
            size: Mutex::new((cols, rows)),
            last_output_ms: AtomicU64::new(0),
            had_significant_burst: AtomicBool::new(false),
            unreviewed_done: AtomicBool::new(false),
            needs_attention: AtomicBool::new(false),
        });

        // Reader thread isolated with catch_unwind + 60Hz repaint throttling + lock-free child.wait()
        let session_weak = Arc::downgrade(&session);
        let ctx_clone = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut buf = [0u8; 16384];
                let mut cumulative_bytes = 0usize;
                let mut last_repaint = Instant::now();
                let mut last_prompt_scan = Instant::now();

                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Some(sess) = session_weak.upgrade() else {
                                break;
                            };
                            let should_scan = last_prompt_scan.elapsed().as_millis() >= 120 || n < 512;
                            let mut prompt_blocked = sess.needs_attention.load(Ordering::Relaxed);

                            if let Ok(mut p) = sess.parser.lock() {
                                let prev_sb = p.screen().scrollback();
                                p.process(&buf[..n]);
                                if prev_sb > 0 {
                                    p.set_scrollback(prev_sb);
                                }
                                if should_scan {
                                    prompt_blocked = detect_prompt_attention(&mut p);
                                    last_prompt_scan = Instant::now();
                                }
                            }

                            if sess.started_at.elapsed().as_millis() > 900 {
                                cumulative_bytes = cumulative_bytes.saturating_add(n);
                                sess.last_output_ms.store(now_epoch_ms(), Ordering::Relaxed);
                                if cumulative_bytes > 180 {
                                    sess.had_significant_burst.store(true, Ordering::Relaxed);
                                    sess.unreviewed_done.store(true, Ordering::Relaxed);
                                }
                            }
                            sess.needs_attention.store(prompt_blocked, Ordering::Relaxed);

                            if last_repaint.elapsed().as_millis() >= 16 {
                                ctx_clone.request_repaint();
                                last_repaint = Instant::now();
                            }
                        }
                        Err(_) => break,
                    }
                }

                let code = child.wait().map(|s| s.exit_code()).unwrap_or(0);
                if let Some(sess) = session_weak.upgrade() {
                    if let Ok(mut ex) = sess.exited.lock() {
                        *ex = Some(code);
                    }
                    if let Ok(mut p) = sess.parser.lock() {
                        let msg = format!(
                            "\r\n\x1b[38;5;244m[Session exited with code {code}]\x1b[0m\r\n"
                        );
                        p.process(msg.as_bytes());
                    }
                    ctx_clone.request_repaint();
                }
            }));
        });

        self.sessions.insert(session_id, Arc::clone(&session));
        Ok(session)
    }

    pub fn kill(&mut self, session_id: &str) {
        if let Some(sess) = self.sessions.remove(session_id) {
            std::thread::spawn(move || {
                sess.terminate();
            });
        }
    }

    /// Batches all active PIDs into a single fast `taskkill` call (reaping 20 agent trees in ~80ms instead of 5s!)
    pub fn kill_all(&mut self) {
        let all: Vec<Arc<TerminalSession>> = self.sessions.drain().map(|(_, v)| v).collect();
        if all.is_empty() {
            return;
        }

        #[cfg(target_os = "windows")]
        {
            let mut tk = Command::new(system32_exe("taskkill.exe"));
            tk.args(["/F", "/T"]);
            let mut has_pids = false;
            for sess in &all {
                if sess.is_exited().is_none() {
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

        for sess in all {
            if sess.is_exited().is_none() {
                if let Ok(mut k) = sess.killer.lock() {
                    let _ = k.kill();
                }
            }
        }
    }
}

impl Drop for PtyManager {
    fn drop(&mut self) {
        self.kill_all();
    }
}

fn build_agent_command(
    agent: AgentType,
    args: &[String],
) -> (CommandBuilder, Option<String>, bool) {
    if agent == AgentType::Custom {
        #[cfg(target_os = "windows")]
        {
            let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
            c.arg("-NoLogo");
            for a in args {
                c.arg(a);
            }
            return (c, None, false);
        }
        #[cfg(not(target_os = "windows"))]
        {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string());
            let mut c = CommandBuilder::new(shell);
            for a in args {
                c.arg(a);
            }
            return (c, None, false);
        }
    }

    if let Some(bin_path) = resolve_binary_path(agent.as_str()) {
        let lower = bin_path.to_lowercase();
        #[cfg(target_os = "windows")]
        {
            if lower.ends_with(".cmd") || lower.ends_with(".bat") {
                let mut c = CommandBuilder::new(system32_exe("cmd.exe"));
                c.args(["/D", "/C", &bin_path]);
                for a in args {
                    c.arg(a);
                }
                return (c, None, false);
            } else if lower.ends_with(".ps1") {
                let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
                c.args(["-NoLogo", "-NoProfile", "-File", &bin_path]);
                for a in args {
                    c.arg(a);
                }
                return (c, None, false);
            }
        }

        let mut c = CommandBuilder::new(&bin_path);
        for a in args {
            c.arg(a);
        }
        (c, None, false)
    } else {
        let notice = format!(
            "\x1b[38;2;212;175;55m[Aqro]\x1b[0m '{}' CLI is not installed on PATH — opened fallback shell.\r\n",
            agent.as_str()
        );
        #[cfg(target_os = "windows")]
        {
            let mut c = CommandBuilder::new(system32_exe("powershell.exe"));
            c.arg("-NoLogo");
            (c, Some(notice), true)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string());
            (CommandBuilder::new(shell), Some(notice), true)
        }
    }
}
