use egui::{CornerRadius, Key, Margin, Modifiers, RichText, Stroke, Ui};

use crate::managers::pty::PtyManager;
use crate::theme::{border_muted, border_subtle, palette};
use crate::types::{AgentActivityState, Workspace};
use crate::ui::icons::{ui_icon, ui_status_orb, Icon};

#[derive(Default)]
pub struct ThreadUiState {
    pub composer_input: String,
    pub append_enter: bool,
}

impl ThreadUiState {
    pub fn new() -> Self {
        Self {
            composer_input: String::new(),
            append_enter: true,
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
    OpenLauncher,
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
        .inner_margin(Margin::symmetric(24, 16))
        .show(ui, |ui| {
            let mut panes: Vec<_> = ws.panes.values().collect();
            panes.sort_by(|a, b| a.id.cmp(&b.id));

            if panes.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui_icon(ui, Icon::ThreadView, 28.0, p.accent_primary);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No Active Agent Thread")
                            .color(p.fg_primary)
                            .size(16.0)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(
                            "Spawn an agent session to inspect its structured output stream and compose natural-language briefs.",
                        )
                        .color(p.fg_muted),
                    );
                    ui.add_space(12.0);
                    let btn = egui::Button::new(
                        RichText::new("+ Launch Agent Session")
                            .color(p.bg_base)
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

            // Top Agent Selector & Quick Action Strip (horizontally scrollable for 15–20 sessions!)
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SESSION:")
                        .color(p.fg_muted)
                        .monospace()
                        .size(10.5),
                );
                let max_strip_w = (ui.available_width() - 165.0).max(160.0);
                egui::ScrollArea::horizontal()
                    .id_salt("thread_sessions_strip_scroll")
                    .max_width(max_strip_w)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for pane in &panes {
                                let selected = pane.id == active_pane.id;
                                let st = pty_mgr
                                    .get(&pane.session_id)
                                    .map(|s| s.activity_state(selected))
                                    .unwrap_or(AgentActivityState::Idle);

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
                                                RichText::new(pane.agent.display_name())
                                                    .color(if selected {
                                                        p.fg_primary
                                                    } else {
                                                        p.fg_secondary
                                                    })
                                                    .size(12.0)
                                                    .strong(),
                                            );
                                        });
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if pill.clicked() {
                                    action = ThreadAction::FocusPane(pane.id.clone());
                                }
                            }
                        });
                    });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⫼ View in Tiled Grid").clicked() {
                        action = ThreadAction::SwitchToCodeMode;
                    }
                });
            });

            ui.add_space(10.0);

            let Some(sess) = pty_mgr.get(&active_pane.session_id) else {
                return;
            };
            sess.mark_reviewed();
            let live_state = sess.activity_state(true);
            let lines = sess.extract_clean_transcript(220);
            let full_transcript = lines.join("\n");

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
                        ui.label(
                            RichText::new(&active_pane.cwd)
                                .color(p.fg_muted)
                                .monospace()
                                .size(11.0),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Save to Scratchpad").clicked()
                                && !full_transcript.is_empty()
                            {
                                action = ThreadAction::SaveSnapshotToScratchpad(
                                    full_transcript.clone(),
                                );
                            }
                            if ui.small_button("Copy Transcript").clicked() {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    let _ = cb.set_text(full_transcript.clone());
                                }
                            }
                            if ui
                                .small_button(RichText::new("⏹ Interrupt").color(p.status_error))
                                .on_hover_text("Send Ctrl+C")
                                .clicked()
                            {
                                action = ThreadAction::SendRawBytes {
                                    session_id: active_pane.session_id.clone(),
                                    bytes: vec![0x03],
                                };
                            }
                            if ui
                                .small_button(RichText::new("✕ Reject (n)").color(p.fg_secondary))
                                .clicked()
                            {
                                action = ThreadAction::SendRawBytes {
                                    session_id: active_pane.session_id.clone(),
                                    bytes: b"n\r".to_vec(),
                                };
                            }
                            if ui
                                .small_button(
                                    RichText::new("✓ Approve (y)")
                                        .color(p.status_working)
                                        .strong(),
                                )
                                .clicked()
                            {
                                action = ThreadAction::SendRawBytes {
                                    session_id: active_pane.session_id.clone(),
                                    bytes: b"y\r".to_vec(),
                                };
                            }
                        });
                    });
                });

            ui.add_space(8.0);

            // Structured Transcript Reader
            let reader_h = (ui.available_height() - 124.0).max(140.0);
            egui::Frame::new()
                .fill(p.bg_terminal)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("thread_transcript_reader")
                        .stick_to_bottom(true)
                        .max_height(reader_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if lines.is_empty() {
                                ui.label(
                                    RichText::new("Waiting for agent output...")
                                        .color(p.fg_muted)
                                        .monospace(),
                                );
                            } else {
                                for line in &lines {
                                    let color = if line.starts_with('+') && !line.starts_with("+++")
                                    {
                                        p.status_working
                                    } else if line.starts_with('-') && !line.starts_with("---") {
                                        p.status_error
                                    } else if line.starts_with('>')
                                        || line.starts_with('❯')
                                        || line.starts_with("PS ")
                                    {
                                        p.accent_primary
                                    } else {
                                        p.fg_primary
                                    };
                                    ui.label(
                                        RichText::new(line)
                                            .color(color)
                                            .monospace()
                                            .size(12.5),
                                    );
                                }
                            }
                        });
                });

            ui.add_space(10.0);

            // Natural-Language Multiline Prompt Composer
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(1.0, border_muted()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut state.composer_input)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text(
                                "Compose a multi-step prompt or instruction for this agent... (Ctrl+Enter to dispatch)",
                            ),
                    );

                    let ctrl_enter = resp.has_focus()
                        && ui.input_mut(|i| {
                            i.consume_key(Modifiers::CTRL, Key::Enter)
                                || i.consume_key(Modifiers::COMMAND, Key::Enter)
                        });

                    ui.horizontal(|ui| {
                        ui.checkbox(&mut state.append_enter, "Auto-submit (Enter)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_send = !state.composer_input.trim().is_empty();
                            let send_btn = egui::Button::new(
                                RichText::new("➤ Dispatch to Agent  (Ctrl+Enter)")
                                    .color(p.bg_base)
                                    .strong(),
                            )
                            .fill(p.accent_primary);

                            if (ui.add_enabled(can_send, send_btn).clicked() || ctrl_enter)
                                && can_send
                            {
                                let payload = state.composer_input.clone();
                                state.composer_input.clear();
                                action = ThreadAction::PastePrompt {
                                    session_id: active_pane.session_id.clone(),
                                    text: payload,
                                    submit_enter: state.append_enter,
                                };
                            }
                        });
                    });
                });
        });

    action
}
