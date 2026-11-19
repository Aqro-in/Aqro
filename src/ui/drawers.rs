use egui::{CornerRadius, CursorIcon, Key, Margin, Modifiers, RichText, Stroke, Ui};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use crate::managers::git::{GitRequest, GitWorktreeInfo};
use crate::managers::projects::normalize_key;
use crate::managers::prompts::{
    estimate_tokens, parse_placeholders, render_template, PromptContext, PromptVaultManager,
    TemplateToken,
};
use crate::theme::{border_muted, border_subtle, palette, with_alpha};
use crate::types::{CollisionReport, FileCollision, GitCommit, GitStatus};
use crate::ui::diff_viewer::{DiffStudioAction, DiffViewMode, InlineComment};

#[derive(Clone, Debug)]
pub struct MergeWorktreeConfirm {
    pub worktree_path: String,
    pub branch: String,
    pub base_branch: String,
    pub squash: bool,
}

#[derive(Clone, Debug)]
pub struct PrComposerState {
    pub cwd: String,
    pub branch: String,
    pub base_branch: String,
    pub title: String,
    pub body: String,
}

#[derive(Default)]
pub struct GitUiState {
    pub commit_message: String,
    pub show_staged: bool,
    pub show_unstaged: bool,
    pub show_commits: bool,
    pub diff_modal: Option<DiffModalState>,
    pub confirm_push: bool,
    pub confirm_discard_path: Option<String>,
    pub active_tab: u8,
    pub worktrees: Vec<GitWorktreeInfo>,
    pub confirm_remove_worktree: Option<String>,
    pub remove_wt_delete_branch: bool,
    pub scoped_cwd: String,
    pub diff_confirm_discard: bool,
    pub collisions: CollisionReport,
    pub worktree_base_branch: String,
    pub confirm_merge_worktree: Option<MergeWorktreeConfirm>,
    pub pr_composer: Option<PrComposerState>,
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
            active_tab: 0,
            worktrees: Vec::new(),
            confirm_remove_worktree: None,
            remove_wt_delete_branch: false,
            scoped_cwd: String::new(),
            diff_confirm_discard: false,
            collisions: CollisionReport::default(),
            worktree_base_branch: String::new(),
            confirm_merge_worktree: None,
            pr_composer: None,
        }
    }
}

#[derive(Clone)]
pub struct DiffModalState {
    pub cwd: String,
    pub title: String,
    pub file_path: Option<String>,
    pub diff: String,
    pub staged: bool,
    pub target_line: Option<usize>,
    pub is_file_preview: bool,
    pub view_mode: DiffViewMode,
    pub comments: Vec<InlineComment>,
    pub comment_draft: Option<(String, u32, String, String)>,
    pub base_branch: Option<String>,
}

impl DiffModalState {
    pub fn from_diff(
        cwd: String,
        title: String,
        file_path: Option<String>,
        diff: String,
        staged: bool,
    ) -> Self {
        Self {
            cwd,
            title,
            file_path,
            diff,
            staged,
            target_line: None,
            is_file_preview: false,
            view_mode: DiffViewMode::Split,
            comments: Vec::new(),
            comment_draft: None,
            base_branch: None,
        }
    }

    pub fn from_file_preview(
        cwd: String,
        file_path: String,
        content: String,
        target_line: Option<usize>,
    ) -> Self {
        Self {
            cwd,
            title: file_path.clone(),
            file_path: Some(file_path),
            diff: content,
            staged: false,
            target_line,
            is_file_preview: true,
            view_mode: DiffViewMode::Unified,
            comments: Vec::new(),
            comment_draft: None,
            base_branch: None,
        }
    }
}

pub enum GitDrawerAction {
    None,
    Close,
    Request(GitRequest),
    FocusWorktree(String),
    #[allow(dead_code)]
    Toast(String, bool),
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
    let has_repo = status.repo_root.is_some();

    // Reset repo-scoped transient confirmation/draft state whenever active repo changes
    if state.scoped_cwd != active_cwd {
        state.scoped_cwd = active_cwd.to_string();
        state.confirm_push = false;
        state.confirm_discard_path = None;
        state.confirm_remove_worktree = None;
        state.confirm_merge_worktree = None;
        state.pr_composer = None;
        state.remove_wt_delete_branch = false;
        state.commit_message.clear();
        state.worktrees.clear();
        if state.active_tab == 1 {
            action = GitDrawerAction::Request(GitRequest::RefreshWorktrees {
                cwd: active_cwd.to_string(),
            });
        }
    }

    egui::Frame::new()
        .fill(p.bg_surface)
        .inner_margin(Margin::same(0))
        .stroke(Stroke::new(1.0, border_subtle()))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                // Two-Row Drawer Header so tabs & actions never collide at 250px–310px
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
                                    ui.spacing_mut().button_padding = egui::vec2(6.0, 1.0);
                                    if ui
                                        .small_button("✕")
                                        .on_hover_text("Close Source Control")
                                        .clicked()
                                    {
                                        state.confirm_push = false;
                                        state.confirm_discard_path = None;
                                        state.confirm_remove_worktree = None;
                                        action = GitDrawerAction::Close;
                                    }
                                },
                            );
                        });

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);

                            if ui
                                .selectable_label(state.active_tab == 0, "Changes")
                                .clicked()
                            {
                                state.active_tab = 0;
                            }
                            if ui
                                .selectable_label(
                                    state.active_tab == 1,
                                    format!("Worktrees ({})", state.worktrees.len()),
                                )
                                .clicked()
                            {
                                state.active_tab = 1;
                                action = GitDrawerAction::Request(GitRequest::RefreshWorktrees {
                                    cwd: active_cwd.to_string(),
                                });
                            }

                            ui.separator();

                            if ui
                                .small_button("↻")
                                .on_hover_text(if state.active_tab == 1 {
                                    "Refresh Worktrees"
                                } else {
                                    "Refresh Git Status"
                                })
                                .clicked()
                            {
                                action = GitDrawerAction::Request(if state.active_tab == 1 {
                                    GitRequest::RefreshWorktrees {
                                        cwd: active_cwd.to_string(),
                                    }
                                } else {
                                    GitRequest::Refresh {
                                        cwd: active_cwd.to_string(),
                                    }
                                });
                            }

                            let no_repo_tip = "Open a Git repository to enable";
                            if ui
                                .add_enabled(has_repo, egui::Button::new("↓").small())
                                .on_hover_text("Pull from remote (git pull)")
                                .on_disabled_hover_text(no_repo_tip)
                                .clicked()
                            {
                                action = GitDrawerAction::Request(GitRequest::Pull {
                                    cwd: active_cwd.to_string(),
                                });
                            }
                            if ui
                                .add_enabled(has_repo, egui::Button::new("↑").small())
                                .on_hover_text("Push to remote (requires confirmation)")
                                .on_disabled_hover_text(no_repo_tip)
                                .clicked()
                            {
                                state.confirm_push = !state.confirm_push;
                            }
                            if ui
                                .add_enabled(has_repo, egui::Button::new("Stash").small())
                                .on_hover_text("git stash push")
                                .on_disabled_hover_text(no_repo_tip)
                                .clicked()
                            {
                                action = GitDrawerAction::Request(GitRequest::Stash {
                                    cwd: active_cwd.to_string(),
                                    message: None,
                                });
                            }
                            if ui
                                .add_enabled(has_repo, egui::Button::new("Pop").small())
                                .on_hover_text("git stash pop")
                                .on_disabled_hover_text(no_repo_tip)
                                .clicked()
                            {
                                action = GitDrawerAction::Request(GitRequest::StashPop {
                                    cwd: active_cwd.to_string(),
                                });
                            }
                        });
                    });

                // Explicit Push Authorization Guard
                if state.confirm_push {
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, p.status_needs_you))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.colored_label(p.status_needs_you, "Push commits to remote?");
                            ui.horizontal_wrapped(|ui| {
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
                                if ui.small_button("Cancel").clicked() {
                                    state.confirm_push = false;
                                }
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
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Discard changes in '{discard_target}'?"))
                                        .color(p.status_error)
                                        .small()
                                        .strong(),
                                )
                                .wrap(),
                            );
                            ui.horizontal_wrapped(|ui| {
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

                // Explicit Remove Worktree Confirmation Guard
                if let Some(ref wt_target) = state.confirm_remove_worktree.clone() {
                    let wt_branch = state
                        .worktrees
                        .iter()
                        .find(|w| &w.path == wt_target)
                        .map(|w| w.branch.clone())
                        .unwrap_or_default();
                    let can_del_branch = !is_detached_or_special_branch(&wt_branch);

                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, p.status_error))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Remove worktree '{wt_target}'?"))
                                        .color(p.status_error)
                                        .small()
                                        .strong(),
                                )
                                .wrap(),
                            );
                            if can_del_branch {
                                ui.checkbox(
                                    &mut state.remove_wt_delete_branch,
                                    format!("Also delete branch '{wt_branch}'"),
                                );
                            }
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .small_button(
                                        RichText::new("Remove Worktree")
                                            .color(p.status_error)
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    let delete_branch = if can_del_branch
                                        && state.remove_wt_delete_branch
                                    {
                                        Some(wt_branch.clone())
                                    } else {
                                        None
                                    };
                                    state.confirm_remove_worktree = None;
                                    state.remove_wt_delete_branch = false;
                                    action = GitDrawerAction::Request(GitRequest::RemoveWorktree {
                                        cwd: active_cwd.to_string(),
                                        worktree_path: wt_target.clone(),
                                        delete_branch,
                                    });
                                }
                                if ui.small_button("Cancel").clicked() {
                                    state.confirm_remove_worktree = None;
                                    state.remove_wt_delete_branch = false;
                                }
                            });
                        });
                }

                // Branch Bar
                egui::Frame::new()
                    .fill(p.bg_base)
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Branch:").color(p.fg_muted).small());
                            let is_detached = is_detached_or_special_branch(&status.branch);
                            let show_combo =
                                has_repo && (branches.len() > 1 || (!branches.is_empty() && is_detached));
                            if show_combo {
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
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&status.branch)
                                            .color(if has_repo {
                                                p.accent_primary
                                            } else {
                                                p.fg_muted
                                            })
                                            .monospace(),
                                    )
                                    .truncate(),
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
                                if state.active_tab == 1 {
                                    render_worktrees_tab(
                                        ui,
                                        active_cwd,
                                        has_repo,
                                        branches,
                                        state,
                                        &mut action,
                                    );
                                    return;
                                }

                                let active_key = normalize_key(active_cwd);
                                let shared_pane_cnt = state
                                    .collisions
                                    .shared_cwds
                                    .get(&active_key)
                                    .copied()
                                    .unwrap_or(0);
                                let active_collisions: Vec<FileCollision> = state
                                    .collisions
                                    .collisions_by_cwd
                                    .get(&active_key)
                                    .cloned()
                                    .unwrap_or_default();

                                if shared_pane_cnt > 1 {
                                    egui::Frame::new()
                                        .fill(with_alpha(p.status_needs_you, 26))
                                        .stroke(Stroke::new(1.0, p.status_needs_you))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "⚠ Shared directory: {shared_pane_cnt} agents share this CWD"
                                                ))
                                                .color(p.status_needs_you)
                                                .small()
                                                .strong(),
                                            );
                                        });
                                    ui.add_space(6.0);
                                }

                                if !has_repo {
                                    ui.label(
                                        RichText::new("Active folder is not a Git repository.")
                                            .color(p.fg_muted)
                                            .small(),
                                    );
                                    ui.add_space(6.0);
                                }

                                // Commit Box (message cleared ONLY upon GitEvent::CommitSucceeded in app.rs)
                                ui.add_enabled(
                                    has_repo,
                                    egui::TextEdit::multiline(&mut state.commit_message)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Commit message..."),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    let can_commit = has_repo
                                        && !state.commit_message.trim().is_empty()
                                        && !status.staged.is_empty();
                                    let c_btn = egui::Button::new(
                                        RichText::new("✓ Commit")
                                            .color(p.fg_on_accent)
                                            .monospace()
                                            .strong(),
                                    )
                                    .fill(p.accent_primary);
                                    let c_tip = if !has_repo {
                                        "Open a Git repository to commit"
                                    } else if status.staged.is_empty() {
                                        "Stage at least one file and enter a message"
                                    } else {
                                        "Enter a commit message"
                                    };
                                    if ui
                                        .add_enabled(can_commit, c_btn)
                                        .on_disabled_hover_text(c_tip)
                                        .clicked()
                                    {
                                        let msg = state.commit_message.trim().to_string();
                                        action = GitDrawerAction::Request(GitRequest::Commit {
                                            cwd: active_cwd.to_string(),
                                            message: msg,
                                            stage_all: false,
                                        });
                                    }

                                    let has_any_changes = !status.staged.is_empty()
                                        || !status.unstaged.is_empty()
                                        || !status.untracked.is_empty();
                                    let can_all = has_repo
                                        && !state.commit_message.trim().is_empty()
                                        && has_any_changes;
                                    let all_tip = if !has_repo {
                                        "Open a Git repository to commit"
                                    } else if !has_any_changes {
                                        "Working tree is clean"
                                    } else {
                                        "Enter a commit message"
                                    };
                                    if ui
                                        .add_enabled(can_all, egui::Button::new("Commit All"))
                                        .on_disabled_hover_text(all_tip)
                                        .clicked()
                                    {
                                        let msg = state.commit_message.trim().to_string();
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
                                        let file_col = active_collisions
                                            .iter()
                                            .find(|c| c.rel_path == f.path);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let path_max_w =
                                                (ui.available_width() - 34.0).max(50.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(path_max_w, 18.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.colored_label(p.status_working, &f.status);
                                                    if let Some(fc) = file_col {
                                                        paint_file_collision_badge(ui, fc, &p);
                                                    }
                                                    let resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(&f.path)
                                                                    .color(p.fg_primary)
                                                                    .monospace()
                                                                    .size(11.0),
                                                            )
                                                            .truncate()
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_cursor(CursorIcon::PointingHand)
                                                        .on_hover_text(format!(
                                                            "{}\nClick to view staged diff",
                                                            f.path
                                                        ));
                                                    if resp.clicked() {
                                                        action = GitDrawerAction::Request(
                                                            GitRequest::FileDiff {
                                                                cwd: active_cwd.to_string(),
                                                                path: f.path.clone(),
                                                                staged: true,
                                                            },
                                                        );
                                                    }
                                                },
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding =
                                                        egui::vec2(5.0, 1.0);
                                                    if ui
                                                        .small_button("−")
                                                        .on_hover_text("Unstage file")
                                                        .clicked()
                                                    {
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
                                        let file_col = active_collisions
                                            .iter()
                                            .find(|c| c.rel_path == f.path);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let path_max_w =
                                                (ui.available_width() - 62.0).max(50.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(path_max_w, 18.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    let st_col = match f.status.as_str() {
                                                        "?" | "A" => p.status_working,
                                                        "D" => p.status_error,
                                                        _ => p.status_needs_you,
                                                    };
                                                    ui.colored_label(st_col, &f.status);
                                                    if let Some(fc) = file_col {
                                                        paint_file_collision_badge(ui, fc, &p);
                                                    }
                                                    let resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                RichText::new(&f.path)
                                                                    .color(p.fg_primary)
                                                                    .monospace()
                                                                    .size(11.0),
                                                            )
                                                            .truncate()
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_cursor(CursorIcon::PointingHand)
                                                        .on_hover_text(format!(
                                                            "{}\nClick to view diff",
                                                            f.path
                                                        ));
                                                    if resp.clicked() {
                                                        action = GitDrawerAction::Request(
                                                            GitRequest::FileDiff {
                                                                cwd: active_cwd.to_string(),
                                                                path: f.path.clone(),
                                                                staged: false,
                                                            },
                                                        );
                                                    }
                                                },
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().button_padding =
                                                        egui::vec2(5.0, 1.0);
                                                    ui.spacing_mut().item_spacing.x = 4.0;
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
                                                                    .color(p.fg_muted)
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
                                            .interact(egui::Sense::click())
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(format!(
                                                "{}: {}\nClick to inspect commit diff",
                                                c.short_hash, c.message
                                            ));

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

fn paint_file_collision_badge(ui: &mut Ui, col: &FileCollision, p: &crate::theme::ThemePalette) {
    let icon = if col.has_conflict { "⚡" } else { "⚠" };
    let color = if col.has_conflict {
        p.status_error
    } else {
        p.status_needs_you
    };
    let peer_list: Vec<String> = col
        .peers
        .iter()
        .map(|pr| format!("{} ({})", pr.branch, pr.cwd))
        .collect();
    let tip = if col.has_conflict {
        format!("Merge conflict with:\n{}", peer_list.join("\n"))
    } else {
        format!("Also modified in:\n{}", peer_list.join("\n"))
    };
    ui.colored_label(color, icon).on_hover_text(tip);
}

fn render_worktrees_tab(
    ui: &mut Ui,
    active_cwd: &str,
    has_repo: bool,
    branches: &[String],
    state: &mut GitUiState,
    action: &mut GitDrawerAction,
) {
    let p = palette();

    if state.worktree_base_branch.trim().is_empty() {
        if let Some(found) = ["main", "master", "develop", "trunk"]
            .into_iter()
            .find(|cand| branches.iter().any(|b| b == cand))
        {
            state.worktree_base_branch = found.to_string();
        } else if let Some(first) = branches.first() {
            state.worktree_base_branch = first.clone();
        } else {
            state.worktree_base_branch = "main".to_string();
        }
    }

    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(has_repo, egui::Button::new("↻ Refresh Worktrees").small())
            .on_disabled_hover_text("Open a Git repository to inspect worktrees")
            .clicked()
        {
            *action = GitDrawerAction::Request(GitRequest::RefreshWorktrees {
                cwd: active_cwd.to_string(),
            });
        }
        if ui
            .add_enabled(has_repo, egui::Button::new("🧹 Prune Stale").small())
            .on_hover_text("Prune missing worktree administrative metadata (git worktree prune)")
            .on_disabled_hover_text("Open a Git repository to prune worktrees")
            .clicked()
        {
            *action = GitDrawerAction::Request(GitRequest::PruneWorktrees {
                cwd: active_cwd.to_string(),
            });
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Base:").color(p.fg_muted).small());
        if !branches.is_empty() {
            egui::ComboBox::from_id_salt("wt_base_branch_combo")
                .width(120.0)
                .selected_text(
                    RichText::new(&state.worktree_base_branch)
                        .color(p.accent_primary)
                        .monospace()
                        .small(),
                )
                .show_ui(ui, |ui| {
                    for b in branches {
                        ui.selectable_value(&mut state.worktree_base_branch, b.clone(), b);
                    }
                });
        } else {
            ui.add(
                egui::TextEdit::singleline(&mut state.worktree_base_branch)
                    .desired_width(110.0)
                    .hint_text("main"),
            );
        }
    });

    if !state.collisions.shared_cwds.is_empty() || !state.collisions.collisions_by_cwd.is_empty() {
        ui.add_space(4.0);
        let shared_total = state.collisions.shared_cwds.len();
        let file_total: usize = state
            .collisions
            .collisions_by_cwd
            .values()
            .map(Vec::len)
            .sum();
        let has_real_conflict = state
            .collisions
            .collisions_by_cwd
            .values()
            .any(|v| v.iter().any(|c| c.has_conflict));
        let warn_col = if has_real_conflict {
            p.status_error
        } else {
            p.status_needs_you
        };
        egui::Frame::new()
            .fill(with_alpha(warn_col, 24))
            .stroke(Stroke::new(1.0, warn_col))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "⚠ Fleet Collision Radar: {file_total} overlapping file entry(s), {shared_total} shared CWD(s)"
                    ))
                    .color(warn_col)
                    .small()
                    .strong(),
                );
            });
    }

    if let Some(confirm) = state.confirm_merge_worktree.clone() {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0, p.accent_primary))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let verb = if confirm.squash {
                    "Squash & merge"
                } else {
                    "Merge"
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{verb} '{}' into '{}'?",
                            confirm.branch, confirm.base_branch
                        ))
                        .color(p.accent_primary)
                        .small()
                        .strong(),
                    )
                    .wrap(),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(
                            RichText::new(if confirm.squash {
                                "Confirm Squash Merge"
                            } else {
                                "Confirm Merge"
                            })
                            .color(p.status_working)
                            .strong(),
                        )
                        .clicked()
                    {
                        state.confirm_merge_worktree = None;
                        *action = GitDrawerAction::Request(GitRequest::MergeWorktree {
                            cwd: active_cwd.to_string(),
                            worktree_path: confirm.worktree_path,
                            branch: confirm.branch,
                            base_branch: confirm.base_branch,
                            squash: confirm.squash,
                        });
                    }
                    if ui.small_button("Cancel").clicked() {
                        state.confirm_merge_worktree = None;
                    }
                });
            });
    }

    if let Some(ref mut pr) = state.pr_composer {
        ui.add_space(6.0);
        let mut submit_pr = false;
        let mut cancel_pr = false;
        egui::Frame::new()
            .fill(p.bg_card)
            .stroke(Stroke::new(1.0, border_muted()))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("Create PR (gh): {} -> {}", pr.branch, pr.base_branch))
                        .color(p.accent_primary)
                        .small()
                        .strong(),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut pr.title)
                        .desired_width(f32::INFINITY)
                        .hint_text("PR title..."),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut pr.body)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("PR summary / test plan..."),
                );
                ui.horizontal_wrapped(|ui| {
                    let can_send = !pr.title.trim().is_empty();
                    if ui
                        .add_enabled(
                            can_send,
                            egui::Button::new(
                                RichText::new("🚀 Push & Open PR")
                                    .color(p.status_working)
                                    .strong(),
                            )
                            .small(),
                        )
                        .on_disabled_hover_text("Enter a PR title")
                        .clicked()
                    {
                        submit_pr = true;
                    }
                    if ui.small_button("Cancel").clicked() {
                        cancel_pr = true;
                    }
                });
            });
        if submit_pr {
            if let Some(pr_data) = state.pr_composer.take() {
                *action = GitDrawerAction::Request(GitRequest::PushAndCreatePr {
                    cwd: pr_data.cwd,
                    base_branch: pr_data.base_branch,
                    title: pr_data.title,
                    body: pr_data.body,
                });
            }
        } else if cancel_pr {
            state.pr_composer = None;
        }
    }

    ui.add_space(6.0);

    if state.worktrees.is_empty() {
        ui.label(
            RichText::new(if has_repo {
                "No worktrees loaded. Click Refresh Worktrees to scan."
            } else {
                "Active folder is not a Git repository."
            })
            .color(p.fg_muted)
            .small(),
        );
        return;
    }

    let base_target = state.worktree_base_branch.trim().to_string();
    let worktrees = state.worktrees.clone();
    for wt in &worktrees {
        let wt_key = normalize_key(&wt.path);
        let wt_collisions = state
            .collisions
            .collisions_by_cwd
            .get(&wt_key)
            .cloned()
            .unwrap_or_default();
        let wt_has_conflict = wt_collisions.iter().any(|c| c.has_conflict);

        egui::Frame::new()
            .fill(p.bg_base)
            .stroke(Stroke::new(
                1.0,
                if wt_has_conflict {
                    p.status_error
                } else if !wt_collisions.is_empty() || wt.prunable {
                    p.status_needs_you
                } else if wt.is_main {
                    with_alpha(p.accent_primary, 100)
                } else {
                    border_subtle()
                },
            ))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(8))
            .outer_margin(Margin::symmetric(0, 3))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let br = if wt.branch.is_empty() || wt.branch == "(detached)" {
                        "(detached HEAD)"
                    } else {
                        &wt.branch
                    };
                    ui.label(
                        RichText::new(br)
                            .color(p.fg_primary)
                            .monospace()
                            .strong()
                            .size(11.5),
                    );
                    if wt.is_main {
                        ui.label(
                            RichText::new("MAIN")
                                .color(p.accent_primary)
                                .monospace()
                                .small()
                                .strong(),
                        );
                    }
                    if wt.is_bare {
                        ui.label(RichText::new("BARE").color(p.fg_muted).monospace().small());
                    }
                    if wt.prunable {
                        ui.label(
                            RichText::new("PRUNABLE")
                                .color(p.status_needs_you)
                                .monospace()
                                .small()
                                .strong(),
                        );
                    }
                    if !wt_collisions.is_empty() {
                        let col = if wt_has_conflict {
                            p.status_error
                        } else {
                            p.status_needs_you
                        };
                        let badge_txt = if wt_has_conflict {
                            format!("⚡ {} conflict", wt_collisions.len())
                        } else {
                            format!("⚠ {} overlap", wt_collisions.len())
                        };
                        let tip = wt_collisions
                            .iter()
                            .map(|c| {
                                let peers = c
                                    .peers
                                    .iter()
                                    .map(|pr| pr.branch.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                format!(
                                    "{} {}: {}",
                                    if c.has_conflict { "CONFLICT" } else { "Overlap" },
                                    c.rel_path,
                                    peers
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.label(RichText::new(badge_txt).color(col).small().strong())
                            .on_hover_text(tip);
                    }
                });

                ui.add(
                    egui::Label::new(
                        RichText::new(&wt.path)
                            .color(p.fg_muted)
                            .monospace()
                            .size(10.5),
                    )
                    .truncate(),
                )
                .on_hover_text(&wt.path);

                if !wt.head.is_empty() {
                    let short: String = wt.head.chars().take(8).collect();
                    ui.label(
                        RichText::new(format!("HEAD {short}"))
                            .color(p.fg_muted)
                            .monospace()
                            .size(10.0),
                    );
                }

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    if ui
                        .add_enabled(!wt.is_bare, egui::Button::new("Open Dir").small())
                        .on_hover_text("Open / focus terminal in this worktree")
                        .on_disabled_hover_text("Bare worktree has no working directory")
                        .clicked()
                    {
                        *action = GitDrawerAction::FocusWorktree(wt.path.clone());
                    }

                    let can_land =
                        !wt.is_main && !wt.is_bare && !is_detached_or_special_branch(&wt.branch);

                    if can_land {
                        if ui
                            .small_button("Diff vs Base")
                            .on_hover_text(format!("Diff '{}' vs '{}'", wt.branch, base_target))
                            .clicked()
                        {
                            *action = GitDrawerAction::Request(GitRequest::WorktreeDiffVsBase {
                                cwd: wt.path.clone(),
                                base_branch: base_target.clone(),
                            });
                        }
                        if ui
                            .small_button(RichText::new("Merge").color(p.status_working))
                            .on_hover_text(format!("Merge '{}' into '{}'", wt.branch, base_target))
                            .clicked()
                        {
                            state.confirm_merge_worktree = Some(MergeWorktreeConfirm {
                                worktree_path: wt.path.clone(),
                                branch: wt.branch.clone(),
                                base_branch: base_target.clone(),
                                squash: false,
                            });
                        }
                        if ui
                            .small_button("Squash")
                            .on_hover_text(format!(
                                "Squash & merge '{}' into '{}'",
                                wt.branch, base_target
                            ))
                            .clicked()
                        {
                            state.confirm_merge_worktree = Some(MergeWorktreeConfirm {
                                worktree_path: wt.path.clone(),
                                branch: wt.branch.clone(),
                                base_branch: base_target.clone(),
                                squash: true,
                            });
                        }
                        if ui
                            .small_button("Create PR (gh)")
                            .on_hover_text(format!(
                                "Push '{}' and open GitHub PR against '{}'",
                                wt.branch, base_target
                            ))
                            .clicked()
                        {
                            let clean_title = wt
                                .branch
                                .strip_prefix("aqro/")
                                .unwrap_or(&wt.branch)
                                .replace(['-', '_'], " ");
                            state.pr_composer = Some(PrComposerState {
                                cwd: wt.path.clone(),
                                branch: wt.branch.clone(),
                                base_branch: base_target.clone(),
                                title: clean_title,
                                body: String::new(),
                            });
                        }
                    }

                    if ui
                        .add_enabled(
                            !wt.is_main,
                            egui::Button::new(RichText::new("Remove").color(p.status_error))
                                .small(),
                        )
                        .on_hover_text("Remove linked worktree (requires confirmation)")
                        .on_disabled_hover_text("Cannot remove the main repository worktree")
                        .clicked()
                    {
                        state.remove_wt_delete_branch = false;
                        state.confirm_remove_worktree = Some(wt.path.clone());
                    }
                });
            });
    }
}

pub fn render_diff_modal(
    ctx: &egui::Context,
    active_cwd: &str,
    state: &mut GitUiState,
) -> DiffStudioAction {
    crate::ui::diff_viewer::render_diff_studio(ctx, active_cwd, state)
}

fn is_detached_or_special_branch(branch: &str) -> bool {
    let b = branch.trim();
    b.is_empty()
        || b == "(detached)"
        || b == "(bare)"
        || b == "no-repo"
        || b.contains("HEAD")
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
    pub confirm_clear: bool,
    pub confirm_delete_prompt_id: Option<String>,
    pub last_edit_at: Option<Instant>,
    pub vault_search: String,
    pub vault_category: String,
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
            confirm_clear: false,
            confirm_delete_prompt_id: None,
            last_edit_at: None,
            vault_search: String::new(),
            vault_category: String::new(),
        }
    }
}

pub enum ScratchpadAction {
    None,
    Close,
    SendToActiveTerminal {
        text: String,
        submit_enter: bool,
    },
    OpenTemplatePreview {
        title: String,
        template: String,
        submit_enter: bool,
    },
    Toast(String, bool),
}

fn template_token_badge(tok: &TemplateToken) -> String {
    match tok {
        TemplateToken::Branch => "{{branch}}".to_string(),
        TemplateToken::Worktree => "{{worktree}}".to_string(),
        TemplateToken::Cwd => "{{cwd}}".to_string(),
        TemplateToken::GitStatus => "{{git_status}}".to_string(),
        TemplateToken::Diff { mode } if mode.is_empty() => "{{diff}}".to_string(),
        TemplateToken::Diff { mode } => format!("{{{{diff:{mode}}}}}"),
        TemplateToken::File(None) => "{{file}}".to_string(),
        TemplateToken::File(Some(p)) => format!("{{{{file:{p}}}}}"),
        TemplateToken::Selection => "{{selection}}".to_string(),
        TemplateToken::Clipboard => "{{clipboard}}".to_string(),
        TemplateToken::Agent => "{{agent}}".to_string(),
        TemplateToken::Profile => "{{profile}}".to_string(),
        TemplateToken::Input { name, .. } => format!("{{{{input:{name}}}}}"),
    }
}

fn append_template_var(content: &mut String, snippet: &str) {
    if !content.is_empty() && !content.ends_with([' ', '\n', '\t']) {
        content.push(' ');
    }
    content.push_str(snippet);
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
                            ui.allocate_ui_with_layout(
                                egui::vec2((ui.available_width() - 32.0).max(80.0), 18.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("📝 SCRATCHPAD & PROMPT VAULT")
                                                .color(p.accent_primary)
                                                .monospace()
                                                .strong()
                                                .size(12.0),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("✕")
                                        .on_hover_text("Close Scratchpad & Prompt Vault")
                                        .clicked()
                                    {
                                        let mut save_ok = true;
                                        if state.dirty {
                                            if let Err(e) = vault_mgr
                                                .try_save_scratchpad(&state.scratchpad_text)
                                            {
                                                save_ok = false;
                                                action = ScratchpadAction::Toast(
                                                    format!("Failed saving scratchpad: {e}"),
                                                    true,
                                                );
                                            } else {
                                                state.dirty = false;
                                                state.last_edit_at = None;
                                            }
                                        }
                                        if save_ok {
                                            state.confirm_clear = false;
                                            state.confirm_delete_prompt_id = None;
                                            action = ScratchpadAction::Close;
                                        }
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
                        ui.horizontal_wrapped(|ui| {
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
                    // Editor View wrapped in ScrollArea so long text never pushes buttons off-screen
                    egui::Frame::new()
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            let reserve_bottom = if state.confirm_clear { 104.0 } else { 58.0 };
                            let avail_h = (ui.available_height() - reserve_bottom).max(110.0);
                            let resp = egui::ScrollArea::vertical()
                                .id_salt("scratchpad_editor_scroll")
                                .max_height(avail_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add_sized(
                                        [ui.available_width(), avail_h],
                                        egui::TextEdit::multiline(&mut state.scratchpad_text)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text(
                                                "Type shared notes, specs, or prompt snippets across agent panes...",
                                            ),
                                    )
                                })
                                .inner;

                            if resp.changed() {
                                state.dirty = true;
                                state.last_edit_at = Some(Instant::now());
                                ui.ctx().request_repaint_after(Duration::from_millis(550));
                            }

                            let should_flush = state.dirty
                                && (resp.lost_focus()
                                    || state
                                        .last_edit_at
                                        .is_some_and(|t| t.elapsed() >= Duration::from_millis(500)));
                            if should_flush {
                                match vault_mgr.try_save_scratchpad(&state.scratchpad_text) {
                                    Ok(()) => {}
                                    Err(e) => {
                                        action = ScratchpadAction::Toast(
                                            format!("Failed saving scratchpad: {e}"),
                                            true,
                                        );
                                    }
                                }
                                state.dirty = false;
                                state.last_edit_at = None;
                            }

                            if state.confirm_clear {
                                ui.add_space(4.0);
                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, p.status_error))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("Clear all scratchpad notes?")
                                                    .color(p.status_error)
                                                    .small()
                                                    .strong(),
                                            );
                                            if ui
                                                .small_button(
                                                    RichText::new("Confirm Clear")
                                                        .color(p.status_error)
                                                        .strong(),
                                                )
                                                .clicked()
                                            {
                                                state.scratchpad_text.clear();
                                                state.dirty = false;
                                                state.last_edit_at = None;
                                                state.confirm_clear = false;
                                                if let Err(e) = vault_mgr.try_save_scratchpad("") {
                                                    action = ScratchpadAction::Toast(
                                                        format!("Failed clearing scratchpad: {e}"),
                                                        true,
                                                    );
                                                } else {
                                                    action = ScratchpadAction::Toast(
                                                        "Cleared shared scratchpad".to_string(),
                                                        false,
                                                    );
                                                }
                                            }
                                            if ui.small_button("Cancel").clicked() {
                                                state.confirm_clear = false;
                                            }
                                        });
                                    });
                            }

                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let has_text = !state.scratchpad_text.trim().is_empty();
                                let tok_est = estimate_tokens(&state.scratchpad_text);
                                let sc_vars = parse_placeholders(&state.scratchpad_text);

                                if ui
                                    .add_enabled(
                                        !state.scratchpad_text.is_empty(),
                                        egui::Button::new("📋 Copy"),
                                    )
                                    .on_disabled_hover_text("Scratchpad is empty")
                                    .clicked()
                                {
                                    match arboard::Clipboard::new() {
                                        Ok(mut cb) => {
                                            if cb.set_text(state.scratchpad_text.clone()).is_ok() {
                                                action = ScratchpadAction::Toast(
                                                    "Copied scratchpad to clipboard".to_string(),
                                                    false,
                                                );
                                            } else {
                                                action = ScratchpadAction::Toast(
                                                    "Failed copying scratchpad".to_string(),
                                                    true,
                                                );
                                            }
                                        }
                                        Err(e) => {
                                            action = ScratchpadAction::Toast(
                                                format!("Clipboard unavailable: {e}"),
                                                true,
                                            );
                                        }
                                    }
                                }
                                if ui
                                    .add_enabled(
                                        !state.scratchpad_text.is_empty(),
                                        egui::Button::new(
                                            RichText::new("🗑 Clear").color(p.status_error),
                                        ),
                                    )
                                    .on_disabled_hover_text("Scratchpad is empty")
                                    .clicked()
                                {
                                    state.confirm_clear = !state.confirm_clear;
                                }

                                ui.label(
                                    RichText::new(format!("~{tok_est} tok"))
                                        .color(p.fg_muted)
                                        .monospace()
                                        .small(),
                                );

                                let send_tip = if !has_active_session {
                                    "Launch or focus a live terminal session first"
                                } else {
                                    "Enter notes or prompt text to send"
                                };

                                if ui
                                    .add_enabled(
                                        has_active_session && has_text,
                                        egui::Button::new("Paste"),
                                    )
                                    .on_hover_text("Paste text into active terminal without pressing Enter")
                                    .on_disabled_hover_text(send_tip)
                                    .clicked()
                                {
                                    if sc_vars.is_empty() {
                                        action = ScratchpadAction::SendToActiveTerminal {
                                            text: state.scratchpad_text.clone(),
                                            submit_enter: false,
                                        };
                                    } else {
                                        action = ScratchpadAction::OpenTemplatePreview {
                                            title: "Scratchpad Snippet".to_string(),
                                            template: state.scratchpad_text.clone(),
                                            submit_enter: false,
                                        };
                                    }
                                }

                                let submit_btn = egui::Button::new(
                                    RichText::new("➤ Paste & Submit")
                                        .color(p.fg_on_accent)
                                        .monospace()
                                        .strong(),
                                )
                                .fill(p.accent_primary);
                                if ui
                                    .add_enabled(has_active_session && has_text, submit_btn)
                                    .on_hover_text("Paste into active terminal and press Enter")
                                    .on_disabled_hover_text(send_tip)
                                    .clicked()
                                {
                                    if sc_vars.is_empty() {
                                        action = ScratchpadAction::SendToActiveTerminal {
                                            text: state.scratchpad_text.clone(),
                                            submit_enter: true,
                                        };
                                    } else {
                                        action = ScratchpadAction::OpenTemplatePreview {
                                            title: "Scratchpad Snippet".to_string(),
                                            template: state.scratchpad_text.clone(),
                                            submit_enter: true,
                                        };
                                    }
                                }
                            });
                        });
                } else {
                    // Full Prompt Vault CRUD + Search/Filter + Variable Interpolation + JSON Export/Import
                    egui::ScrollArea::vertical()
                        .id_salt("prompt_vault_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    let form_open =
                                        state.creating_new || state.editing_prompt_id.is_some();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                                        ui.label(
                                            RichText::new("SAVED VAULT PROMPTS")
                                                .color(p.fg_muted)
                                                .small(),
                                        );
                                        if ui
                                            .small_button(
                                                RichText::new(if form_open {
                                                    "Cancel"
                                                } else {
                                                    "+ New Prompt"
                                                })
                                                .color(p.accent_primary),
                                            )
                                            .clicked()
                                        {
                                            if form_open {
                                                state.creating_new = false;
                                                state.editing_prompt_id = None;
                                            } else {
                                                state.creating_new = true;
                                                state.editing_prompt_id = None;
                                                state.form_title.clear();
                                                state.form_category = "Custom".to_string();
                                                state.form_tags.clear();
                                                state.form_content.clear();
                                            }
                                        }
                                        if ui
                                            .small_button("Export")
                                            .on_hover_text("Export prompts to JSON file")
                                            .clicked()
                                        {
                                            match vault_mgr.export_json() {
                                                Ok(json) => {
                                                    if let Some(path) = rfd::FileDialog::new()
                                                        .add_filter("JSON", &["json"])
                                                        .set_file_name("aqro-prompts.json")
                                                        .save_file()
                                                    {
                                                        match std::fs::write(&path, json) {
                                                            Ok(()) => {
                                                                action = ScratchpadAction::Toast(
                                                                    "Exported Prompt Vault JSON"
                                                                        .to_string(),
                                                                    false,
                                                                );
                                                            }
                                                            Err(e) => {
                                                                action = ScratchpadAction::Toast(
                                                                    format!("Export failed: {e}"),
                                                                    true,
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                                Err(e) => {
                                                    action = ScratchpadAction::Toast(
                                                        format!("Export failed: {e}"),
                                                        true,
                                                    );
                                                }
                                            }
                                        }
                                        if ui
                                            .small_button("Import")
                                            .on_hover_text("Import prompts from JSON file")
                                            .clicked()
                                        {
                                            if let Some(path) = rfd::FileDialog::new()
                                                .add_filter("JSON", &["json"])
                                                .pick_file()
                                            {
                                                match std::fs::read_to_string(&path) {
                                                    Ok(raw) => match vault_mgr.import_json(&raw) {
                                                        Ok(added) => {
                                                            action = ScratchpadAction::Toast(
                                                                format!(
                                                                    "Imported {added} prompt(s) into Vault"
                                                                ),
                                                                false,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            action = ScratchpadAction::Toast(
                                                                format!("Import failed: {e}"),
                                                                true,
                                                            );
                                                        }
                                                    },
                                                    Err(e) => {
                                                        action = ScratchpadAction::Toast(
                                                            format!("Failed reading file: {e}"),
                                                            true,
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    });

                                    let all_prompts = vault_mgr.list_prompts();

                                    // Search + Category Filter Bar
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let search_w = if state.vault_search.is_empty() {
                                            ui.available_width()
                                        } else {
                                            (ui.available_width() - 26.0).max(80.0)
                                        };
                                        ui.add_sized(
                                            [search_w, 22.0],
                                            egui::TextEdit::singleline(&mut state.vault_search)
                                                .hint_text("Search prompts, tags, categories..."),
                                        );
                                        if !state.vault_search.is_empty() && ui.small_button("✕").clicked() {
                                            state.vault_search.clear();
                                        }
                                    });

                                    let mut categories: BTreeSet<String> = BTreeSet::new();
                                    for prm in &all_prompts {
                                        let c = prm.category.trim();
                                        if !c.is_empty() {
                                            categories.insert(c.to_string());
                                        }
                                    }
                                    if !categories.is_empty() {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().button_padding = egui::vec2(6.0, 1.5);
                                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                            if ui
                                                .selectable_label(state.vault_category.is_empty(), "All")
                                                .clicked()
                                            {
                                                state.vault_category.clear();
                                            }
                                            for cat in &categories {
                                                let selected = state.vault_category == *cat;
                                                if ui.selectable_label(selected, cat).clicked() {
                                                    if selected {
                                                        state.vault_category.clear();
                                                    } else {
                                                        state.vault_category = cat.clone();
                                                    }
                                                }
                                            }
                                        });
                                    }

                                    ui.add_space(6.0);

                                    if form_open {
                                        egui::Frame::new()
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0, border_muted()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        RichText::new(if state.creating_new {
                                                            "Create Vault Prompt"
                                                        } else {
                                                            "Edit Vault Prompt"
                                                        })
                                                        .color(p.accent_primary)
                                                        .strong(),
                                                    );
                                                    ui.menu_button("+ Insert Variable ▾", |ui| {
                                                        for (tok_str, desc) in [
                                                            ("{{branch}}", "Current Git branch"),
                                                            ("{{worktree}}", "Active worktree branch"),
                                                            ("{{diff}}", "Current uncommitted Git diff"),
                                                            ("{{diff:staged}}", "Staged Git diff"),
                                                            ("{{file}}", "Currently previewed file"),
                                                            ("{{git_status}}", "Working tree status summary"),
                                                            ("{{selection}}", "Selected terminal text"),
                                                            ("{{clipboard}}", "System clipboard contents"),
                                                            (
                                                                "{{input:target|label=Target|default=}}",
                                                                "Interactive parameter prompt",
                                                            ),
                                                        ] {
                                                            if ui
                                                                .button(format!("{tok_str} — {desc}"))
                                                                .clicked()
                                                            {
                                                                append_template_var(
                                                                    &mut state.form_content,
                                                                    tok_str,
                                                                );
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    });
                                                });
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
                                                    .hint_text("Prompt instructions (supports {{branch}}, {{diff}}, {{file}}, ...)"),
                                                );
                                                let form_tok = estimate_tokens(&state.form_content);
                                                let form_vars = parse_placeholders(&state.form_content);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("~{form_tok} tok"))
                                                            .color(p.fg_muted)
                                                            .monospace()
                                                            .small(),
                                                    );
                                                    if !form_vars.is_empty() {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "⚡ {} template var(s)",
                                                                form_vars.len()
                                                            ))
                                                            .color(p.accent_primary)
                                                            .small(),
                                                        );
                                                    }
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    let can_save = !state.form_title.trim().is_empty()
                                                        && !state.form_content.trim().is_empty();
                                                    let save_btn = egui::Button::new(
                                                        RichText::new("Save Prompt")
                                                            .color(p.fg_on_accent)
                                                            .strong(),
                                                    )
                                                    .fill(p.accent_primary);
                                                    if ui
                                                        .add_enabled(can_save, save_btn)
                                                        .on_disabled_hover_text(
                                                            "Enter both a prompt title and instructions",
                                                        )
                                                        .clicked()
                                                    {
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

                                    let query_lower = state.vault_search.trim().to_ascii_lowercase();
                                    let filtered_prompts: Vec<_> = all_prompts
                                        .into_iter()
                                        .filter(|prm| {
                                            if !state.vault_category.is_empty()
                                                && prm.category != state.vault_category
                                            {
                                                return false;
                                            }
                                            if query_lower.is_empty() {
                                                return true;
                                            }
                                            prm.title.to_ascii_lowercase().contains(&query_lower)
                                                || prm.category.to_ascii_lowercase().contains(&query_lower)
                                                || prm.content.to_ascii_lowercase().contains(&query_lower)
                                                || prm.tags.iter().any(|t| {
                                                    t.to_ascii_lowercase().contains(&query_lower)
                                                })
                                        })
                                        .collect();

                                    if filtered_prompts.is_empty() {
                                        ui.add_space(12.0);
                                        ui.label(
                                            RichText::new(if vault_mgr.list_prompts().is_empty() {
                                                "No prompts in vault. Click + New Prompt or Import."
                                            } else {
                                                "No prompts match the active search/category filter."
                                            })
                                            .color(p.fg_muted)
                                            .small(),
                                        );
                                    }

                                    for prm in filtered_prompts {
                                        let tok_est = estimate_tokens(&prm.content);
                                        let vars = parse_placeholders(&prm.content);
                                        let has_vars = !vars.is_empty();
                                        let var_tip = vars
                                            .iter()
                                            .map(template_token_badge)
                                            .collect::<Vec<_>>()
                                            .join(", ");

                                        egui::Frame::new()
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0, border_subtle()))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(10))
                                            .outer_margin(Margin::symmetric(0, 3))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let title_max_w =
                                                        (ui.available_width() - 96.0).max(60.0);
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(title_max_w, 18.0),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&prm.title)
                                                                        .color(p.fg_primary)
                                                                        .monospace()
                                                                        .strong(),
                                                                )
                                                                .truncate(),
                                                            )
                                                            .on_hover_text(&prm.title);
                                                        },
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

                                                // Token budget pill + template variable badge
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing =
                                                        egui::vec2(6.0, 2.0);
                                                    egui::Frame::new()
                                                        .fill(p.bg_surface)
                                                        .stroke(Stroke::new(1.0, border_subtle()))
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!("~{tok_est} tok"))
                                                                    .color(p.fg_muted)
                                                                    .monospace()
                                                                    .size(10.0),
                                                            );
                                                        });
                                                    if has_vars {
                                                        egui::Frame::new()
                                                            .fill(with_alpha(p.accent_primary, 24))
                                                            .stroke(Stroke::new(1.0, border_muted()))
                                                            .corner_radius(CornerRadius::same(4))
                                                            .inner_margin(Margin::symmetric(5, 1))
                                                            .show(ui, |ui| {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "⚡ {} var(s)",
                                                                        vars.len()
                                                                    ))
                                                                    .color(p.accent_primary)
                                                                    .monospace()
                                                                    .size(10.0),
                                                                )
                                                                .on_hover_text(format!(
                                                                    "Template variables: {var_tip}"
                                                                ));
                                                            });
                                                    }
                                                });

                                                ui.add_space(2.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&prm.content)
                                                            .color(p.fg_muted)
                                                            .monospace()
                                                            .size(11.0),
                                                    )
                                                    .wrap(),
                                                );
                                                if !prm.tags.is_empty() {
                                                    ui.add_space(3.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.spacing_mut().item_spacing =
                                                            egui::vec2(4.0, 3.0);
                                                        for tag in &prm.tags {
                                                            egui::Frame::new()
                                                                .fill(p.bg_surface)
                                                                .stroke(Stroke::new(
                                                                    1.0,
                                                                    border_subtle(),
                                                                ))
                                                                .corner_radius(
                                                                    CornerRadius::same(4),
                                                                )
                                                                .inner_margin(Margin::symmetric(
                                                                    5, 1,
                                                                ))
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "#{tag}"
                                                                        ))
                                                                        .color(p.fg_muted)
                                                                        .monospace()
                                                                        .size(10.0),
                                                                    );
                                                                });
                                                        }
                                                    });
                                                }

                                                if state.confirm_delete_prompt_id.as_deref()
                                                    == Some(prm.id.as_str())
                                                {
                                                    ui.add_space(4.0);
                                                    egui::Frame::new()
                                                        .fill(p.bg_surface)
                                                        .stroke(Stroke::new(1.0, p.status_error))
                                                        .corner_radius(CornerRadius::same(6))
                                                        .inner_margin(Margin::symmetric(8, 4))
                                                        .show(ui, |ui| {
                                                            ui.horizontal_wrapped(|ui| {
                                                                ui.label(
                                                                    RichText::new(
                                                                        "Delete this prompt?",
                                                                    )
                                                                    .color(p.status_error)
                                                                    .small()
                                                                    .strong(),
                                                                );
                                                                if ui
                                                                    .small_button(
                                                                        RichText::new(
                                                                            "Confirm Delete",
                                                                        )
                                                                        .color(p.status_error)
                                                                        .strong(),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    vault_mgr
                                                                        .delete_prompt(&prm.id);
                                                                    if state
                                                                        .editing_prompt_id
                                                                        .as_deref()
                                                                        == Some(prm.id.as_str())
                                                                    {
                                                                        state.editing_prompt_id =
                                                                            None;
                                                                    }
                                                                    state
                                                                        .confirm_delete_prompt_id =
                                                                        None;
                                                                }
                                                                if ui
                                                                    .small_button("Cancel")
                                                                    .clicked()
                                                                {
                                                                    state
                                                                        .confirm_delete_prompt_id =
                                                                        None;
                                                                }
                                                            });
                                                        });
                                                }

                                                ui.add_space(4.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing =
                                                        egui::vec2(4.0, 4.0);
                                                    if ui
                                                        .add_enabled(
                                                            has_active_session,
                                                            egui::Button::new(
                                                                RichText::new("Paste")
                                                                    .color(p.fg_primary),
                                                            )
                                                            .small(),
                                                        )
                                                        .on_hover_text(if has_vars {
                                                            "Preview/fill variables & paste without submitting"
                                                        } else {
                                                            "Paste into active terminal without pressing Enter"
                                                        })
                                                        .on_disabled_hover_text(
                                                            "Launch or focus a live terminal session first",
                                                        )
                                                        .clicked()
                                                    {
                                                        if has_vars {
                                                            action = ScratchpadAction::OpenTemplatePreview {
                                                                title: prm.title.clone(),
                                                                template: prm.content.clone(),
                                                                submit_enter: false,
                                                            };
                                                        } else {
                                                            action = ScratchpadAction::SendToActiveTerminal {
                                                                text: prm.content.clone(),
                                                                submit_enter: false,
                                                            };
                                                        }
                                                    }
                                                    if ui
                                                        .add_enabled(
                                                            has_active_session,
                                                            egui::Button::new(
                                                                RichText::new("➤ Paste & Submit")
                                                                    .color(p.accent_primary)
                                                                    .strong(),
                                                            )
                                                            .small(),
                                                        )
                                                        .on_hover_text(if has_vars {
                                                            "Preview/fill variables & submit with Enter"
                                                        } else {
                                                            "Paste into active terminal and submit with Enter"
                                                        })
                                                        .on_disabled_hover_text(
                                                            "Launch or focus a live terminal session first",
                                                        )
                                                        .clicked()
                                                    {
                                                        if has_vars {
                                                            action = ScratchpadAction::OpenTemplatePreview {
                                                                title: prm.title.clone(),
                                                                template: prm.content.clone(),
                                                                submit_enter: true,
                                                            };
                                                        } else {
                                                            action = ScratchpadAction::SendToActiveTerminal {
                                                                text: prm.content.clone(),
                                                                submit_enter: true,
                                                            };
                                                        }
                                                    }
                                                    if ui.small_button("Insert").clicked() {
                                                        if !state.scratchpad_text.is_empty() {
                                                            state.scratchpad_text.push_str("\n\n");
                                                        }
                                                        state.scratchpad_text.push_str(&prm.content);
                                                        if let Err(e) = vault_mgr
                                                            .try_save_scratchpad(
                                                                &state.scratchpad_text,
                                                            )
                                                        {
                                                            action = ScratchpadAction::Toast(
                                                                format!(
                                                                    "Failed saving scratchpad: {e}"
                                                                ),
                                                                true,
                                                            );
                                                        }
                                                        state.dirty = false;
                                                        state.last_edit_at = None;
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
                                                        state.confirm_delete_prompt_id =
                                                            Some(prm.id.clone());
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

#[derive(Default, Clone)]
pub struct TemplatePreviewState {
    pub open: bool,
    pub title: String,
    pub template: String,
    #[allow(dead_code)]
    pub submit_enter: bool,
    pub inputs: HashMap<String, String>,
}

/// Optional turn-key modal for `ScratchpadAction::OpenTemplatePreview`: collects `{{input:...}}` values,
/// shows live rendered preview + token estimate, and returns `Some((rendered_text, submit_enter))` on confirm.
pub fn render_template_preview_modal(
    ctx: &egui::Context,
    state: &mut TemplatePreviewState,
    base_ctx: &PromptContext,
) -> Option<(String, bool)> {
    if !state.open {
        return None;
    }

    let p = palette();
    let tokens = parse_placeholders(&state.template);
    let mut input_defs: Vec<(String, String, String)> = Vec::new();
    for tok in &tokens {
        if let TemplateToken::Input {
            name,
            label,
            default,
        } = tok
        {
            state
                .inputs
                .entry(name.clone())
                .or_insert_with(|| default.clone());
            input_defs.push((name.clone(), label.clone(), default.clone()));
        }
    }

    let mut effective_ctx = base_ctx.clone();
    for (k, v) in &state.inputs {
        effective_ctx.inputs.insert(k.clone(), v.clone());
    }
    let rendered = render_template(&state.template, &effective_ctx);
    let tok_count = estimate_tokens(&rendered);

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).max(280.0);
    let max_h = (screen.height() - 48.0).max(220.0);
    let win_id = egui::Id::new("aqro_template_preview_modal");
    let mut open = true;
    let mut out: Option<(String, bool)> = None;

    egui::Window::new(format!("Template Preview — {}", state.title))
        .id(win_id)
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([max_w.min(680.0), max_h.min(520.0)])
        .max_size([max_w, max_h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            if !input_defs.is_empty() {
                ui.label(
                    RichText::new("TEMPLATE INPUTS")
                        .color(p.accent_primary)
                        .small()
                        .strong(),
                );
                for (name, label, default) in &input_defs {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{label}:")).color(p.fg_secondary));
                        let buf = state
                            .inputs
                            .entry(name.clone())
                            .or_insert_with(|| default.clone());
                        ui.add(
                            egui::TextEdit::singleline(buf)
                                .desired_width(f32::INFINITY)
                                .hint_text(default),
                        );
                    });
                }
                ui.separator();
            }

            ui.horizontal(|ui| {
                ui.label(RichText::new("RESOLVED PREVIEW").color(p.fg_muted).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("~{tok_count} tok"))
                            .color(p.accent_primary)
                            .monospace()
                            .small(),
                    );
                });
            });

            egui::ScrollArea::vertical()
                .id_salt("template_preview_scroll")
                .max_height((ui.available_height() - 48.0).max(120.0))
                .show(ui, |ui| {
                    egui::Frame::new()
                        .fill(p.bg_base)
                        .stroke(Stroke::new(1.0, border_subtle()))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&rendered)
                                        .color(p.fg_primary)
                                        .monospace()
                                        .size(11.5),
                                )
                                .wrap(),
                            );
                        });
                });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Paste").clicked() {
                    out = Some((rendered.clone(), false));
                    state.open = false;
                }
                let submit_btn = egui::Button::new(
                    RichText::new("➤ Paste & Submit")
                        .color(p.fg_on_accent)
                        .strong(),
                )
                .fill(p.accent_primary);
                if ui.add(submit_btn).clicked() {
                    out = Some((rendered.clone(), true));
                    state.open = false;
                }
                if ui.button("Cancel").clicked() {
                    state.open = false;
                }
            });
        });

    if !open
        || (!ctx.memory(|m| m.any_popup_open())
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
    {
        state.open = false;
    }

    out
}
