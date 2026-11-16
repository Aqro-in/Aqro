use egui::{CornerRadius, Key, Margin, Modifiers, RichText, Stroke, Ui};

use crate::managers::git::GitRequest;
use crate::managers::prompts::PromptVaultManager;
use crate::theme::{border_muted, border_subtle, palette};
use crate::types::{GitCommit, GitStatus};

#[derive(Default)]
pub struct GitUiState {
    pub commit_message: String,
    pub show_staged: bool,
    pub show_unstaged: bool,
    pub show_commits: bool,
    pub diff_modal: Option<DiffModalState>,
    pub confirm_push: bool,
    pub confirm_discard_path: Option<String>,
}

impl GitUiState {
    pub fn new() -> Self {
        Self {
            commit_message: String::new(),
            show_staged: true,
            show_unstaged: true,
            show_commits: true,
            diff_modal: None,
            confirm_push: false,
            confirm_discard_path: None,
        }
    }
}

#[derive(Clone)]
pub struct DiffModalState {
    pub title: String,
    pub file_path: Option<String>,
    pub diff: String,
    pub staged: bool,
}

pub enum GitDrawerAction {
    None,
    Close,
    Request(GitRequest),
}

pub fn render_git_drawer(
    ui: &mut Ui,
    active_cwd: &str,
    status: &GitStatus,
    commits: &[GitCommit],
    branches: &[String],
    state: &mut GitUiState,
) -> GitDrawerAction {
    let mut action = GitDrawerAction::None;
    let p = palette();

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                // Drawer Header
                egui::Frame::new()
                    .fill(p.bg_card)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("⎇ SOURCE CONTROL")
                                    .color(p.accent_primary)
                                    .monospace()
                                    .strong()
                                    .size(12.0),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("✕").clicked() {
                                        action = GitDrawerAction::Close;
                                    }
                                    if ui
                                        .small_button("↻")
                                        .on_hover_text("Refresh Git Status")
                                        .clicked()
                                    {
                                        action = GitDrawerAction::Request(GitRequest::Refresh {
                                            cwd: active_cwd.to_string(),
                                        });
                                    }
                                    if ui
                                        .small_button("Pop")
                                        .on_hover_text("git stash pop")
                                        .clicked()
                                    {
                                        action = GitDrawerAction::Request(GitRequest::StashPop {
                                            cwd: active_cwd.to_string(),
                                        });
                                    }
                                    if ui
                                        .small_button("Stash")
                                        .on_hover_text("git stash push")
                                        .clicked()
                                    {
                                        action = GitDrawerAction::Request(GitRequest::Stash {
                                            cwd: active_cwd.to_string(),
                                            message: None,
                                        });
                                    }
                                    if ui
                                        .small_button("↑")
                                        .on_hover_text("Push to remote (requires confirmation)")
                                        .clicked()
                                    {
                                        state.confirm_push = !state.confirm_push;
                                    }
                                    if ui
                                        .small_button("↓")
                                        .on_hover_text("Pull from remote (git pull)")
                                        .clicked()
                                    {
                                        action = GitDrawerAction::Request(GitRequest::Pull {
                                            cwd: active_cwd.to_string(),
                                        });
                                    }
                                },
                            );
                        });
                    });

                // Explicit Push Authorization Guard
                if state.confirm_push {
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, p.status_needs_you))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.colored_label(p.status_needs_you, "Push commits to remote?");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Cancel").clicked() {
                                            state.confirm_push = false;
                                        }
                                        if ui
                                            .small_button(
                                                RichText::new("Confirm Push")
                                                    .color(p.status_working)
                                                    .strong(),
                                            )
                                            .clicked()
                                        {
                                            state.confirm_push = false;
                                            action = GitDrawerAction::Request(GitRequest::Push {
                                                cwd: active_cwd.to_string(),
                                            });
                                        }
                                    },
                                );
                            });
                        });
                }

                // Explicit Discard Confirmation Guard
                if let Some(ref discard_target) = state.confirm_discard_path.clone() {
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, p.status_error))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("Discard changes in '{discard_target}'?"))
                                    .color(p.status_error)
                                    .small()
                                    .strong(),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .small_button(
                                        RichText::new("Discard Permanently")
                                            .color(p.status_error)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    state.confirm_discard_path = None;
                                    action = GitDrawerAction::Request(GitRequest::DiscardFile {
                                        cwd: active_cwd.to_string(),
                                        path: discard_target.clone(),
                                    });
                                }
                                if ui.small_button("Cancel").clicked() {
                                    state.confirm_discard_path = None;
                                }
                            });
                        });
                }

                // Branch Bar
                egui::Frame::new()
                    .fill(p.bg_base)
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Branch:").color(p.fg_muted).small());
                            if branches.len() > 1 {
                                let mut current = status.branch.clone();
                                egui::ComboBox::from_id_salt("git_branch_combo")
                                    .selected_text(
                                        RichText::new(&current)
                                            .color(p.accent_primary)
                                            .monospace(),
                                    )
                                    .show_ui(ui, |ui| {
                                        for b in branches {
                                            if ui
                                                .selectable_value(&mut current, b.clone(), b)
                                                .clicked()
                                                && current != status.branch
                                            {
                                                action = GitDrawerAction::Request(
                                                    GitRequest::Checkout {
                                                        cwd: active_cwd.to_string(),
                                                        branch: current.clone(),
                                                    },
                                                );
                                            }
                                        }
                                    });
                            } else {
                                ui.label(
                                    RichText::new(&status.branch)
                                        .color(p.accent_primary)
                                        .monospace(),
                                );
                            }

                            if status.ahead > 0 {
                                ui.colored_label(p.status_working, format!("↑{}", status.ahead));
                            }
                            if status.behind > 0 {
                                ui.colored_label(
                                    p.status_needs_you,
                                    format!("↓{}", status.behind),
                                );
                            }
                        });
                    });

                // Scrollable Body
                egui::ScrollArea::vertical()
                    .id_salt("git_drawer_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                // Commit Box
                                ui.add(
                                    egui::TextEdit::multiline(&mut state.commit_message)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Commit message..."),
                                );
                                ui.horizontal(|ui| {
                                    let can_commit = !state.commit_message.trim().is_empty()
                                        && !status.staged.is_empty();
                                    let c_btn = egui::Button::new(
                                        RichText::new("✓ Commit")
                                            .color(p.bg_base)
                                            .monospace()
                                            .strong(),
                                    )
                                    .fill(p.accent_primary);
                                    if ui.add_enabled(can_commit, c_btn).clicked() {
                                        let msg = state.commit_message.trim().to_string();
                                        state.commit_message.clear();
                                        action = GitDrawerAction::Request(GitRequest::Commit {
                                            cwd: active_cwd.to_string(),
                                            message: msg,
                                            stage_all: false,
                                        });
                                    }

                                    let can_all = !state.commit_message.trim().is_empty()
                                        && (!status.staged.is_empty()
                                            || !status.unstaged.is_empty()
                                            || !status.untracked.is_empty());
                                    if ui
                                        .add_enabled(can_all, egui::Button::new("Commit All"))
                                        .clicked()
                                    {
                                        let msg = state.commit_message.trim().to_string();
                                        state.commit_message.clear();
                                        action = GitDrawerAction::Request(GitRequest::Commit {
                                            cwd: active_cwd.to_string(),
                                            message: msg,
                                            stage_all: true,
                                        });
                                    }
                                });

                                ui.add_space(8.0);
                                ui.separator();

                                // Staged Section
                                ui.horizontal(|ui| {
                                    let arrow = if state.show_staged { "▾" } else { "▸" };
                                    if ui
                                        .button(
                                            RichText::new(format!(
                                                "{arrow} STAGED ({})",
                                                status.staged.len()
                                            ))
                                            .color(p.status_working)
                                            .monospace(),
                                        )
                                        .clicked()
                                    {
                                        state.show_staged = !state.show_staged;
                                    }
                                    if !status.staged.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button("− All")
                                                    .on_hover_text("Unstage All")
                                                    .clicked()
                                                {
                                                    action = GitDrawerAction::Request(
                                                        GitRequest::UnstageAll {
                                                            cwd: active_cwd.to_string(),
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    }
                                });

                                if state.show_staged {
                                    for f in &status.staged {
                                        ui.horizontal(|ui| {
                                            ui.colored_label(p.status_working, &f.status);
                                            let resp = ui.add(
                                                egui::Label::new(
                                                    RichText::new(&f.path)
                                                        .color(p.fg_primary)
                                                        .monospace()
                                                        .size(11.0),
                                                )
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                            );
                                            if resp.clicked() {
                                                action = GitDrawerAction::Request(
                                                    GitRequest::FileDiff {
                                                        cwd: active_cwd.to_string(),
                                                        path: f.path.clone(),
                                                        staged: true,
                                                    },
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("−").clicked() {
                                                        action = GitDrawerAction::Request(
                                                            GitRequest::UnstageFile {
                                                                cwd: active_cwd.to_string(),
                                                                path: f.path.clone(),
                                                            },
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                    }
                                }

                                ui.add_space(6.0);

                                // Working Tree Changes Section
                                let all_unstaged: Vec<_> = status
                                    .unstaged
                                    .iter()
                                    .chain(status.untracked.iter())
                                    .collect();

                                ui.horizontal(|ui| {
                                    let arrow = if state.show_unstaged { "▾" } else { "▸" };
                                    if ui
                                        .button(
                                            RichText::new(format!(
                                                "{arrow} CHANGES ({})",
                                                all_unstaged.len()
                                            ))
                                            .color(p.status_needs_you)
                                            .monospace(),
                                        )
                                        .clicked()
                                    {
                                        state.show_unstaged = !state.show_unstaged;
                                    }
                                    if !all_unstaged.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button("+ All")
                                                    .on_hover_text("Stage All")
                                                    .clicked()
                                                {
                                                    action = GitDrawerAction::Request(
                                                        GitRequest::StageAll {
                                                            cwd: active_cwd.to_string(),
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    }
                                });

                                if state.show_unstaged {
                                    if all_unstaged.is_empty() {
                                        ui.label(
                                            RichText::new("Working tree clean")
                                                .color(p.fg_muted)
                                                .small(),
                                        );
                                    }
                                    for f in all_unstaged {
                                        ui.horizontal(|ui| {
                                            let st_col = match f.status.as_str() {
                                                "?" | "A" => p.status_working,
                                                "D" => p.status_error,
                                                _ => p.status_needs_you,
                                            };
                                            ui.colored_label(st_col, &f.status);
                                            let resp = ui.add(
                                                egui::Label::new(
                                                    RichText::new(&f.path)
                                                        .color(p.fg_primary)
                                                        .monospace()
                                                        .size(11.0),
                                                )
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                            );
                                            if resp.clicked() {
                                                action = GitDrawerAction::Request(
                                                    GitRequest::FileDiff {
                                                        cwd: active_cwd.to_string(),
                                                        path: f.path.clone(),
                                                        staged: false,
                                                    },
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button("+")
                                                        .on_hover_text("Stage file")
                                                        .clicked()
                                                    {
                                                        action = GitDrawerAction::Request(
                                                            GitRequest::StageFile {
                                                                cwd: active_cwd.to_string(),
                                                                path: f.path.clone(),
                                                            },
                                                        );
                                                    }
                                                    if ui
                                                        .small_button(
                                                            RichText::new("↺")
                                                                .color(p.status_error),
                                                        )
                                                        .on_hover_text("Discard file changes")
                                                        .clicked()
                                                    {
                                                        state.confirm_discard_path =
                                                            Some(f.path.clone());
                                                    }
                                                },
                                            );
                                        });
                                    }
                                }

                                ui.add_space(8.0);
                                ui.separator();

                                // Recent Commits Log
                                let arrow = if state.show_commits { "▾" } else { "▸" };
                                if ui
                                    .button(
                                        RichText::new(format!(
                                            "{arrow} RECENT COMMITS ({})",
                                            commits.len()
                                        ))
                                        .color(p.fg_secondary)
                                        .monospace(),
                                    )
                                    .clicked()
                                {
                                    state.show_commits = !state.show_commits;
                                }

                                if state.show_commits {
                                    for c in commits {
                                        let card = egui::Frame::new()
                                            .fill(p.bg_base)
                                            .stroke(Stroke::new(1.0, border_subtle()))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(8, 5))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(&c.short_hash)
                                                            .color(p.accent_primary)
                                                            .monospace()
                                                            .strong()
                                                            .size(10.5),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(&c.date)
                                                                    .color(p.fg_dim)
                                                                    .small(),
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&c.message)
                                                            .color(p.fg_secondary)
                                                            .monospace()
                                                            .size(11.0),
                                                    )
                                                    .truncate(),
                                                );
                                            })
                                            .response
                                            .interact(egui::Sense::click());

                                        if card.clicked() {
                                            action =
                                                GitDrawerAction::Request(GitRequest::CommitDiff {
                                                    cwd: active_cwd.to_string(),
                                                    hash: c.hash.clone(),
                                                    title: format!(
                                                        "Commit {}: {}",
                                                        c.short_hash, c.message
                                                    ),
                                                });
                                        }
                                    }
                                }
                            });
                    });
            });
        });

    action
}

pub fn render_diff_modal(
    ctx: &egui::Context,
    active_cwd: &str,
    state: &mut GitUiState,
) -> Option<GitRequest> {
    let mut req: Option<GitRequest> = None;
    let Some(dm) = state.diff_modal.clone() else {
        return None;
    };
    let p = palette();

    let mut open = true;
    egui::Window::new(format!("Diff — {}", dm.title))
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([760.0, 520.0])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            if let Some(ref fp) = dm.file_path {
                ui.horizontal(|ui| {
                    if dm.staged {
                        if ui.button("− Unstage File").clicked() {
                            req = Some(GitRequest::UnstageFile {
                                cwd: active_cwd.to_string(),
                                path: fp.clone(),
                            });
                            state.diff_modal = None;
                        }
                    } else {
                        if ui
                            .button(RichText::new("+ Stage File").color(p.status_working))
                            .clicked()
                        {
                            req = Some(GitRequest::StageFile {
                                cwd: active_cwd.to_string(),
                                path: fp.clone(),
                            });
                            state.diff_modal = None;
                        }
                        if ui
                            .button(RichText::new("↺ Discard Changes").color(p.status_error))
                            .clicked()
                        {
                            state.confirm_discard_path = Some(fp.clone());
                            state.diff_modal = None;
                        }
                    }
                });
                ui.separator();
            }

            egui::ScrollArea::both()
                .id_salt("diff_viewer_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .fill(p.bg_base)
                        .inner_margin(Margin::same(10))
                        .corner_radius(CornerRadius::same(6))
                        .show(ui, |ui| {
                            if dm.diff.trim().is_empty() {
                                ui.label(RichText::new("No diff output.").color(p.fg_muted));
                            } else {
                                for line in dm.diff.lines() {
                                    let col = if line.starts_with('+') && !line.starts_with("+++") {
                                        p.status_working
                                    } else if line.starts_with('-') && !line.starts_with("---") {
                                        p.status_error
                                    } else if line.starts_with("@@") {
                                        p.status_done
                                    } else if line.starts_with("commit ")
                                        || line.starts_with("diff ")
                                    {
                                        p.accent_primary
                                    } else {
                                        p.fg_primary
                                    };
                                    ui.label(
                                        RichText::new(line).color(col).monospace().size(11.5),
                                    );
                                }
                            }
                        });
                });
        });

    if !open || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.diff_modal = None;
    }
    req
}

// ── Shared Scratchpad & Full Prompt Vault Drawer ──

pub struct ScratchpadUiState {
    pub tab_vault: bool,
    pub scratchpad_text: String,
    pub dirty: bool,
    pub editing_prompt_id: Option<String>,
    pub creating_new: bool,
    pub form_title: String,
    pub form_category: String,
    pub form_tags: String,
    pub form_content: String,
}

impl ScratchpadUiState {
    pub fn new(initial_scratchpad: String) -> Self {
        Self {
            tab_vault: false,
            scratchpad_text: initial_scratchpad,
            dirty: false,
            editing_prompt_id: None,
            creating_new: false,
            form_title: String::new(),
            form_category: "Architecture".to_string(),
            form_tags: String::new(),
            form_content: String::new(),
        }
    }
}

pub enum ScratchpadAction {
    None,
    Close,
    SendToActiveTerminal(String),
}

pub fn render_scratchpad_drawer(
    ui: &mut Ui,
    vault_mgr: &mut PromptVaultManager,
    state: &mut ScratchpadUiState,
    has_active_session: bool,
) -> ScratchpadAction {
    let mut action = ScratchpadAction::None;
    let p = palette();

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                // Header
                egui::Frame::new()
                    .fill(p.bg_card)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("📝 SCRATCHPAD & PROMPT VAULT")
                                    .color(p.accent_primary)
                                    .monospace()
                                    .strong()
                                    .size(12.0),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("✕").clicked() {
                                        if state.dirty {
                                            vault_mgr.save_scratchpad(&state.scratchpad_text);
                                            state.dirty = false;
                                        }
                                        action = ScratchpadAction::Close;
                                    }
                                },
                            );
                        });
                    });

                // Sub-tabs
                egui::Frame::new()
                    .fill(p.bg_base)
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(!state.tab_vault, "📝 Shared Scratchpad")
                                .clicked()
                            {
                                state.tab_vault = false;
                            }
                            let cnt = vault_mgr.list_prompts().len();
                            if ui
                                .selectable_label(state.tab_vault, format!("✨ Prompt Vault ({cnt})"))
                                .clicked()
                            {
                                state.tab_vault = true;
                            }
                        });
                    });

                if !state.tab_vault {
                    // Editor View
                    egui::Frame::new()
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            let avail_h = (ui.available_height() - 44.0).max(120.0);
                            let resp = ui.add_sized(
                                [ui.available_width(), avail_h],
                                egui::TextEdit::multiline(&mut state.scratchpad_text)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text(
                                        "Type shared notes, specs, or prompt snippets across agent panes...",
                                    ),
                            );
                            if resp.changed() {
                                vault_mgr.save_scratchpad(&state.scratchpad_text);
                                state.dirty = false;
                            }

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.button("📋 Copy").clicked() {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        let _ = cb.set_text(state.scratchpad_text.clone());
                                    }
                                }
                                if ui
                                    .button(RichText::new("🗑 Clear").color(p.status_error))
                                    .clicked()
                                {
                                    state.scratchpad_text.clear();
                                    vault_mgr.save_scratchpad("");
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let send_btn = egui::Button::new(
                                            RichText::new("➤ Send to Terminal")
                                                .color(p.bg_base)
                                                .monospace()
                                                .strong(),
                                        )
                                        .fill(p.accent_primary);
                                        if ui
                                            .add_enabled(
                                                has_active_session
                                                    && !state.scratchpad_text.trim().is_empty(),
                                                send_btn,
                                            )
                                            .clicked()
                                        {
                                            action = ScratchpadAction::SendToActiveTerminal(
                                                state.scratchpad_text.clone(),
                                            );
                                        }
                                    },
                                );
                            });
                        });
                } else {
                    // Full Prompt Vault CRUD View
                    egui::ScrollArea::vertical()
                        .id_salt("prompt_vault_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("SAVED VAULT PROMPTS")
                                                .color(p.fg_muted)
                                                .small(),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button(
                                                        RichText::new(if state.creating_new {
                                                            "Cancel"
                                                        } else {
                                                            "+ New Prompt"
                                                        })
                                                        .color(p.accent_primary),
                                                    )
                                                    .clicked()
                                                {
                                                    state.creating_new = !state.creating_new;
                                                    state.editing_prompt_id = None;
                                                    state.form_title.clear();
                                                    state.form_category = "Custom".to_string();
                                                    state.form_tags.clear();
                                                    state.form_content.clear();
                                                }
                                            },
                                        );
                                    });

                                    if state.creating_new || state.editing_prompt_id.is_some() {
                                        egui::Frame::new()
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0, border_muted()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(if state.creating_new {
                                                        "Create Vault Prompt"
                                                    } else {
                                                        "Edit Vault Prompt"
                                                    })
                                                    .color(p.accent_primary)
                                                    .strong(),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut state.form_title)
                                                        .desired_width(f32::INFINITY)
                                                        .hint_text("Prompt Title"),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut state.form_category,
                                                    )
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text(
                                                        "Category (Debugging, Security, Architecture...)",
                                                    ),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut state.form_tags)
                                                        .desired_width(f32::INFINITY)
                                                        .hint_text("Tags (comma-separated)..."),
                                                );
                                                ui.add(
                                                    egui::TextEdit::multiline(
                                                        &mut state.form_content,
                                                    )
                                                    .desired_rows(4)
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text("Prompt instructions..."),
                                                );
                                                ui.horizontal(|ui| {
                                                    let can_save = !state.form_title.trim().is_empty()
                                                        && !state.form_content.trim().is_empty();
                                                    let save_btn = egui::Button::new(
                                                        RichText::new("Save Prompt")
                                                            .color(p.bg_base)
                                                            .strong(),
                                                    )
                                                    .fill(p.accent_primary);
                                                    if ui.add_enabled(can_save, save_btn).clicked() {
                                                        let tags: Vec<String> = state
                                                            .form_tags
                                                            .split(',')
                                                            .map(|s| s.trim().to_string())
                                                            .filter(|s| !s.is_empty())
                                                            .collect();
                                                        if let Some(ref eid) =
                                                            state.editing_prompt_id
                                                        {
                                                            vault_mgr.update_prompt(
                                                                eid,
                                                                &state.form_title,
                                                                &state.form_category,
                                                                &state.form_content,
                                                                tags,
                                                            );
                                                        } else {
                                                            vault_mgr.create_prompt(
                                                                &state.form_title,
                                                                &state.form_category,
                                                                &state.form_content,
                                                                tags,
                                                            );
                                                        }
                                                        state.creating_new = false;
                                                        state.editing_prompt_id = None;
                                                    }
                                                    if ui.button("Cancel").clicked() {
                                                        state.creating_new = false;
                                                        state.editing_prompt_id = None;
                                                    }
                                                });
                                            });
                                        ui.add_space(6.0);
                                    }

                                    let prompts = vault_mgr.list_prompts();
                                    for prm in prompts {
                                        egui::Frame::new()
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0, border_subtle()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(10))
                                            .outer_margin(Margin::symmetric(0, 3))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(&prm.title)
                                                            .color(p.fg_primary)
                                                            .monospace()
                                                            .strong(),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                RichText::new(&prm.category)
                                                                    .color(p.accent_secondary)
                                                                    .small(),
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.label(
                                                    RichText::new(&prm.content)
                                                        .color(p.fg_muted)
                                                        .monospace()
                                                        .size(11.0),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            has_active_session,
                                                            egui::Button::new(
                                                                RichText::new("➤ Send")
                                                                    .color(p.accent_primary),
                                                            ),
                                                        )
                                                        .clicked()
                                                    {
                                                        action =
                                                            ScratchpadAction::SendToActiveTerminal(
                                                                prm.content.clone(),
                                                            );
                                                    }
                                                    if ui.small_button("Insert").clicked() {
                                                        if !state.scratchpad_text.is_empty() {
                                                            state.scratchpad_text.push_str("\n\n");
                                                        }
                                                        state.scratchpad_text.push_str(&prm.content);
                                                        vault_mgr.save_scratchpad(
                                                            &state.scratchpad_text,
                                                        );
                                                        state.tab_vault = false;
                                                    }
                                                    if ui.small_button("Edit").clicked() {
                                                        state.creating_new = false;
                                                        state.editing_prompt_id =
                                                            Some(prm.id.clone());
                                                        state.form_title = prm.title.clone();
                                                        state.form_category = prm.category.clone();
                                                        state.form_tags = prm.tags.join(", ");
                                                        state.form_content = prm.content.clone();
                                                    }
                                                    if ui
                                                        .small_button(
                                                            RichText::new("Delete")
                                                                .color(p.status_error),
                                                        )
                                                        .clicked()
                                                    {
                                                        vault_mgr.delete_prompt(&prm.id);
                                                    }
                                                });
                                            });
                                    }
                                });
                        });
                }
            });
        });

    action
}
