use egui::{
    CornerRadius, CursorIcon, FontId, Key, Margin, Modifiers, RichText, Sense, Stroke, TextFormat,
    Ui,
};
use std::collections::HashMap;

use crate::managers::pty::PtyManager;
use crate::theme::{border_muted, border_subtle, paint_focus_ring, palette, with_alpha};
use crate::types::{AgentActivityState, AgentType, Workspace};
use crate::ui::icons::{ui_icon, ui_status_orb, Icon};
use crate::ui::syntax::{detect_lang_from_path, highlight_line_to_job};
use crate::ui::thread_parser::{parse_transcript_blocks, ThreadBlock};

#[derive(Default)]
pub struct ThreadUiState {
    pub composer_input: String,
    pub append_enter: bool,
    pub drafts: HashMap<String, String>,
    pub collapsed_tools: HashMap<u64, bool>,
    pub cached_transcript: (String, u64, Vec<String>, Vec<ThreadBlock>),
    active_draft_session: String,
}

impl ThreadUiState {
    pub fn new() -> Self {
        Self {
            append_enter: true,
            ..Default::default()
        }
    }
}

pub enum ThreadAction {
    None,
    SwitchToCodeMode,
    FocusPane(String),
    SendRawBytes {
        session_id: String,
        bytes: Vec<u8>,
    },
    PastePrompt {
        session_id: String,
        text: String,
        submit_enter: bool,
    },
    SaveSnapshotToScratchpad(String),
    OpenHandoff(String),
    OpenLauncher,
    Toast(String, bool),
}

fn pane_sort_key(id: &str) -> (u64, &str) {
    let num = id
        .rsplit_once('-')
        .and_then(|(_, tail)| tail.parse::<u64>().ok())
        .unwrap_or(u64::MAX);
    (num, id)
}

fn hash_tool_key(session_id: &str, idx: usize, tool: &str, target: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for part in [session_id.as_bytes(), tool.as_bytes(), target.as_bytes()] {
        for b in part {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= idx as u64;
    h.wrapping_mul(0x100000001b3)
}

fn copy_text_with_toast(text: &str, what: &str) -> ThreadAction {
    match arboard::Clipboard::new() {
        Ok(mut cb) => {
            if cb.set_text(text.to_string()).is_ok() {
                ThreadAction::Toast(format!("Copied {what} to clipboard"), false)
            } else {
                ThreadAction::Toast(format!("Failed writing {what} to clipboard"), true)
            }
        }
        Err(e) => ThreadAction::Toast(format!("Clipboard unavailable: {e}"), true),
    }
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

pub fn render_thread_view(
    ui: &mut Ui,
    ws: &Workspace,
    pty_mgr: &PtyManager,
    state: &mut ThreadUiState,
) -> ThreadAction {
    let mut action = ThreadAction::None;
    let p = palette();

    egui::Frame::new()
        .fill(p.bg_base)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            let mut panes: Vec<_> = ws.panes.values().collect();
            panes.sort_by(|a, b| pane_sort_key(&a.id).cmp(&pane_sort_key(&b.id)));

            if panes.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(70.0);
                    ui_icon(ui, Icon::ThreadView, 28.0, p.accent_primary);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No Active Agent Thread")
                            .color(p.fg_primary)
                            .size(16.0)
                            .strong(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Spawn an agent session to inspect its structured output stream and compose natural-language briefs.",
                            )
                            .color(p.fg_muted),
                        )
                        .wrap(),
                    );
                    ui.add_space(12.0);
                    let btn = egui::Button::new(
                        RichText::new("+ Launch Agent Session")
                            .color(p.fg_on_accent)
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add(btn).clicked() {
                        action = ThreadAction::OpenLauncher;
                    }
                });
                return;
            }

            let active_pane = ws
                .active_pane_id
                .as_ref()
                .and_then(|pid| ws.panes.get(pid))
                .unwrap_or(panes[0]);

            // Sync per-session composer draft cleanly when switching active sessions
            if state.active_draft_session != active_pane.session_id {
                if !state.active_draft_session.is_empty() {
                    if state.composer_input.is_empty() {
                        state.drafts.remove(&state.active_draft_session);
                    } else {
                        state.drafts.insert(
                            state.active_draft_session.clone(),
                            state.composer_input.clone(),
                        );
                    }
                }
                state.composer_input = state
                    .drafts
                    .get(&active_pane.session_id)
                    .cloned()
                    .unwrap_or_default();
                state.active_draft_session = active_pane.session_id.clone();
            }

            // Count duplicates per agent type so multi-agent pills remain distinguishable
            let mut agent_totals: HashMap<AgentType, usize> = HashMap::new();
            for pn in &panes {
                *agent_totals.entry(pn.agent).or_insert(0) += 1;
            }
            let mut agent_seen: HashMap<AgentType, usize> = HashMap::new();

            // Top Agent Selector & View Mode Switcher (adapts cleanly to narrow viewports)
            let wide_strip = ui.available_width() >= 390.0;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SESSION:")
                        .color(p.fg_muted)
                        .monospace()
                        .size(10.5),
                );
                let reserved = if wide_strip { 220.0 } else { 70.0 };
                let max_strip_w = (ui.available_width() - reserved).max(110.0);
                egui::ScrollArea::horizontal()
                    .id_salt("thread_sessions_strip_scroll")
                    .max_width(max_strip_w)
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for pane in &panes {
                                let idx_for_agent = {
                                    let entry = agent_seen.entry(pane.agent).or_insert(0);
                                    *entry += 1;
                                    *entry
                                };
                                let selected = pane.id == active_pane.id;
                                let st = pty_mgr
                                    .get(&pane.session_id)
                                    .map(|s| s.activity_state(false))
                                    .unwrap_or(AgentActivityState::Idle);

                                let pill_title = if let Some(ref alias) = pane.profile_alias {
                                    format!("{} [{alias}]", pane.agent.display_name())
                                } else if agent_totals.get(&pane.agent).copied().unwrap_or(0) > 1 {
                                    format!("{} #{idx_for_agent}", pane.agent.display_name())
                                } else {
                                    pane.agent.display_name().to_string()
                                };

                                let mut tip = format!(
                                    "{} — {}\nFolder: {}",
                                    pane.agent.display_name(),
                                    st.label(),
                                    pane.cwd
                                );
                                if let Some(ref wt) = pane.worktree_branch {
                                    tip.push_str(&format!("\nWorktree: {wt}"));
                                }
                                if let Some(ref al) = pane.profile_alias {
                                    tip.push_str(&format!("\nProfile: {al}"));
                                }

                                let pill = egui::Frame::new()
                                    .fill(if selected { p.bg_card } else { p.bg_surface })
                                    .stroke(Stroke::new(
                                        1.0,
                                        if selected {
                                            p.accent_primary
                                        } else {
                                            border_subtle()
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(9, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ui_status_orb(ui, st);
                                            ui.label(
                                                RichText::new(pill_title)
                                                    .color(if selected {
                                                        p.fg_primary
                                                    } else {
                                                        p.fg_secondary
                                                    })
                                                    .size(12.0)
                                                    .strong(),
                                            );
                                            if state
                                                .drafts
                                                .get(&pane.session_id)
                                                .is_some_and(|d| !d.trim().is_empty())
                                            {
                                                ui.label(
                                                    RichText::new("•")
                                                        .color(p.accent_primary)
                                                        .size(11.0)
                                                        .strong(),
                                                );
                                            }
                                        });
                                    })
                                    .response
                                    .interact(Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(tip);
                                paint_focus_ring(ui, pill.rect, 7, &pill);
                                let key_act = pill.has_focus()
                                    && ui.input_mut(|i| {
                                        i.consume_key(Modifiers::NONE, Key::Enter)
                                            || i.consume_key(Modifiers::NONE, Key::Space)
                                    });
                                if pill.clicked() || key_act {
                                    action = ThreadAction::FocusPane(pane.id.clone());
                                }
                            }
                        });
                    });

                if wide_strip {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("⫼ View in Tiled Grid").clicked() {
                            action = ThreadAction::SwitchToCodeMode;
                        }
                    });
                }
            });

            if !wide_strip {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("⫼ View in Tiled Grid").clicked() {
                        action = ThreadAction::SwitchToCodeMode;
                    }
                });
            }

            ui.add_space(8.0);

            let Some(sess) = pty_mgr.get(&active_pane.session_id) else {
                egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0, p.status_error))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Session unavailable or disconnected")
                                .color(p.status_error)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(&active_pane.cwd)
                                .color(p.fg_muted)
                                .monospace()
                                .size(11.0),
                        );
                        ui.add_space(6.0);
                        if ui.button("⫼ View in Tiled Grid").clicked() {
                            action = ThreadAction::SwitchToCodeMode;
                        }
                    });
                return;
            };

            let live_state = sess.activity_state(false);
            let is_alive = sess.is_exited().is_none();
            let telemetry = sess.telemetry_summary();

            // Generation-cached scrollback extraction & block parsing
            let gen = sess.grid_generation();
            if state.cached_transcript.0 != active_pane.session_id
                || state.cached_transcript.1 != gen
            {
                let lines = sess.extract_scrollback_tail(600);
                let blocks = parse_transcript_blocks(&lines);
                state.cached_transcript =
                    (active_pane.session_id.clone(), gen, lines, blocks);
            }
            let full_transcript = state.cached_transcript.2.join("\n");
            let has_transcript = !full_transcript.trim().is_empty();
            let mut user_interacted = false;

            // Action & Quick-Response Bar
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(
                    1.0,
                    if live_state == AgentActivityState::NeedsYou {
                        p.status_needs_you
                    } else {
                        border_subtle()
                    },
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui_status_orb(ui, live_state);
                        ui.label(
                            RichText::new(format!(
                                "{} • {}",
                                active_pane.agent.display_name(),
                                live_state.label()
                            ))
                            .color(p.fg_primary)
                            .strong(),
                        );

                        let mut tele_parts = vec![format!(
                            "{} · {}t",
                            format_duration_compact(telemetry.wall_elapsed_secs),
                            telemetry.turn_count
                        )];
                        if let Some(cost) = telemetry.estimated_cost_usd {
                            tele_parts.push(format!("${cost:.2}"));
                        }
                        let tele_txt = tele_parts.join(" · ");
                        ui.label(
                            RichText::new(tele_txt)
                                .color(p.fg_dim)
                                .monospace()
                                .size(10.5),
                        );

                        ui.add(
                            egui::Label::new(
                                RichText::new(&active_pane.cwd)
                                    .color(p.fg_muted)
                                    .monospace()
                                    .size(11.0),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&active_pane.cwd);
                    });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().button_padding = egui::vec2(7.0, 2.0);
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);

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
                            .on_hover_text("Send 'y' + Enter to active prompt")
                            .on_disabled_hover_text("Session has exited")
                            .clicked()
                        {
                            user_interacted = true;
                            action = ThreadAction::SendRawBytes {
                                session_id: active_pane.session_id.clone(),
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
                            .on_hover_text("Send 'n' + Enter to active prompt")
                            .on_disabled_hover_text("Session has exited")
                            .clicked()
                        {
                            user_interacted = true;
                            action = ThreadAction::SendRawBytes {
                                session_id: active_pane.session_id.clone(),
                                bytes: b"n\r".to_vec(),
                            };
                        }

                        if ui
                            .add_enabled(
                                is_alive,
                                egui::Button::new(
                                    RichText::new("⏹ Interrupt").color(p.status_error),
                                )
                                .small(),
                            )
                            .on_hover_text("Send Ctrl+C")
                            .on_disabled_hover_text("Session has exited")
                            .clicked()
                        {
                            user_interacted = true;
                            action = ThreadAction::SendRawBytes {
                                session_id: active_pane.session_id.clone(),
                                bytes: vec![0x03],
                            };
                        }

                        if ui
                            .add_enabled(
                                has_transcript,
                                egui::Button::new("Copy Transcript").small(),
                            )
                            .on_disabled_hover_text("No transcript output to copy")
                            .clicked()
                        {
                            action = copy_text_with_toast(&full_transcript, "transcript");
                        }

                        if ui
                            .add_enabled(
                                has_transcript,
                                egui::Button::new("Save to Scratchpad").small(),
                            )
                            .on_disabled_hover_text("No transcript output to save")
                            .clicked()
                        {
                            action =
                                ThreadAction::SaveSnapshotToScratchpad(full_transcript.clone());
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("↪ Hand Off")
                                        .color(p.accent_primary)
                                        .strong(),
                                )
                                .small(),
                            )
                            .on_hover_text("Hand off session excerpt & diff context to another agent")
                            .clicked()
                        {
                            action = ThreadAction::OpenHandoff(active_pane.id.clone());
                        }
                    });
                });

            ui.add_space(8.0);

            // Structured Semantic Block Reader
            let reader_h = (ui.available_height() - 144.0).max(100.0);
            egui::Frame::new()
                .fill(p.bg_terminal)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    let blocks = &state.cached_transcript.3;
                    let scroll_out = egui::ScrollArea::vertical()
                        .id_salt(("thread_transcript_reader", &active_pane.session_id))
                        .stick_to_bottom(true)
                        .max_height(reader_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if blocks.is_empty() {
                                ui.label(
                                    RichText::new("Waiting for agent output...")
                                        .color(p.fg_muted)
                                        .monospace(),
                                );
                            } else {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                for (idx, block) in blocks.iter().enumerate() {
                                    match block {
                                        ThreadBlock::UserTurn(txt) => {
                                            render_user_turn_block(ui, &p, txt);
                                        }
                                        ThreadBlock::ToolCall { tool, target, body } => {
                                            if let Some(act) = render_tool_call_block(
                                                ui,
                                                &p,
                                                &active_pane.session_id,
                                                idx,
                                                tool,
                                                target,
                                                body,
                                                &mut state.collapsed_tools,
                                            ) {
                                                action = act;
                                            }
                                        }
                                        ThreadBlock::CodeFence { lang, code } => {
                                            if let Some(act) =
                                                render_code_fence_block(ui, &p, lang, code)
                                            {
                                                action = act;
                                            }
                                        }
                                        ThreadBlock::DiffBlock { header, lines } => {
                                            if let Some(act) =
                                                render_diff_block(ui, &p, header, lines)
                                            {
                                                action = act;
                                            }
                                        }
                                        ThreadBlock::Prose(txt) => {
                                            render_prose_block(ui, &p, txt);
                                        }
                                    }
                                }
                            }
                        });

                    // Gate mark_reviewed cleanly on bottom scroll visibility or user interaction
                    let max_offset =
                        (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
                    let near_bottom =
                        max_offset <= 12.0 || scroll_out.state.offset.y >= (max_offset - 28.0);
                    if near_bottom || user_interacted {
                        sess.mark_reviewed();
                    }
                });

            ui.add_space(8.0);

            // Natural-Language Multiline Prompt Composer
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, border_muted()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    let resp = egui::ScrollArea::vertical()
                        .id_salt("thread_composer_input_scroll")
                        .max_height(74.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut state.composer_input)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(
                                        "Compose a multi-step prompt or instruction for this agent... (Ctrl+Enter to dispatch)",
                                    ),
                            )
                        })
                        .inner;

                    if resp.changed() {
                        if state.composer_input.is_empty() {
                            state.drafts.remove(&active_pane.session_id);
                        } else {
                            state.drafts.insert(
                                active_pane.session_id.clone(),
                                state.composer_input.clone(),
                            );
                        }
                    }

                    let can_send = is_alive && !state.composer_input.trim().is_empty();
                    let popup_open = ui.ctx().memory(|m| m.any_popup_open());
                    let ctrl_enter = can_send
                        && resp.has_focus()
                        && !popup_open
                        && ui.input_mut(|i| {
                            i.consume_key(Modifiers::CTRL, Key::Enter)
                                || i.consume_key(Modifiers::COMMAND, Key::Enter)
                        });

                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut state.append_enter, "Auto-submit (Enter)");
                        let send_btn = egui::Button::new(
                            RichText::new("➤ Dispatch to Agent  (Ctrl+Enter)")
                                .color(p.fg_on_accent)
                                .strong(),
                        )
                        .fill(p.accent_primary);

                        let disabled_tip = if !is_alive {
                            "Session has exited"
                        } else {
                            "Enter a prompt to dispatch"
                        };

                        let clicked = if ui.available_width() >= 225.0 {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_enabled(can_send, send_btn)
                                        .on_disabled_hover_text(disabled_tip)
                                        .clicked()
                                },
                            )
                            .inner
                        } else {
                            ui.add_enabled(can_send, send_btn)
                                .on_disabled_hover_text(disabled_tip)
                                .clicked()
                        };

                        if (clicked || ctrl_enter) && can_send {
                            let payload = state.composer_input.clone();
                            state.composer_input.clear();
                            state.drafts.remove(&active_pane.session_id);
                            sess.mark_reviewed();
                            action = ThreadAction::PastePrompt {
                                session_id: active_pane.session_id.clone(),
                                text: payload,
                                submit_enter: state.append_enter,
                            };
                        }
                    });
                });
        });

    action
}

fn render_user_turn_block(ui: &mut Ui, p: &crate::theme::ThemePalette, text: &str) {
    let resp = egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, with_alpha(p.accent_primary, 95)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("❯")
                        .color(p.accent_primary)
                        .monospace()
                        .strong()
                        .size(13.0),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .color(p.fg_primary)
                            .size(12.5)
                            .strong(),
                    )
                    .wrap(),
                );
            });
        })
        .response;

    let bar_rect = egui::Rect::from_min_max(
        resp.rect.min + egui::vec2(2.0, 3.0),
        egui::Pos2::new(resp.rect.left() + 5.0, resp.rect.bottom() - 3.0),
    );
    ui.painter()
        .rect_filled(bar_rect, CornerRadius::same(2), p.accent_primary);
}

#[allow(clippy::too_many_arguments)]
fn render_tool_call_block(
    ui: &mut Ui,
    p: &crate::theme::ThemePalette,
    session_id: &str,
    idx: usize,
    tool: &str,
    target: &str,
    body: &str,
    collapsed_tools: &mut HashMap<u64, bool>,
) -> Option<ThreadAction> {
    let mut act = None;
    let key = hash_tool_key(session_id, idx, tool, target);
    let line_count = if body.is_empty() {
        0
    } else {
        body.lines().count()
    };
    let default_collapsed = line_count > 6 || body.len() > 360;
    let is_collapsed = *collapsed_tools.entry(key).or_insert(default_collapsed);
    let has_body = !body.trim().is_empty();

    let tool_color = match tool.to_ascii_lowercase().as_str() {
        "edit" | "update" | "write" | "multiedit" | "apply_patch" => p.status_needs_you,
        "bash" | "shell" | "run" => p.accent_primary,
        "read" | "grep" | "glob" | "search" | "find" | "view" => p.status_done,
        _ => p.accent_secondary,
    };

    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0, border_subtle()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if has_body {
                    let chevron = if is_collapsed { "▸" } else { "▾" };
                    let tog = ui
                        .small_button(RichText::new(chevron).color(p.fg_muted).monospace())
                        .on_hover_text(if is_collapsed {
                            "Expand tool output"
                        } else {
                            "Collapse tool output"
                        });
                    if tog.clicked() {
                        collapsed_tools.insert(key, !is_collapsed);
                    }
                }

                egui::Frame::new()
                    .fill(with_alpha(tool_color, 28))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(tool.to_ascii_uppercase())
                                .color(tool_color)
                                .monospace()
                                .size(10.0)
                                .strong(),
                        );
                    });

                if !target.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(target)
                                .color(p.fg_primary)
                                .monospace()
                                .size(11.5),
                        )
                        .truncate(),
                    )
                    .on_hover_text(target);
                }

                if has_body {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(RichText::new("Copy").color(p.fg_muted).size(10.5))
                            .clicked()
                        {
                            act = Some(copy_text_with_toast(body, "tool output"));
                        }
                        if is_collapsed {
                            ui.label(
                                RichText::new(format!("{line_count} lines"))
                                    .color(p.fg_dim)
                                    .monospace()
                                    .size(10.0),
                            );
                        }
                    });
                }
            });

            if has_body && !is_collapsed {
                ui.add_space(5.0);
                let lang = if target.is_empty() {
                    "plain"
                } else {
                    detect_lang_from_path(target)
                };
                let font_id = FontId::monospace(11.5);
                egui::Frame::new()
                    .fill(p.bg_terminal)
                    .stroke(Stroke::new(1.0, border_subtle()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        let max_w = ui.available_width().max(80.0);
                        let lines: Vec<&str> = body.lines().collect();
                        let shown = lines.len().min(120);
                        for line in &lines[..shown] {
                            let line_lang = if line.starts_with('+') || line.starts_with('-') {
                                "diff"
                            } else {
                                lang
                            };
                            let mut job =
                                highlight_line_to_job(line, line_lang, p, font_id.clone());
                            job.wrap.max_width = max_w;
                            ui.label(job);
                        }
                        if lines.len() > shown {
                            ui.label(
                                RichText::new(format!(
                                    "… {} more lines (use Copy to inspect all)",
                                    lines.len() - shown
                                ))
                                .color(p.fg_dim)
                                .size(10.5),
                            );
                        }
                    });
            }
        });

    act
}

fn render_code_fence_block(
    ui: &mut Ui,
    p: &crate::theme::ThemePalette,
    lang: &str,
    code: &str,
) -> Option<ThreadAction> {
    let mut act = None;
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0, border_subtle()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang.to_ascii_uppercase())
                                .color(p.accent_primary)
                                .monospace()
                                .size(10.0)
                                .strong(),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .small_button(
                                        RichText::new("Copy").color(p.fg_secondary).size(10.5),
                                    )
                                    .clicked()
                                {
                                    act = Some(copy_text_with_toast(code, "code block"));
                                }
                            },
                        );
                    });
                });

            egui::Frame::new()
                .fill(p.bg_terminal)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let font_id = FontId::monospace(12.0);
                    let max_w = ui.available_width().max(80.0);
                    for line in code.lines() {
                        let mut job = highlight_line_to_job(line, lang, p, font_id.clone());
                        job.wrap.max_width = max_w;
                        ui.label(job);
                    }
                    if code.is_empty() {
                        ui.label(RichText::new("(empty)").color(p.fg_dim).monospace().size(11.0));
                    }
                });
        });
    act
}

fn render_diff_block(
    ui: &mut Ui,
    p: &crate::theme::ThemePalette,
    header: &str,
    lines: &[String],
) -> Option<ThreadAction> {
    let mut act = None;
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0, border_muted()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui_icon(ui, Icon::SplitDiff, 12.0, p.accent_primary);
                        ui.label(
                            RichText::new("DIFF")
                                .color(p.accent_primary)
                                .monospace()
                                .size(10.0)
                                .strong(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(header)
                                    .color(p.fg_secondary)
                                    .monospace()
                                    .size(11.0),
                            )
                            .truncate(),
                        )
                        .on_hover_text(header);
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .small_button(
                                        RichText::new("Copy").color(p.fg_secondary).size(10.5),
                                    )
                                    .clicked()
                                {
                                    act = Some(copy_text_with_toast(
                                        &lines.join("\n"),
                                        "diff block",
                                    ));
                                }
                            },
                        );
                    });
                });

            egui::Frame::new()
                .fill(p.bg_terminal)
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let font_id = FontId::monospace(12.0);
                    let max_w = ui.available_width().max(80.0);
                    for line in lines {
                        let bg = if line.starts_with('+') && !line.starts_with("+++") {
                            Some(p.diff_added_bg)
                        } else if line.starts_with('-') && !line.starts_with("---") {
                            Some(p.diff_removed_bg)
                        } else {
                            None
                        };
                        let mut job = highlight_line_to_job(line, "diff", p, font_id.clone());
                        job.wrap.max_width = max_w;
                        if let Some(fill) = bg {
                            egui::Frame::new()
                                .fill(fill)
                                .inner_margin(Margin::symmetric(4, 1))
                                .show(ui, |ui| {
                                    ui.set_width(max_w);
                                    ui.label(job);
                                });
                        } else {
                            ui.label(job);
                        }
                    }
                });
        });
    act
}

fn render_prose_block(ui: &mut Ui, p: &crate::theme::ThemePalette, text: &str) {
    let body_font = FontId::proportional(13.0);
    let mono_font = FontId::monospace(12.0);

    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            ui.add_space(4.0);
            continue;
        }

        if let Some(heading) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            let size = if trimmed.starts_with("### ") {
                13.5
            } else if trimmed.starts_with("## ") {
                14.5
            } else {
                15.5
            };
            ui.add(
                egui::Label::new(
                    RichText::new(heading)
                        .color(p.accent_primary)
                        .size(size)
                        .strong(),
                )
                .wrap(),
            );
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix("> ") {
            egui::Frame::new()
                .fill(with_alpha(p.bg_surface, 160))
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(quote)
                                .color(p.fg_muted)
                                .italics()
                                .size(12.5),
                        )
                        .wrap(),
                    );
                });
            continue;
        }

        // Inline backtick code span rendering
        if line.contains('`') {
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = ui.available_width().max(80.0);
            let mut rest = line;
            let mut in_code = false;
            while let Some(pos) = rest.find('`') {
                let seg = &rest[..pos];
                if !seg.is_empty() {
                    let fmt = if in_code {
                        TextFormat {
                            font_id: mono_font.clone(),
                            color: p.accent_bright,
                            background: p.bg_card,
                            ..Default::default()
                        }
                    } else {
                        TextFormat::simple(body_font.clone(), p.fg_primary)
                    };
                    job.append(seg, 0.0, fmt);
                }
                in_code = !in_code;
                rest = &rest[pos + 1..];
            }
            if !rest.is_empty() {
                let fmt = if in_code {
                    TextFormat {
                        font_id: mono_font.clone(),
                        color: p.accent_bright,
                        background: p.bg_card,
                        ..Default::default()
                    }
                } else {
                    TextFormat::simple(body_font.clone(), p.fg_primary)
                };
                job.append(rest, 0.0, fmt);
            }
            ui.label(job);
        } else {
            ui.add(
                egui::Label::new(
                    RichText::new(line)
                        .color(p.fg_primary)
                        .size(13.0),
                )
                .wrap(),
            );
        }
    }
}
