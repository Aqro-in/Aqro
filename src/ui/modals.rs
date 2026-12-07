use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Context, CornerRadius, FontId, Key, Margin, Modifiers, RichText, Stroke, TextStyle};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as NucleoConfig, Matcher, Utf32Str};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::managers::audit::{AuditEvent, AuditEventKind, AuditLogger};
use crate::managers::git::GitWorktreeInfo;
use crate::managers::policy::evaluate_command_risk;
use crate::managers::profiles::{mask_secret, validate_cli_arg, ProfileManager};
use crate::managers::prompts::PromptVaultManager;
use crate::managers::sanitize_slug;
use crate::managers::skills::{
    estimate_tokens as estimate_skill_tokens, SkillLibrary, SkillSyncRecord, SKILL_ECOSYSTEMS,
};
use crate::managers::tasks::FrecencyRecord;
use crate::theme::{border_muted, border_subtle, palette};
use crate::types::{
    AgentInfo, AgentTask, AgentType, ExecutionPolicy, NewProjectWizardState, PaneState, Profile,
    Project, RiskLevel, Skill, SkillSource, SplitDirection, TemplateType, Workspace,
};
use crate::ui::icons::{ui_icon, Icon};

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name
        .trim()
        .split('.')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn validate_project_folder_name(raw: &str) -> Option<&'static str> {
    if raw.trim().is_empty() {
        return None;
    }
    let clean = raw.trim().trim_matches('.').trim();
    if clean.is_empty() {
        return Some("Project name cannot consist solely of dots.");
    }
    if clean.contains("..") {
        return Some("Project name cannot contain '..'.");
    }
    if clean.chars().any(|c| {
        matches!(c, '\\' | '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || c.is_control()
    }) {
        return Some("Avoid path separators and reserved characters (\\ / : < > \" | ? *).");
    }
    if is_reserved_windows_name(clean) {
        return Some("Reserved Windows device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9) are disallowed.");
    }
    None
}

fn is_valid_profile_alias(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let slug = sanitize_slug(trimmed);
    !is_reserved_windows_name(trimmed) && !is_reserved_windows_name(&slug)
}

/// Quote-aware CLI argument tokenizer preserving Windows path backslashes.
fn tokenize_cli_args(raw: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            '\\' if in_double => {
                if matches!(chars.peek(), Some('"')) {
                    if let Some(next_ch) = chars.next() {
                        cur.push(next_ch);
                    }
                } else {
                    cur.push(ch);
                }
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }

    if in_single || in_double {
        return Err("Unclosed quote in extra CLI flags.".to_string());
    }
    if has_token {
        args.push(cur);
    }
    Ok(args)
}

// ── 1. Session Launcher Modal (Alt+N) ──

pub struct LauncherState {
    pub open: bool,
    pub name: String,
    pub agent: AgentType,
    pub profile_id: String,
    pub cwd: String,
    pub split_dir: SplitDirection,
    pub isolate_worktree: bool,
    pub worktree_slug: String,
    pub base_branch: String,
    pub policy: ExecutionPolicy,
    pub effort: String,
    pub custom_args: String,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            open: false,
            name: String::new(),
            agent: AgentType::Agy,
            profile_id: String::new(),
            cwd: String::new(),
            split_dir: SplitDirection::Horizontal,
            isolate_worktree: false,
            worktree_slug: String::new(),
            base_branch: String::new(),
            policy: ExecutionPolicy::Guarded,
            effort: "high".to_string(),
            custom_args: String::new(),
        }
    }
}

pub struct LaunchRequest {
    pub name: Option<String>,
    pub agent: AgentType,
    pub profile_id: Option<String>,
    pub cwd: String,
    pub isolate_worktree: bool,
    pub worktree_slug: String,
    pub base_branch: Option<String>,
    pub policy: ExecutionPolicy,
    pub args: Vec<String>,
    pub split_dir: SplitDirection,
}

pub fn render_launcher_modal(
    ctx: &Context,
    state: &mut LauncherState,
    agents: &[AgentInfo],
    profiles: &[Profile],
) -> Option<LaunchRequest> {
    if !state.open {
        return None;
    }

    // Clear stale or mismatched profile IDs while preserving explicit System Default ("").
    if state.agent == AgentType::Custom
        || (!state.profile_id.is_empty()
            && !profiles
                .iter()
                .any(|pr| pr.id == state.profile_id && pr.agent == state.agent))
    {
        state.profile_id.clear();
    }

    let p = palette();
    let mut launched: Option<LaunchRequest> = None;
    let mut open = state.open;
    let mut close_win = false;
    let wants_kbd_before = ctx.wants_keyboard_input();
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(340.0);
    let max_h = (screen.height() - 24.0).max(240.0);
    let body_max_h = (screen.height() - 126.0).max(160.0);

    egui::Window::new("▸ New Agent CLI Session")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(480.0_f32.min(max_w))
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let parsed_args = tokenize_cli_args(&state.custom_args);
            let name_trimmed = state.name.trim();
            let name_validation = if name_trimmed.is_empty() {
                Ok(None)
            } else {
                crate::crew::identity::validate_name(name_trimmed).map(Some)
            };

            egui::ScrollArea::vertical()
                .id_salt("launcher_body_scroll")
                .max_height(body_max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Select Agent CLI (7 Ecosystems)")
                            .color(p.fg_secondary)
                            .monospace(),
                    );
                    egui::Grid::new("launcher_agent_cards")
                        .num_columns(2)
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            for (idx, &ag) in AgentType::ALL_AGENTS.iter().enumerate() {
                                let info = agents.iter().find(|a| a.id == ag);
                                let display_name = info
                                    .map(|a| a.name.as_str())
                                    .unwrap_or_else(|| ag.display_name());
                                let detected = info.map(|a| a.detected).unwrap_or(false);
                                let version_text = info.and_then(|a| a.version.as_deref()).unwrap_or(
                                    if detected {
                                        "detected"
                                    } else {
                                        "shell fallback (not on PATH)"
                                    },
                                );
                                let selected = state.agent == ag;
                                let stroke = if selected {
                                    Stroke::new(1.3, p.accent_primary)
                                } else {
                                    Stroke::new(1.0, border_subtle())
                                };
                                let resp = egui::Frame::new()
                                    .fill(if selected { p.bg_card } else { p.bg_base })
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.set_min_width(200.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(display_name)
                                                    .color(if selected {
                                                        p.accent_primary
                                                    } else {
                                                        p.fg_primary
                                                    })
                                                    .monospace()
                                                    .strong(),
                                            );
                                            if detected {
                                                ui.colored_label(p.status_working, "●");
                                            } else {
                                                ui.colored_label(p.fg_dim, "○");
                                            }
                                        });
                                        ui.label(
                                            RichText::new(version_text)
                                                .color(p.fg_muted)
                                                .small(),
                                        );
                                    })
                                    .response
                                    .interact(egui::Sense::click());

                                if resp.clicked() {
                                    state.agent = ag;
                                    let def = profiles
                                        .iter()
                                        .find(|pr| pr.agent == ag && pr.is_default);
                                    state.profile_id =
                                        def.map(|pr| pr.id.clone()).unwrap_or_default();
                                }
                                if idx % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                            // 8th slot in the 2-column grid for Native System Shell
                            let shell_selected = state.agent == AgentType::Custom;
                            let shell_stroke = if shell_selected {
                                Stroke::new(1.3, p.accent_primary)
                            } else {
                                Stroke::new(1.0, border_subtle())
                            };
                            let shell_resp = egui::Frame::new()
                                .fill(if shell_selected { p.bg_card } else { p.bg_base })
                                .stroke(shell_stroke)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.set_min_width(200.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Native System Shell")
                                                .color(if shell_selected {
                                                    p.accent_primary
                                                } else {
                                                    p.fg_primary
                                                })
                                                .monospace()
                                                .strong(),
                                        );
                                        ui.colored_label(p.status_working, "●");
                                    });
                                    ui.label(
                                        RichText::new("PowerShell / Bash")
                                            .color(p.fg_muted)
                                            .small(),
                                    );
                                })
                                .response
                                .interact(egui::Sense::click());
                            if shell_resp.clicked() {
                                state.agent = AgentType::Custom;
                                state.profile_id.clear();
                            }
                            ui.end_row();
                        });

                    let agent_profiles: Vec<&Profile> =
                        profiles.iter().filter(|pr| pr.agent == state.agent).collect();
                    if !agent_profiles.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Account Profile Isolation")
                                .color(p.fg_secondary)
                                .monospace(),
                        );
                        let selected_label = agent_profiles
                            .iter()
                            .find(|pr| pr.id == state.profile_id)
                            .map(|pr| format!("{} ({})", pr.alias, pr.name))
                            .unwrap_or_else(|| "System Default Environment".to_string());

                        let combo_w = (ui.available_width() - 4.0).clamp(240.0, 440.0);
                        egui::ComboBox::from_id_salt("launcher_profile_combo")
                            .width(combo_w)
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut state.profile_id,
                                    String::new(),
                                    "System Default Environment",
                                );
                                for pr in agent_profiles {
                                    let lbl = if pr.is_default {
                                        format!("{} ({}) ★", pr.alias, pr.name)
                                    } else {
                                        format!("{} ({})", pr.alias, pr.name)
                                    };
                                    ui.selectable_value(&mut state.profile_id, pr.id.clone(), lbl);
                                }
                            });
                    }

                    ui.add_space(6.0);
                    ui.label(RichText::new("Name (Optional)").color(p.fg_secondary).monospace());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .desired_width(f32::INFINITY)
                            .hint_text("Auto-named if blank (e.g. Builder, Code Reviewer)..."),
                    );
                    if let Err(ref name_err) = name_validation {
                        ui.label(
                            RichText::new(format!("⚠ {name_err}"))
                                .color(p.status_error)
                                .small(),
                        );
                    }

                    ui.add_space(6.0);
                    ui.label(RichText::new("Working Directory").color(p.fg_secondary).monospace());
                    ui.horizontal(|ui| {
                        let cwd_w = (ui.available_width() - 92.0).max(160.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut state.cwd)
                                .desired_width(cwd_w)
                                .hint_text("C:\\Projects\\my-app"),
                        );
                        if ui.button("Browse...").clicked() {
                            let mut dlg = rfd::FileDialog::new();
                            let trimmed = state.cwd.trim();
                            if !trimmed.is_empty() && std::path::Path::new(trimmed).is_dir() {
                                dlg = dlg.set_directory(trimmed);
                            }
                            if let Some(picked) = dlg.pick_folder() {
                                state.cwd = picked.to_string_lossy().to_string();
                            }
                        }
                    });
                    let cwd_trimmed = state.cwd.trim();
                    if !cwd_trimmed.is_empty() && !std::path::Path::new(cwd_trimmed).is_dir() {
                        ui.label(
                            RichText::new(
                                "⚠ Directory does not exist on disk (session falls back to home directory; Git worktree requires a valid repo).",
                            )
                            .color(p.status_needs_you)
                            .small(),
                        );
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Placement:").color(p.fg_secondary).monospace());
                        ui.selectable_value(
                            &mut state.split_dir,
                            SplitDirection::Horizontal,
                            "⫼ Split Right",
                        );
                        ui.selectable_value(
                            &mut state.split_dir,
                            SplitDirection::Vertical,
                            "⊟ Split Down",
                        );
                    });

                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0, border_subtle()))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.checkbox(
                                &mut state.isolate_worktree,
                                "Isolate in dedicated Git Worktree (branch aqro/*)",
                            );
                            if state.isolate_worktree {
                                ui.add_space(4.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.worktree_slug)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Branch slug (e.g. feat-auth or bugfix-ui)..."),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.base_branch)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Base branch (optional, e.g. main or develop)..."),
                                );
                            }
                        });

                    if state.agent != AgentType::Custom {
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(
                                1.0,
                                if state.policy == ExecutionPolicy::Unrestricted {
                                    p.status_needs_you
                                } else {
                                    border_subtle()
                                },
                            ))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui_icon(ui, Icon::Shield, 14.0, p.accent_primary);
                                    ui.label(
                                        RichText::new("Execution Policy")
                                            .color(p.fg_secondary)
                                            .monospace()
                                            .strong(),
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.selectable_value(
                                        &mut state.policy,
                                        ExecutionPolicy::Guarded,
                                        "Guarded (Default)",
                                    );
                                    ui.selectable_value(
                                        &mut state.policy,
                                        ExecutionPolicy::WorkspaceSafe,
                                        "Workspace Safe",
                                    );
                                    ui.selectable_value(
                                        &mut state.policy,
                                        ExecutionPolicy::Unrestricted,
                                        "Unrestricted",
                                    );
                                });
                                let policy_desc = match state.policy {
                                    ExecutionPolicy::Guarded => {
                                        "Interactive confirmations active; high & critical risk commands gated."
                                    }
                                    ExecutionPolicy::WorkspaceSafe => {
                                        "Scoped workspace reads/builds allowed; destructive git/system ops gated."
                                    }
                                    ExecutionPolicy::Unrestricted => {
                                        "⚠ Skips interactive permission prompts where supported; critical guardrails still apply."
                                    }
                                };
                                ui.label(
                                    RichText::new(policy_desc)
                                        .color(if state.policy == ExecutionPolicy::Unrestricted {
                                            p.status_needs_you
                                        } else {
                                            p.fg_muted
                                        })
                                        .small(),
                                );

                                if state.agent == AgentType::Agy {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Reasoning Effort:")
                                                .color(p.fg_muted)
                                                .small(),
                                        );
                                        for lvl in ["low", "medium", "high"] {
                                            ui.selectable_value(
                                                &mut state.effort,
                                                lvl.to_string(),
                                                lvl.to_uppercase(),
                                            );
                                        }
                                    });
                                }
                            });
                    }

                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.custom_args)
                            .desired_width(f32::INFINITY)
                            .hint_text("Optional extra CLI flags (quote-aware)..."),
                    );
                    if let Err(ref arg_err) = parsed_args {
                        ui.label(RichText::new(format!("⚠ {arg_err}")).color(p.status_error).small());
                    }
                });

            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_launch = parsed_args.is_ok() && name_validation.is_ok();
                    let go = egui::Button::new(
                        RichText::new("▸ Launch Session")
                            .color(p.fg_on_accent)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    let enter_launch = can_launch
                        && !wants_kbd_before
                        && !ctx.wants_keyboard_input()
                        && !ctx.memory(|m| m.any_popup_open())
                        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                    if ui.add_enabled(can_launch, go).clicked() || enter_launch {
                        let mut args = Vec::new();
                        if state.policy == ExecutionPolicy::Unrestricted
                            && matches!(state.agent, AgentType::Agy | AgentType::Claude)
                        {
                            args.push("--dangerously-skip-permissions".to_string());
                        }
                        if state.agent == AgentType::Agy {
                            args.push("--effort".to_string());
                            args.push(state.effort.clone());
                        }
                        if let Ok(extra) = parsed_args {
                            args.extend(extra);
                        }
                        let base_branch = {
                            let b = state.base_branch.trim();
                            if state.isolate_worktree && !b.is_empty() {
                                Some(b.to_string())
                            } else {
                                None
                            }
                        };
                        launched = Some(LaunchRequest {
                            name: name_validation.ok().flatten(),
                            agent: state.agent,
                            profile_id: if state.profile_id.is_empty() {
                                None
                            } else {
                                Some(state.profile_id.clone())
                            },
                            cwd: state.cwd.trim().to_string(),
                            isolate_worktree: state.isolate_worktree,
                            worktree_slug: state.worktree_slug.trim().to_string(),
                            base_branch,
                            policy: state.policy,
                            args,
                            split_dir: state.split_dir,
                        });
                        state.name.clear();
                        state.isolate_worktree = false;
                        state.worktree_slug.clear();
                        state.base_branch.clear();
                        state.custom_args.clear();
                        close_win = true;
                    }
                });
            });
        });

    if close_win
        || (!ctx.memory(|m| m.any_popup_open())
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
    {
        open = false;
    }
    state.open = open;
    launched
}

// ── 2. Multi-Step Project Creation Wizard (Alt+O) ──

pub fn render_project_wizard(
    ctx: &Context,
    is_open: &mut bool,
    wiz: &mut NewProjectWizardState,
    skill_lib: &SkillLibrary,
    vault_mgr: &PromptVaultManager,
) -> Option<NewProjectWizardState> {
    if !*is_open {
        return None;
    }
    let p = palette();
    let mut completed: Option<NewProjectWizardState> = None;
    let mut open = *is_open;
    let mut close_win = false;

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(340.0);
    let max_h = (screen.height() - 24.0).max(240.0);
    let scroll_h = (screen.height() - 180.0).clamp(160.0, 340.0);

    let name_err = validate_project_folder_name(&wiz.name);
    let can_advance =
        !wiz.name.trim().is_empty() && !wiz.path.trim().is_empty() && name_err.is_none();

    egui::Window::new("✨ New Project Wizard")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_size([620.0_f32.min(max_w), 470.0_f32.min(max_h)])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let steps = [
                (1, "1. Basics"),
                (2, "2. Template"),
                (3, "3. Agents"),
                (4, "4. Skills & Vault"),
                (5, "5. Review"),
            ];
            ui.horizontal(|ui| {
                for (num, label) in steps {
                    let active = wiz.step == num;
                    let done = wiz.step > num;
                    let col = if active {
                        p.accent_primary
                    } else if done {
                        p.status_working
                    } else {
                        p.fg_dim
                    };
                    let enabled = num == 1 || can_advance;
                    let resp = ui
                        .add_enabled_ui(enabled, |ui| {
                            ui.selectable_label(active, RichText::new(label).color(col).monospace())
                        })
                        .inner;
                    if resp.clicked() && enabled {
                        wiz.step = num;
                        wiz.error = None;
                    }
                }
            });
            ui.separator();

            if let Some(ref err) = wiz.error {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, p.status_error))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.colored_label(p.status_error, err);
                    });
                ui.add_space(4.0);
            }

            egui::ScrollArea::vertical()
                .id_salt("wizard_step_scroll")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| match wiz.step {
                    1 => {
                        ui.heading(RichText::new("Project Name & Location").color(p.fg_primary));
                        ui.label(
                            RichText::new("Configure folder name and parent workspace directory.")
                                .color(p.fg_muted),
                        );
                        ui.add_space(12.0);
                        ui.label(RichText::new("Project Name *").color(p.fg_secondary).monospace());
                        ui.add(
                            egui::TextEdit::singleline(&mut wiz.name)
                                .desired_width(f32::INFINITY)
                                .hint_text("my-next-gen-service"),
                        );
                        if let Some(err) = name_err {
                            ui.label(RichText::new(format!("⚠ {err}")).color(p.status_error).small());
                        }
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Parent Directory *")
                                .color(p.fg_secondary)
                                .monospace(),
                        );
                        ui.horizontal(|ui| {
                            let path_w = (ui.available_width() - 92.0).max(160.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut wiz.path)
                                    .desired_width(path_w)
                                    .hint_text("C:\\Projects"),
                            );
                            if ui.button("Browse...").clicked() {
                                let mut dlg = rfd::FileDialog::new();
                                let trimmed = wiz.path.trim();
                                if !trimmed.is_empty() && std::path::Path::new(trimmed).is_dir() {
                                    dlg = dlg.set_directory(trimmed);
                                }
                                if let Some(dir) = dlg.pick_folder() {
                                    wiz.path = dir.to_string_lossy().to_string();
                                }
                            }
                        });
                        if wiz.path.trim().is_empty() {
                            ui.label(
                                RichText::new("⚠ Parent directory is required.")
                                    .color(p.status_error)
                                    .small(),
                            );
                        }
                        if !wiz.name.trim().is_empty() && name_err.is_none() {
                            let preview = std::path::Path::new(wiz.path.trim()).join(wiz.name.trim());
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!("Target path: {}", preview.display()))
                                    .color(p.accent_primary)
                                    .small(),
                            );
                        }
                    }
                    2 => {
                        ui.heading(RichText::new("Starter Stack Template").color(p.fg_primary));
                        ui.add_space(8.0);
                        for tpl in TemplateType::ALL {
                            let selected = wiz.template == tpl;
                            let card_min_w = (ui.available_width() - 24.0).max(200.0);
                            let resp = egui::Frame::new()
                                .fill(if selected { p.bg_card } else { p.bg_base })
                                .stroke(Stroke::new(
                                    1.2,
                                    if selected {
                                        p.accent_primary
                                    } else {
                                        border_subtle()
                                    },
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .outer_margin(Margin::symmetric(0, 3))
                                .show(ui, |ui| {
                                    ui.set_min_width(card_min_w);
                                    ui.label(
                                        RichText::new(tpl.title())
                                            .color(if selected {
                                                p.accent_primary
                                            } else {
                                                p.fg_primary
                                            })
                                            .monospace()
                                            .strong(),
                                    );
                                    ui.label(RichText::new(tpl.subtitle()).color(p.fg_muted).small());
                                })
                                .response
                                .interact(egui::Sense::click());
                            if resp.clicked() {
                                wiz.template = tpl;
                            }
                        }
                    }
                    3 => {
                        let total: u8 = wiz.agent_windows.values().sum();
                        ui.heading(
                            RichText::new(format!(
                                "Multi-Agent Terminal Windows (Total: {total})"
                            ))
                            .color(p.fg_primary),
                        );
                        ui.label(
                            RichText::new(
                                "Choose how many parallel CLI agent panes to tile automatically on launch.",
                            )
                            .color(p.fg_muted),
                        );
                        ui.add_space(10.0);
                        for ag in AgentType::ALL_AGENTS {
                            let count = wiz.agent_windows.entry(ag).or_insert(0);
                            egui::Frame::new()
                                .fill(p.bg_card)
                                .stroke(Stroke::new(1.0, border_subtle()))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .outer_margin(Margin::symmetric(0, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(ag.display_name())
                                                    .color(ag.accent_color())
                                                    .monospace()
                                                    .strong(),
                                            );
                                            ui.label(
                                                RichText::new(ag.description())
                                                    .color(p.fg_muted)
                                                    .small(),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("+").clicked() && *count < 5 {
                                                    *count += 1;
                                                }
                                                ui.label(
                                                    RichText::new(format!("  {count}  "))
                                                        .color(p.accent_primary)
                                                        .monospace()
                                                        .strong(),
                                                );
                                                if ui.button("−").clicked() && *count > 0 {
                                                    *count -= 1;
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    }
                    4 => {
                        ui.heading(RichText::new("Skills & Vault Context").color(p.fg_primary));
                        ui.label(
                            RichText::new(
                                "Selected skills are injected into every chosen agent ecosystem folder automatically.",
                            )
                            .color(p.fg_muted),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("Installed Skills Library")
                                .color(p.accent_secondary)
                                .monospace()
                                .strong(),
                        );
                        let installed = skill_lib.list_installed();
                        if installed.is_empty() {
                            ui.label(
                                RichText::new("No skills installed yet (open Alt+S Marketplace anytime).")
                                    .color(p.fg_dim)
                                    .small(),
                            );
                        } else {
                            ui.horizontal_wrapped(|ui| {
                                for sk in installed {
                                    let checked = wiz.skills.contains(&sk.name);
                                    if ui.selectable_label(checked, &sk.name).clicked() {
                                        if checked {
                                            wiz.skills.retain(|x| x != &sk.name);
                                        } else {
                                            wiz.skills.push(sk.name.clone());
                                        }
                                    }
                                }
                            });
                        }

                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Attach Vault Prompts (saved to CONTEXT_PROMPTS.md)")
                                .color(p.accent_primary)
                                .monospace()
                                .strong(),
                        );
                        for prm in vault_mgr.list_prompts() {
                            let checked = wiz.attached_prompt_ids.contains(&prm.id);
                            if ui
                                .selectable_label(
                                    checked,
                                    format!("{} [{}]", prm.title, prm.category),
                                )
                                .clicked()
                            {
                                if checked {
                                    wiz.attached_prompt_ids.retain(|x| x != &prm.id);
                                } else {
                                    wiz.attached_prompt_ids.push(prm.id.clone());
                                }
                            }
                        }
                    }
                    _ => {
                        ui.heading(RichText::new("Review & Scaffold").color(p.accent_primary));
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0, border_muted()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("Project:   {}", wiz.name.trim()))
                                        .monospace(),
                                );
                                ui.label(
                                    RichText::new(format!("Directory: {}", wiz.path.trim()))
                                        .monospace(),
                                );
                                ui.label(
                                    RichText::new(format!("Template:  {}", wiz.template.title()))
                                        .monospace(),
                                );
                                let win_summary: Vec<String> = AgentType::ALL_AGENTS
                                    .iter()
                                    .filter_map(|a| {
                                        let c = wiz.agent_windows.get(a).copied().unwrap_or(0);
                                        if c > 0 {
                                            Some(format!("{}× {}", c, a.short_badge()))
                                        } else {
                                            None
                                        }
                                    })
                                    .collect();
                                ui.label(
                                    RichText::new(format!(
                                        "Panes:     {}",
                                        if win_summary.is_empty() {
                                            "1× AGY (default)".to_string()
                                        } else {
                                            win_summary.join(", ")
                                        }
                                    ))
                                    .color(p.accent_primary)
                                    .monospace(),
                                );
                                ui.label(
                                    RichText::new(format!("Skills:    {}", wiz.skills.len()))
                                        .monospace(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "Prompts:   {}",
                                        wiz.attached_prompt_ids.len()
                                    ))
                                    .monospace(),
                                );
                            });
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(wiz.step > 1, egui::Button::new("← Back"))
                    .clicked()
                {
                    wiz.error = None;
                    wiz.step -= 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if wiz.step < 5 {
                        let nxt = egui::Button::new(
                            RichText::new("Next Step →")
                                .color(p.fg_on_accent)
                                .monospace()
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add_enabled(can_advance, nxt).clicked() {
                            wiz.error = None;
                            wiz.step += 1;
                        }
                    } else {
                        let create_btn = egui::Button::new(
                            RichText::new("✨ Create & Launch Workspace")
                                .color(p.fg_on_accent)
                                .monospace()
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add_enabled(can_advance, create_btn).clicked() {
                            completed = Some(wiz.clone());
                            close_win = true;
                        }
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    *is_open = open;
    completed
}

// ── 3. Skill Library & Open-Source Marketplace Modal (Alt+S) ──

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum SkillModalTab {
    Marketplace,
    Installed,
    ProjectSync,
    ImportUrl,
    CreateEdit,
}

pub struct SkillModalState {
    pub open: bool,
    pub tab: SkillModalTab,
    pub market_search: String,
    pub category: String,
    pub source_filter: Option<SkillSource>,
    pub inject_agent: AgentType,
    pub import_url: String,
    pub import_rx: Option<Receiver<Result<Skill, String>>>,
    pub form_name: String,
    pub form_title: String,
    pub form_desc: String,
    pub form_triggers: String,
    pub form_tags: String,
    pub form_content: String,
    pub editing_original_name: Option<String>,
    pub confirm_delete_skill: Option<String>,
    pub status_msg: Option<(String, bool)>,
    pub sync_targets: Vec<AgentType>,
    pub sync_records: Vec<SkillSyncRecord>,
    pub sync_scanned_cwd: String,
    pub sync_dirty: bool,
}

impl Default for SkillModalState {
    fn default() -> Self {
        Self {
            open: false,
            tab: SkillModalTab::Marketplace,
            market_search: String::new(),
            category: "All".to_string(),
            source_filter: None,
            inject_agent: AgentType::Agy,
            import_url: String::new(),
            import_rx: None,
            form_name: String::new(),
            form_title: String::new(),
            form_desc: String::new(),
            form_triggers: String::new(),
            form_tags: String::new(),
            form_content: String::new(),
            editing_original_name: None,
            confirm_delete_skill: None,
            status_msg: None,
            sync_targets: AgentType::ALL_AGENTS.to_vec(),
            sync_records: Vec::new(),
            sync_scanned_cwd: String::new(),
            sync_dirty: true,
        }
    }
}

fn clear_skill_form(state: &mut SkillModalState) {
    state.editing_original_name = None;
    state.form_name.clear();
    state.form_title.clear();
    state.form_desc.clear();
    state.form_triggers.clear();
    state.form_tags.clear();
    state.form_content.clear();
}

pub fn render_skill_library_modal(
    ctx: &Context,
    state: &mut SkillModalState,
    skill_lib: &SkillLibrary,
    active_cwd: &str,
) {
    // Poll async URL import completion even if modal was closed
    let mut finish_rx = false;
    if let Some(ref rx) = state.import_rx {
        match rx.try_recv() {
            Ok(Ok(sk)) => {
                state.status_msg = Some((format!("Imported skill '{}'!", sk.name), false));
                state.import_url.clear();
                state.sync_dirty = true;
                state.tab = SkillModalTab::Installed;
                finish_rx = true;
            }
            Ok(Err(e)) => {
                state.status_msg = Some((e, true));
                finish_rx = true;
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(TryRecvError::Disconnected) => {
                state.status_msg = Some((
                    "Skill URL import worker stopped unexpectedly.".to_string(),
                    true,
                ));
                finish_rx = true;
            }
        }
    }
    if finish_rx {
        state.import_rx = None;
    }

    if !state.open {
        return;
    }
    let p = palette();
    let mut open = state.open;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(360.0);
    let max_h = (screen.height() - 68.0).max(260.0);

    egui::Window::new("📚 Skill Library & Open-Source Hub")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([790.0_f32.min(max_w), 520.0_f32.min(max_h)])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let prev_tab = state.tab;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::Marketplace,
                    "🌐 1-Click Marketplace",
                );
                let inst_cnt = skill_lib.list_installed().len();
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::Installed,
                    format!("📦 Installed ({inst_cnt})"),
                );
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::ProjectSync,
                    "🔄 Project Sync",
                );
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::ImportUrl,
                    "🔗 Import GitHub / URL",
                );
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::CreateEdit,
                    "✎ Create / Edit Skill",
                );
            });
            if state.tab != prev_tab {
                state.status_msg = None;
                state.confirm_delete_skill = None;
                if state.tab == SkillModalTab::CreateEdit {
                    clear_skill_form(state);
                } else if state.tab == SkillModalTab::ProjectSync {
                    state.sync_dirty = true;
                }
            }
            ui.separator();

            if let Some((ref msg, is_err)) = state.status_msg {
                ui.colored_label(
                    if is_err {
                        p.status_error
                    } else {
                        p.status_working
                    },
                    msg,
                );
            }

            match state.tab {
                SkillModalTab::Marketplace => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.market_search)
                                .desired_width(220.0)
                                .hint_text("🔍 Search skills, tags, stacks..."),
                        );
                        for cat in [
                            "All",
                            "Architecture",
                            "Languages",
                            "Frontend",
                            "Backend",
                            "Testing",
                            "Security",
                            "DevOps",
                        ] {
                            if ui.selectable_label(state.category == cat, cat).clicked() {
                                state.category = cat.to_string();
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Ecosystem:").color(p.fg_dim).small());
                        if ui
                            .selectable_label(state.source_filter.is_none(), "All")
                            .clicked()
                        {
                            state.source_filter = None;
                        }
                        for src in [
                            SkillSource::Agy,
                            SkillSource::Claude,
                            SkillSource::Opensource,
                        ] {
                            if ui
                                .selectable_label(state.source_filter == Some(src), src.label())
                                .clicked()
                            {
                                state.source_filter = Some(src);
                            }
                        }
                    });
                    ui.add_space(4.0);

                    let items = skill_lib.list_marketplace(
                        &state.market_search,
                        &state.category,
                        state.source_filter,
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("skill_market_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if items.is_empty() {
                                ui.add_space(16.0);
                                ui.label(
                                    RichText::new(
                                        "No marketplace skills match your current search or filters.",
                                    )
                                    .color(p.fg_muted),
                                );
                            }
                            for item in items {
                                let confirming = state.confirm_delete_skill.as_deref()
                                    == Some(item.name.as_str());
                                let tok = estimate_skill_tokens(&item.content);
                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .outer_margin(Margin::symmetric(0, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let right_reserve = if confirming { 215.0 } else { 190.0 };
                                            let left_w =
                                                (ui.available_width() - right_reserve).max(120.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(left_w, 20.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&item.title)
                                                                .color(p.fg_primary)
                                                                .monospace()
                                                                .strong(),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(&item.title);
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "[{}] ★{} · ~{tok} tok",
                                                            item.source.label(),
                                                            item.stars
                                                        ))
                                                        .color(p.accent_primary)
                                                        .small(),
                                                    );
                                                },
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if item.is_installed {
                                                        if confirming {
                                                            if ui.small_button("Cancel").clicked() {
                                                                state.confirm_delete_skill = None;
                                                            }
                                                            if ui
                                                                .small_button(
                                                                    RichText::new(
                                                                        "Confirm Uninstall",
                                                                    )
                                                                    .color(p.status_error)
                                                                    .strong(),
                                                                )
                                                                .clicked()
                                                            {
                                                                if skill_lib
                                                                    .delete_skill(&item.name)
                                                                {
                                                                    state.sync_dirty = true;
                                                                    state.status_msg = Some((
                                                                        format!(
                                                                            "Uninstalled skill '{}'",
                                                                            item.name
                                                                        ),
                                                                        false,
                                                                    ));
                                                                } else {
                                                                    state.status_msg = Some((
                                                                        format!(
                                                                            "Failed to uninstall '{}'",
                                                                            item.name
                                                                        ),
                                                                        true,
                                                                    ));
                                                                }
                                                                state.confirm_delete_skill = None;
                                                            }
                                                        } else {
                                                            if ui
                                                                .small_button(
                                                                    RichText::new("Uninstall")
                                                                        .color(p.status_error),
                                                                )
                                                                .clicked()
                                                            {
                                                                state.confirm_delete_skill =
                                                                    Some(item.name.clone());
                                                            }
                                                            ui.colored_label(
                                                                p.status_working,
                                                                "✓ Installed",
                                                            );
                                                        }
                                                    } else if ui
                                                        .button(
                                                            RichText::new("⬇ Install")
                                                                .color(p.accent_primary)
                                                                .monospace(),
                                                        )
                                                        .clicked()
                                                    {
                                                        match skill_lib
                                                            .install_marketplace_skill(&item.id)
                                                        {
                                                            Ok(sk) => {
                                                                state.sync_dirty = true;
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Installed '{}' to ~/.aqro/skills/",
                                                                        sk.name
                                                                    ),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                state.status_msg = Some((e, true));
                                                            }
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            RichText::new(&item.description)
                                                .color(p.fg_muted)
                                                .size(11.5),
                                        );
                                    });
                            }
                        });
                }
                SkillModalTab::Installed => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Target Agent Ecosystem for Injection:")
                                .color(p.fg_secondary)
                                .small(),
                        );
                        for ag in AgentType::ALL_AGENTS {
                            ui.selectable_value(&mut state.inject_agent, ag, ag.short_badge());
                        }
                    });
                    ui.add_space(4.0);

                    let installed = skill_lib.list_installed();
                    egui::ScrollArea::vertical()
                        .id_salt("skill_installed_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if installed.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "No skills installed in ~/.aqro/skills yet. Install from Marketplace!",
                                    )
                                    .color(p.fg_muted),
                                );
                            }
                            for sk in installed {
                                let confirming = state.confirm_delete_skill.as_deref()
                                    == Some(sk.name.as_str());
                                let tok = estimate_skill_tokens(&sk.content);
                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .outer_margin(Margin::symmetric(0, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let right_reserve = if confirming { 265.0 } else { 295.0 };
                                            let left_w =
                                                (ui.available_width() - right_reserve).max(110.0);
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(left_w, 22.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&sk.title)
                                                                .color(p.accent_primary)
                                                                .monospace()
                                                                .strong(),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(format!(
                                                        "{} ({})",
                                                        sk.title, sk.name
                                                    ));
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "({}) · ~{tok} tok",
                                                                sk.name
                                                            ))
                                                            .color(p.fg_dim)
                                                            .small(),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if confirming {
                                                        if ui.small_button("Cancel").clicked() {
                                                            state.confirm_delete_skill = None;
                                                        }
                                                        if ui
                                                            .small_button(
                                                                RichText::new("Confirm Delete")
                                                                    .color(p.status_error)
                                                                    .strong(),
                                                            )
                                                            .clicked()
                                                        {
                                                            if skill_lib.delete_skill(&sk.name) {
                                                                state.sync_dirty = true;
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Deleted skill '{}'",
                                                                        sk.name
                                                                    ),
                                                                    false,
                                                                ));
                                                            } else {
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Failed to delete skill '{}'",
                                                                        sk.name
                                                                    ),
                                                                    true,
                                                                ));
                                                            }
                                                            state.confirm_delete_skill = None;
                                                        }
                                                    } else {
                                                        if ui
                                                            .small_button(
                                                                RichText::new("Delete")
                                                                    .color(p.status_error),
                                                            )
                                                            .clicked()
                                                        {
                                                            state.confirm_delete_skill =
                                                                Some(sk.name.clone());
                                                        }
                                                        if ui.small_button("Edit").clicked() {
                                                            state.editing_original_name =
                                                                Some(sk.name.clone());
                                                            state.form_name = sk.name.clone();
                                                            state.form_title = sk.title.clone();
                                                            state.form_desc =
                                                                sk.description.clone();
                                                            state.form_triggers =
                                                                sk.trigger_conditions.join(", ");
                                                            state.form_tags = sk.tags.join(", ");
                                                            state.form_content =
                                                                sk.content.clone();
                                                            state.confirm_delete_skill = None;
                                                            state.status_msg = None;
                                                            state.tab = SkillModalTab::CreateEdit;
                                                        }
                                                        if ui
                                                            .button(
                                                                RichText::new(format!(
                                                                    "⚡ Inject to {} Project",
                                                                    state.inject_agent.short_badge()
                                                                ))
                                                                .color(p.status_working),
                                                            )
                                                            .clicked()
                                                        {
                                                            match skill_lib.inject_to_project(
                                                                active_cwd,
                                                                &sk.name,
                                                                state.inject_agent,
                                                            ) {
                                                                Ok(()) => {
                                                                    state.sync_dirty = true;
                                                                    state.status_msg = Some((
                                                                        format!(
                                                                            "Injected '{}' into {}",
                                                                            sk.name, active_cwd
                                                                        ),
                                                                        false,
                                                                    ));
                                                                }
                                                                Err(e) => {
                                                                    state.status_msg =
                                                                        Some((e, true));
                                                                }
                                                            }
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        if !sk.description.is_empty() {
                                            ui.label(
                                                RichText::new(&sk.description)
                                                    .color(p.fg_muted)
                                                    .small(),
                                            );
                                        }
                                    });
                            }
                        });
                }
                SkillModalTab::ProjectSync => {
                    if state.sync_dirty || state.sync_scanned_cwd != active_cwd {
                        state.sync_records = skill_lib.scan_project_skills(active_cwd);
                        state.sync_scanned_cwd = active_cwd.to_string();
                        state.sync_dirty = false;
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Project: {active_cwd}"))
                                .color(p.fg_secondary)
                                .monospace()
                                .small(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_sync_all =
                                !state.sync_records.is_empty() && !state.sync_targets.is_empty();
                            let sync_all_btn = egui::Button::new(
                                RichText::new("⚡ Sync All")
                                    .color(p.fg_on_accent)
                                    .monospace()
                                    .strong(),
                            )
                            .fill(p.accent_primary);
                            if ui.add_enabled(can_sync_all, sync_all_btn).clicked() {
                                let mut lib = skill_lib.clone();
                                let mut synced = 0usize;
                                let mut first_err: Option<String> = None;
                                for rec in &state.sync_records {
                                    if let Err(e) = lib.sync_skill_across_ecosystems(
                                        active_cwd,
                                        &rec.slug,
                                        &state.sync_targets,
                                    ) {
                                        if first_err.is_none() {
                                            first_err = Some(e);
                                        }
                                    } else {
                                        synced += 1;
                                    }
                                }
                                state.sync_dirty = true;
                                state.status_msg = match first_err {
                                    Some(e) => Some((
                                        format!("Synced {synced} skill(s); error: {e}"),
                                        true,
                                    )),
                                    None => Some((
                                        format!(
                                            "Synced {synced} skill(s) across {} ecosystems",
                                            state.sync_targets.len()
                                        ),
                                        false,
                                    )),
                                };
                            }
                            if ui.small_button("↻ Rescan").clicked() {
                                state.sync_dirty = true;
                            }
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Target Ecosystems:").color(p.fg_dim).small());
                        for ag in AgentType::ALL_AGENTS {
                            let mut checked = state.sync_targets.contains(&ag);
                            if ui.checkbox(&mut checked, ag.short_badge()).changed() {
                                if checked {
                                    if !state.sync_targets.contains(&ag) {
                                        state.sync_targets.push(ag);
                                    }
                                } else {
                                    state.sync_targets.retain(|x| *x != ag);
                                }
                            }
                        }
                        if ui.small_button("All").clicked() {
                            state.sync_targets = AgentType::ALL_AGENTS.to_vec();
                        }
                        if ui.small_button("None").clicked() {
                            state.sync_targets.clear();
                        }
                    });
                    ui.add_space(4.0);

                    let records = state.sync_records.clone();
                    let installed_map: HashMap<String, usize> = skill_lib
                        .list_installed()
                        .into_iter()
                        .map(|s| (s.name, estimate_skill_tokens(&s.content)))
                        .collect();

                    egui::ScrollArea::vertical()
                        .id_salt("skill_project_sync_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if records.is_empty() {
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new(
                                        "No skills discovered inside .agents/ .claude/ .opencode/ .hermes/ .codex/ .gemini/ .aider/ in this project yet.",
                                    )
                                    .color(p.fg_muted),
                                );
                            }
                            for rec in records {
                                let (badge_txt, badge_col) = if rec.vault_hash.is_none() {
                                    ("↓ Local Only", p.status_done)
                                } else if rec.in_sync {
                                    ("✓ Synced", p.status_working)
                                } else {
                                    ("⚠ Drifted", p.status_needs_you)
                                };
                                let tok_hint = installed_map
                                    .get(&rec.slug)
                                    .map(|t| format!("~{t} tok"))
                                    .unwrap_or_default();

                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(9))
                                    .outer_margin(Margin::symmetric(0, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(&rec.slug)
                                                    .color(p.accent_primary)
                                                    .monospace()
                                                    .strong(),
                                            );
                                            ui.label(
                                                RichText::new(badge_txt).color(badge_col).small(),
                                            );
                                            if !tok_hint.is_empty() {
                                                ui.label(
                                                    RichText::new(tok_hint)
                                                        .color(p.fg_dim)
                                                        .small(),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !state.sync_targets.is_empty(),
                                                            egui::Button::new("Sync →").small(),
                                                        )
                                                        .clicked()
                                                    {
                                                        let mut lib = skill_lib.clone();
                                                        match lib.sync_skill_across_ecosystems(
                                                            active_cwd,
                                                            &rec.slug,
                                                            &state.sync_targets,
                                                        ) {
                                                            Ok(()) => {
                                                                state.sync_dirty = true;
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Synced '{}' to selected ecosystems",
                                                                        rec.slug
                                                                    ),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                state.status_msg = Some((e, true));
                                                            }
                                                        }
                                                    }
                                                    if ui.small_button("Import to Vault").clicked()
                                                    {
                                                        match skill_lib
                                                            .import_project_skill_to_vault(
                                                                active_cwd,
                                                                &rec.slug,
                                                            ) {
                                                            Ok(sk) => {
                                                                state.sync_dirty = true;
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Imported '{}' into ~/.aqro/skills",
                                                                        sk.name
                                                                    ),
                                                                    false,
                                                                ));
                                                            }
                                                            Err(e) => {
                                                                state.status_msg = Some((e, true));
                                                            }
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(3.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let vault_pill = if rec.vault_hash.is_some() {
                                                ("Vault: ✓", p.status_working)
                                            } else {
                                                ("Vault: —", p.fg_dim)
                                            };
                                            ui.label(
                                                RichText::new(vault_pill.0)
                                                    .color(vault_pill.1)
                                                    .monospace()
                                                    .small(),
                                            );
                                            for (idx, (eco_root, eco_hash)) in
                                                rec.ecosystem_hashes.iter().enumerate()
                                            {
                                                let ag_badge = SKILL_ECOSYSTEMS
                                                    .get(idx)
                                                    .map(|(_, a)| a.short_badge())
                                                    .unwrap_or(eco_root);
                                                let (sym, col) = match (eco_hash, &rec.vault_hash) {
                                                    (None, _) => ("—", p.fg_dim),
                                                    (Some(eh), Some(vh)) if eh == vh => {
                                                        ("✓", p.status_working)
                                                    }
                                                    (Some(_), Some(_)) => {
                                                        ("≠", p.status_needs_you)
                                                    }
                                                    (Some(_), None) => ("●", p.status_done),
                                                };
                                                ui.label(
                                                    RichText::new(format!("{ag_badge}:{sym}"))
                                                        .color(col)
                                                        .monospace()
                                                        .small(),
                                                );
                                            }
                                        });
                                    });
                            }
                        });
                }
                SkillModalTab::ImportUrl => {
                    ui.label(
                        RichText::new(
                            "Paste a public HTTPS GitHub SKILL.md URL or raw Markdown endpoint:",
                        )
                        .color(p.fg_secondary),
                    );
                    let is_fetching = state.import_rx.is_some();
                    let url_resp = ui.add_enabled(
                        !is_fetching,
                        egui::TextEdit::singleline(&mut state.import_url)
                            .desired_width(f32::INFINITY)
                            .hint_text(
                                "https://github.com/org/repo/blob/main/skills/my-skill/SKILL.md",
                            ),
                    );
                    ui.add_space(6.0);
                    let enter_submit = url_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter));
                    let can_fetch = !is_fetching && !state.import_url.trim().is_empty();
                    let btn = egui::Button::new(
                        RichText::new(if is_fetching {
                            "⏳ Fetching & Validating HTTPS..."
                        } else {
                            "⬇ Fetch & Install Skill"
                        })
                        .color(p.fg_on_accent)
                        .monospace()
                        .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add_enabled(can_fetch, btn).clicked() || (enter_submit && can_fetch) {
                        let url_copy = state.import_url.clone();
                        let lib_copy = skill_lib.clone();
                        let ctx_copy = ctx.clone();
                        let (tx, rx) = mpsc::channel();
                        state.import_rx = Some(rx);
                        state.status_msg = None;
                        if let Err(e) = std::thread::Builder::new()
                            .name("aqro-skill-url-import".into())
                            .spawn(move || {
                                let res = lib_copy.import_from_url(&url_copy);
                                let _ = tx.send(res);
                                ctx_copy.request_repaint();
                            })
                        {
                            state.import_rx = None;
                            state.status_msg =
                                Some((format!("Failed to start import thread: {e}"), true));
                        }
                    }
                }
                SkillModalTab::CreateEdit => {
                    egui::ScrollArea::vertical()
                        .id_salt("skill_editor_scroll")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let heading = match state.editing_original_name {
                                    Some(ref orig) => format!("Editing skill '{orig}'"),
                                    None => "Create New Skill".to_string(),
                                };
                                ui.label(
                                    RichText::new(heading)
                                        .color(p.accent_primary)
                                        .monospace()
                                        .strong(),
                                );
                                let live_tok = estimate_skill_tokens(&state.form_content);
                                ui.label(
                                    RichText::new(format!("~{live_tok} tok"))
                                        .color(p.fg_dim)
                                        .small(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Clear / New").clicked() {
                                            clear_skill_form(state);
                                            state.status_msg = None;
                                        }
                                    },
                                );
                            });
                            let avail_w = ui.available_width();
                            ui.horizontal(|ui| {
                                ui.label("Slug Name *:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_name)
                                        .desired_width((avail_w * 0.28).clamp(110.0, 200.0))
                                        .hint_text("custom-rust-skill"),
                                );
                                ui.label("Title:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_title)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Custom Rust Skill"),
                                );
                            });
                            ui.add(
                                egui::TextEdit::singleline(&mut state.form_desc)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("Short description..."),
                            );
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_triggers)
                                        .desired_width((avail_w * 0.48).clamp(130.0, 340.0))
                                        .hint_text("Trigger phrases (comma-separated)..."),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_tags)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Tags (rust, security, api)..."),
                                );
                            });
                            ui.add(
                                egui::TextEdit::multiline(&mut state.form_content)
                                    .desired_rows(10)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(
                                        "# Skill Instructions\n\nWrite Markdown directives here...",
                                    ),
                            );
                            let slug_valid = !state.form_name.trim().is_empty()
                                && !is_reserved_windows_name(&sanitize_slug(&state.form_name));
                            if !state.form_name.trim().is_empty() && !slug_valid {
                                ui.label(
                                    RichText::new("⚠ Slug resolves to a reserved Windows name.")
                                        .color(p.status_error)
                                        .small(),
                                );
                            }
                            let save_btn = egui::Button::new(
                                RichText::new("💾 Save Skill to ~/.aqro/skills")
                                    .color(p.fg_on_accent)
                                    .strong(),
                            )
                            .fill(p.accent_primary);
                            if ui.add_enabled(slug_valid, save_btn).clicked() {
                                let trigs: Vec<String> = state
                                    .form_triggers
                                    .split(',')
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                let tags: Vec<String> = state
                                    .form_tags
                                    .split(',')
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect();
                                match skill_lib.save_skill(
                                    &state.form_name,
                                    &state.form_title,
                                    &state.form_desc,
                                    &trigs,
                                    &tags,
                                    &state.form_content,
                                ) {
                                    Ok(sk) => {
                                        if let Some(orig) = state.editing_original_name.take() {
                                            if orig != sk.name {
                                                let _ = skill_lib.delete_skill(&orig);
                                            }
                                        }
                                        clear_skill_form(state);
                                        state.sync_dirty = true;
                                        state.status_msg =
                                            Some((format!("Saved skill '{}'", sk.name), false));
                                        state.tab = SkillModalTab::Installed;
                                    }
                                    Err(e) => state.status_msg = Some((e, true)),
                                }
                            }
                        });
                }
            }
        });

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    if !open {
        state.confirm_delete_skill = None;
    }
    state.open = open;
}

// ── 4. Multi-Account Profile Isolation Modal (Alt+P) ──

pub struct ProfilesModalState {
    pub open: bool,
    pub tab: AgentType,
    pub creating: bool,
    pub editing_id: Option<String>,
    pub alias: String,
    pub name: String,
    pub env_lines: String,
    pub default_model: String,
    pub default_args: String,
    pub isolate_credentials: bool,
    pub secret_entries: Vec<(String, String, bool)>,
    pub original_secret_keys: Vec<String>,
    pub new_secret_key: String,
    pub new_secret_val: String,
    pub new_secret_reveal: bool,
    pub dry_run_profile_id: Option<String>,
    pub confirm_delete_id: Option<String>,
    pub error: Option<String>,
}

impl Default for ProfilesModalState {
    fn default() -> Self {
        Self {
            open: false,
            tab: AgentType::Agy,
            creating: false,
            editing_id: None,
            alias: String::new(),
            name: String::new(),
            env_lines: String::new(),
            default_model: String::new(),
            default_args: String::new(),
            isolate_credentials: true,
            secret_entries: Vec::new(),
            original_secret_keys: Vec::new(),
            new_secret_key: String::new(),
            new_secret_val: String::new(),
            new_secret_reveal: false,
            dry_run_profile_id: None,
            confirm_delete_id: None,
            error: None,
        }
    }
}

fn reset_profile_form(state: &mut ProfilesModalState) {
    state.editing_id = None;
    state.alias.clear();
    state.name.clear();
    state.env_lines.clear();
    state.default_model.clear();
    state.default_args.clear();
    state.isolate_credentials = true;
    state.secret_entries.clear();
    state.original_secret_keys.clear();
    state.new_secret_key.clear();
    state.new_secret_val.clear();
    state.new_secret_reveal = false;
    state.error = None;
}

fn quote_cli_arg_for_edit(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

pub fn render_profiles_modal(
    ctx: &Context,
    state: &mut ProfilesModalState,
    prof_mgr: &mut ProfileManager,
) -> Option<Profile> {
    if !state.open {
        return None;
    }
    let p = palette();
    let mut launch_profile: Option<Profile> = None;
    let mut open = state.open;
    let mut close_win = false;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(340.0);
    let max_h = (screen.height() - 56.0).max(260.0);

    egui::Window::new("👤 Multi-Account Profile Isolation")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .fixed_size([660.0_f32.min(max_w), 520.0_f32.min(max_h)])
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_max_width((660.0_f32.min(max_w) - 24.0).max(300.0));
            ui.horizontal(|ui| {
                let tabs_w = (ui.available_width() - 125.0).max(200.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(tabs_w, 0.0),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        for ag in AgentType::ALL_AGENTS {
                            if ui
                                .selectable_label(state.tab == ag, ag.short_badge())
                                .clicked()
                            {
                                state.tab = ag;
                                state.creating = false;
                                state.confirm_delete_id = None;
                                state.dry_run_profile_id = None;
                                reset_profile_form(state);
                            }
                        }
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(if state.creating {
                                "Cancel"
                            } else {
                                "+ New Profile"
                            })
                            .color(p.accent_primary),
                        )
                        .clicked()
                    {
                        if state.creating {
                            state.creating = false;
                            reset_profile_form(state);
                        } else {
                            reset_profile_form(state);
                            state.creating = true;
                        }
                        state.confirm_delete_id = None;
                    }
                });
            });
            ui.separator();

            let list = prof_mgr.list(Some(state.tab));
            egui::ScrollArea::vertical()
                .id_salt("profiles_list_scroll")
                .max_height((520.0_f32.min(max_h) - 96.0).max(160.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if state.creating {
                let is_editing = state.editing_id.is_some();
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, border_muted()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if is_editing {
                                    "Edit Profile & Vault Secrets"
                                } else {
                                    "New Isolated Profile"
                                })
                                .color(p.accent_primary)
                                .monospace()
                                .strong(),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let vault_lbl = if prof_mgr.uses_keyring() {
                                        "🔒 OS Credential Vault"
                                    } else {
                                        "🔒 Isolated Vault Store"
                                    };
                                    ui.label(RichText::new(vault_lbl).color(p.status_working).small());
                                },
                            );
                        });
                        if let Some(ref e) = state.error {
                            ui.colored_label(p.status_error, e);
                        }
                        let alias_valid = is_editing || is_valid_profile_alias(&state.alias);
                        ui.horizontal(|ui| {
                            ui.label("Alias *:");
                            ui.add_enabled(
                                !is_editing,
                                egui::TextEdit::singleline(&mut state.alias)
                                    .desired_width(135.0)
                                    .hint_text("work / personal"),
                            );
                            ui.label("Display Name:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.name)
                                    .desired_width((ui.available_width() - 4.0).max(120.0))
                                    .hint_text("Enterprise Account"),
                            );
                        });
                        if !is_editing && !state.alias.trim().is_empty() && !alias_valid {
                            ui.label(
                                RichText::new(
                                    "⚠ Alias must contain alphanumeric characters and not be a reserved Windows device name.",
                                )
                                .color(p.status_error)
                                .small(),
                            );
                        }

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("Default Model:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.default_model)
                                    .desired_width(135.0)
                                    .hint_text("claude-sonnet-4-5 / gpt-4o"),
                            );
                            ui.label("Default Args:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.default_args)
                                    .desired_width((ui.available_width() - 4.0).max(120.0))
                                    .hint_text("--verbose --max-turns 20"),
                            );
                        });
                        ui.checkbox(
                            &mut state.isolate_credentials,
                            "Isolate credentials (scrub inherited parent API keys on spawn)",
                        );

                        ui.add(
                            egui::TextEdit::multiline(&mut state.env_lines)
                                .desired_rows(2)
                                .desired_width((ui.available_width() - 4.0).max(200.0))
                                .hint_text("Scoped env vars (KEY=VALUE per line; PATH/COMSPEC blocked)..."),
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Encrypted Secrets (stored in OS vault, never in profiles.json)")
                                .color(p.fg_secondary)
                                .small()
                                .strong(),
                        );
                        let mut remove_idx: Option<usize> = None;
                        for (idx, (sk, sv, reveal)) in state.secret_entries.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{sk} ="))
                                        .color(p.accent_secondary)
                                        .monospace()
                                        .small(),
                                );
                                let val_w = (ui.available_width() - 120.0).max(100.0);
                                ui.add(
                                    egui::TextEdit::singleline(sv)
                                        .password(!*reveal)
                                        .desired_width(val_w)
                                        .hint_text("Enter secret value..."),
                                );
                                if ui
                                    .small_button(if *reveal { "Hide" } else { "👁 Show" })
                                    .clicked()
                                {
                                    *reveal = !*reveal;
                                }
                                if ui
                                    .small_button(RichText::new("✕").color(p.status_error))
                                    .on_hover_text("Remove secret")
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                        if let Some(ri) = remove_idx {
                            state.secret_entries.remove(ri);
                        }

                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.new_secret_key)
                                    .desired_width(130.0)
                                    .hint_text("ANTHROPIC_API_KEY"),
                            );
                            let sv_w = (ui.available_width() - 125.0).max(80.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut state.new_secret_val)
                                    .password(!state.new_secret_reveal)
                                    .desired_width(sv_w)
                                    .hint_text("Secret token / password..."),
                            );
                            if ui
                                .small_button(if state.new_secret_reveal {
                                    "Hide"
                                } else {
                                    "👁 Show"
                                })
                                .clicked()
                            {
                                state.new_secret_reveal = !state.new_secret_reveal;
                            }
                            let can_add_secret = !state.new_secret_key.trim().is_empty()
                                && !state.new_secret_val.is_empty();
                            if ui
                                .add_enabled(can_add_secret, egui::Button::new("+ Secret").small())
                                .clicked()
                            {
                                let key = state.new_secret_key.trim().to_string();
                                let val = std::mem::take(&mut state.new_secret_val);
                                if let Some(existing) = state
                                    .secret_entries
                                    .iter_mut()
                                    .find(|(ek, _, _)| ek.eq_ignore_ascii_case(&key))
                                {
                                    existing.0 = key;
                                    existing.1 = val;
                                } else {
                                    state.secret_entries.push((key, val, false));
                                }
                                state.new_secret_key.clear();
                                state.new_secret_reveal = false;
                            }
                        });

                        ui.add_space(4.0);
                        let save_btn = egui::Button::new(
                            RichText::new("Save Isolated Profile")
                                .color(p.fg_on_accent)
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add_enabled(alias_valid, save_btn).clicked() {
                            let mut env_map = HashMap::new();
                            let mut parse_err: Option<String> = None;
                            for (line_no, raw_line) in state.env_lines.lines().enumerate() {
                                let line = raw_line.trim();
                                if line.is_empty() || line.starts_with('#') {
                                    continue;
                                }
                                let Some((k, v)) = line.split_once('=') else {
                                    parse_err = Some(format!(
                                        "Env line {}: expected KEY=VALUE format (got '{}')",
                                        line_no + 1,
                                        line
                                    ));
                                    break;
                                };
                                let key = k.trim();
                                if key.is_empty() || key.chars().any(|c| c.is_whitespace()) {
                                    parse_err = Some(format!(
                                        "Env line {}: invalid variable name '{}'",
                                        line_no + 1,
                                        key
                                    ));
                                    break;
                                }
                                env_map.insert(key.to_string(), v.trim().to_string());
                            }

                            let parsed_default_args = if state.default_args.trim().is_empty() {
                                Ok(Vec::new())
                            } else {
                                tokenize_cli_args(&state.default_args).and_then(|args| {
                                    for a in &args {
                                        validate_cli_arg(a)?;
                                    }
                                    Ok(args)
                                })
                            };

                            if parse_err.is_none() {
                                if let Err(ref e) = parsed_default_args {
                                    parse_err = Some(e.clone());
                                }
                            }

                            if let Some(err) = parse_err {
                                state.error = Some(err);
                            } else {
                                let default_args_vec = parsed_default_args.unwrap_or_default();
                                let default_model_opt = {
                                    let m = state.default_model.trim();
                                    if m.is_empty() {
                                        None
                                    } else {
                                        Some(m.to_string())
                                    }
                                };

                                let mut secret_updates: HashMap<String, String> = HashMap::new();
                                for (sk, sv, _) in &state.secret_entries {
                                    if !sk.trim().is_empty() {
                                        secret_updates.insert(sk.trim().to_string(), sv.clone());
                                    }
                                }
                                if !state.new_secret_key.trim().is_empty()
                                    && !state.new_secret_val.is_empty()
                                {
                                    secret_updates.insert(
                                        state.new_secret_key.trim().to_string(),
                                        state.new_secret_val.clone(),
                                    );
                                }
                                for orig_k in &state.original_secret_keys {
                                    if !secret_updates
                                        .keys()
                                        .any(|nk| nk.eq_ignore_ascii_case(orig_k))
                                    {
                                        secret_updates.insert(orig_k.clone(), String::new());
                                    }
                                }

                                let res = if let Some(ref edit_id) = state.editing_id {
                                    prof_mgr.update(
                                        edit_id,
                                        &state.name,
                                        env_map,
                                        secret_updates,
                                        default_model_opt,
                                        default_args_vec,
                                        state.isolate_credentials,
                                    )
                                } else {
                                    let needs_update = !secret_updates.is_empty()
                                        || default_model_opt.is_some()
                                        || !default_args_vec.is_empty()
                                        || !state.isolate_credentials;
                                    match prof_mgr.create(
                                        state.tab,
                                        &state.alias,
                                        &state.name,
                                        "",
                                        env_map.clone(),
                                    ) {
                                        Ok(created) if needs_update => {
                                            match prof_mgr.update(
                                                &created.id,
                                                &created.name,
                                                created.env,
                                                secret_updates,
                                                default_model_opt,
                                                default_args_vec,
                                                state.isolate_credentials,
                                            ) {
                                                Ok(up) => Ok(up),
                                                Err(e) => {
                                                    prof_mgr.delete(&created.id);
                                                    Err(e)
                                                }
                                            }
                                        }
                                        other => other,
                                    }
                                };

                                match res {
                                    Ok(_) => {
                                        reset_profile_form(state);
                                        state.creating = false;
                                    }
                                    Err(e) => state.error = Some(e),
                                }
                            }
                        }
                    });
                ui.add_space(6.0);
                    }

                    if list.is_empty() {
                        ui.label(
                            RichText::new("No isolated profiles for this agent yet.")
                                .color(p.fg_muted),
                        );
                    }
                    for pr in list {
                        let confirming =
                            state.confirm_delete_id.as_deref() == Some(pr.id.as_str());
                        let showing_dry_run =
                            state.dry_run_profile_id.as_deref() == Some(pr.id.as_str());
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0, border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .outer_margin(Margin::symmetric(0, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let right_reserve = if confirming { 185.0 } else { 305.0 };
                                    let left_w = (ui.available_width() - right_reserve).max(110.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(left_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&pr.alias)
                                                            .color(p.accent_primary)
                                                            .monospace()
                                                            .strong(),
                                                    )
                                                    .truncate(),
                                                );
                                                if pr.is_default {
                                                    ui.colored_label(
                                                        p.status_working,
                                                        "★ Default",
                                                    );
                                                }
                                                if let Some(ref model) = pr.default_model {
                                                    ui.label(
                                                        RichText::new(format!("[{model}]"))
                                                            .color(p.accent_secondary)
                                                            .small(),
                                                    );
                                                }
                                                if !pr.secret_keys.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "🔒 {}",
                                                            pr.secret_keys.len()
                                                        ))
                                                        .color(p.status_done)
                                                        .small(),
                                                    );
                                                }
                                            });
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&pr.name)
                                                        .color(p.fg_muted)
                                                        .small(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&pr.name);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&pr.storage_path)
                                                        .color(p.fg_dim)
                                                        .small(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&pr.storage_path);
                                        },
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if confirming {
                                                if ui.small_button("Cancel").clicked() {
                                                    state.confirm_delete_id = None;
                                                }
                                                if ui
                                                    .small_button(
                                                        RichText::new("Confirm Delete")
                                                            .color(p.status_error)
                                                            .strong(),
                                                    )
                                                    .clicked()
                                                {
                                                    prof_mgr.delete(&pr.id);
                                                    state.confirm_delete_id = None;
                                                    if state.editing_id.as_deref()
                                                        == Some(pr.id.as_str())
                                                    {
                                                        state.creating = false;
                                                        reset_profile_form(state);
                                                    }
                                                }
                                            } else {
                                                if ui
                                                    .small_button(
                                                        RichText::new("🗑").color(p.status_error),
                                                    )
                                                    .on_hover_text("Delete profile")
                                                    .clicked()
                                                {
                                                    state.confirm_delete_id = Some(pr.id.clone());
                                                }
                                                if ui
                                                    .button(
                                                        RichText::new("▶ Launch")
                                                            .color(p.accent_secondary)
                                                            .monospace(),
                                                    )
                                                    .on_hover_text(
                                                        "Open isolated terminal pane using this profile",
                                                    )
                                                    .clicked()
                                                {
                                                    launch_profile = Some(pr.clone());
                                                    close_win = true;
                                                }
                                                if ui.small_button("Edit").clicked() {
                                                    reset_profile_form(state);
                                                    state.creating = true;
                                                    state.editing_id = Some(pr.id.clone());
                                                    state.alias = pr.alias.clone();
                                                    state.name = pr.name.clone();
                                                    let mut env_pairs: Vec<(&String, &String)> =
                                                        pr.env.iter().collect();
                                                    env_pairs.sort_by(|a, b| a.0.cmp(b.0));
                                                    state.env_lines = env_pairs
                                                        .into_iter()
                                                        .map(|(k, v)| format!("{k}={v}"))
                                                        .collect::<Vec<_>>()
                                                        .join("\n");
                                                    state.default_model = pr
                                                        .default_model
                                                        .clone()
                                                        .unwrap_or_default();
                                                    state.default_args = pr
                                                        .default_args
                                                        .iter()
                                                        .map(|a| quote_cli_arg_for_edit(a))
                                                        .collect::<Vec<_>>()
                                                        .join(" ");
                                                    state.isolate_credentials =
                                                        pr.isolate_credentials;
                                                    state.original_secret_keys =
                                                        pr.secret_keys.clone();
                                                    state.secret_entries = pr
                                                        .secret_keys
                                                        .iter()
                                                        .map(|k| {
                                                            let v = prof_mgr
                                                                .get_secret(&pr.id, k)
                                                                .unwrap_or_default();
                                                            (k.clone(), v, false)
                                                        })
                                                        .collect();
                                                }
                                                if ui
                                                    .small_button("Env")
                                                    .on_hover_text(
                                                        "Inspect redacted resolved environment",
                                                    )
                                                    .clicked()
                                                {
                                                    state.dry_run_profile_id = if showing_dry_run {
                                                        None
                                                    } else {
                                                        Some(pr.id.clone())
                                                    };
                                                }
                                                if !pr.is_default
                                                    && ui.small_button("Set Default").clicked()
                                                {
                                                    prof_mgr.set_default(&pr.id);
                                                }
                                            }
                                        },
                                    );
                                });
                                if showing_dry_run {
                                    ui.add_space(4.0);
                                    ui.separator();
                                    let env_rows =
                                        prof_mgr.inspect_resolved_env_redacted(Some(&pr.id));
                                    egui::ScrollArea::vertical()
                                        .id_salt(("prof_dry_run", &pr.id))
                                        .max_height(110.0)
                                        .show(ui, |ui| {
                                            for (k, val, is_sec) in env_rows.iter().filter(|(k, _, is_sec)| {
                                                *is_sec
                                                    || k.starts_with("AQRO_")
                                                    || k.ends_with("_HOME")
                                                    || k == "CLAUDE_CONFIG_DIR"
                                                    || k == "HOME"
                                                    || pr.env.contains_key(k)
                                            }) {
                                                let col = if *is_sec {
                                                    p.status_needs_you
                                                } else {
                                                    p.fg_muted
                                                };
                                                let disp = if *is_sec {
                                                    mask_secret(val)
                                                } else {
                                                    val.clone()
                                                };
                                                ui.label(
                                                    RichText::new(format!("{k}={disp}"))
                                                        .color(col)
                                                        .monospace()
                                                        .small(),
                                                );
                                            }
                                        });
                                }
                            });
                    }
                });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    if !open {
        state.confirm_delete_id = None;
        state.dry_run_profile_id = None;
        state.secret_entries.clear();
        state.original_secret_keys.clear();
        state.new_secret_val.clear();
    }
    state.open = open;
    launch_profile
}

// ── 5. Multi-Cast Broadcast Modal (Ctrl+Shift+B) ──

pub struct BroadcastState {
    pub open: bool,
    pub selected_pane_ids: Vec<String>,
    pub command: String,
    pub append_enter: bool,
    pub confirm_high_risk: bool,
}

impl Default for BroadcastState {
    fn default() -> Self {
        Self {
            open: false,
            selected_pane_ids: Vec::new(),
            command: String::new(),
            append_enter: true,
            confirm_high_risk: false,
        }
    }
}

pub fn render_broadcast_modal(
    ctx: &Context,
    state: &mut BroadcastState,
    panes: &HashMap<String, PaneState>,
) -> Option<(Vec<String>, String, bool)> {
    if !state.open {
        return None;
    }
    state.selected_pane_ids.retain(|id| panes.contains_key(id));

    let p = palette();
    let mut result = None;
    let mut open = state.open;
    let mut close_win = false;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(340.0);
    let max_h = (screen.height() - 32.0).max(240.0);

    egui::Window::new("📡 Multi-Cast Broadcast Input")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(480.0_f32.min(max_w))
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Target Panes ({}/{})",
                        state.selected_pane_ids.len(),
                        panes.len()
                    ))
                    .color(p.fg_secondary)
                    .monospace(),
                );
                if ui.small_button("All").clicked() {
                    state.selected_pane_ids = panes.keys().cloned().collect();
                }
                if ui.small_button("None").clicked() {
                    state.selected_pane_ids.clear();
                }
            });

            egui::Frame::new()
                .fill(p.bg_base)
                .inner_margin(Margin::same(8))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("broadcast_panes_scroll")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            if panes.is_empty() {
                                ui.label(
                                    RichText::new("No active panes in this workspace.")
                                        .color(p.fg_muted),
                                );
                            }
                            let mut sorted_panes: Vec<_> = panes.values().collect();
                            sorted_panes.sort_by(|a, b| a.id.cmp(&b.id));
                            for pn in sorted_panes {
                                let mut checked = state.selected_pane_ids.contains(&pn.id);
                                ui.horizontal(|ui| {
                                    if ui.checkbox(&mut checked, pn.agent.short_badge()).changed() {
                                        if checked {
                                            if !state.selected_pane_ids.contains(&pn.id) {
                                                state.selected_pane_ids.push(pn.id.clone());
                                            }
                                        } else {
                                            state.selected_pane_ids.retain(|x| x != &pn.id);
                                        }
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("— {}", pn.cwd))
                                                .color(p.fg_muted)
                                                .small(),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&pn.cwd);
                                });
                            }
                        });
                });

            ui.horizontal_wrapped(|ui| {
                for preset in ["git status", "git diff", "cargo check", "npm test", "clear"] {
                    if ui.small_button(preset).clicked() {
                        state.command = preset.to_string();
                        state.confirm_high_risk = false;
                    }
                }
            });

            let cmd_resp = ui.add(
                egui::TextEdit::singleline(&mut state.command)
                    .desired_width(f32::INFINITY)
                    .hint_text("Command or prompt to send simultaneously..."),
            );
            if cmd_resp.changed() {
                state.confirm_high_risk = false;
            }
            let enter_submit = cmd_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.checkbox(&mut state.append_enter, "Execute immediately (Submit Enter)");

            let verdict = evaluate_command_risk(&state.command, ExecutionPolicy::Guarded);
            if verdict.level >= RiskLevel::High {
                let alert_col = if verdict.level == RiskLevel::Critical {
                    p.status_error
                } else {
                    p.status_needs_you
                };
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.2, alert_col))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        let header = if verdict.level == RiskLevel::Critical {
                            "⛔ CRITICAL RISK — Broadcast Blocked"
                        } else {
                            "⚠ HIGH RISK COMMAND DETECTED"
                        };
                        ui.label(RichText::new(header).color(alert_col).monospace().strong());
                        ui.label(RichText::new(&verdict.reason).color(p.fg_secondary).small());
                        if verdict.level == RiskLevel::High {
                            ui.checkbox(
                                &mut state.confirm_high_risk,
                                format!(
                                    "Confirm broadcasting high-risk command to {} pane(s)",
                                    state.selected_pane_ids.len()
                                ),
                            );
                        }
                    });
            }

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let policy_ok = match verdict.level {
                        RiskLevel::Critical => false,
                        RiskLevel::High => state.confirm_high_risk,
                        _ => true,
                    };
                    let can_send = !state.command.trim().is_empty()
                        && !state.selected_pane_ids.is_empty()
                        && policy_ok;
                    let btn = egui::Button::new(
                        RichText::new("➤ Broadcast Now")
                            .color(p.fg_on_accent)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add_enabled(can_send, btn).clicked() || (enter_submit && can_send) {
                        result = Some((
                            state.selected_pane_ids.clone(),
                            state.command.clone(),
                            state.append_enter,
                        ));
                        state.command.clear();
                        state.confirm_high_risk = false;
                        close_win = true;
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    if !open {
        state.confirm_high_risk = false;
    }
    state.open = open;
    result
}

// ── 6. Omni-Spotlight (Ctrl+K / F1) ──

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    QuickAgent(AgentType),
    SwitchMode(crate::types::WorkspaceMode),
    LaunchSquad(crate::types::SquadPreset),
    JumpToUrgent,
    CycleTheme,
    OpenLauncher,
    NewProjectWizard,
    OpenFolder,
    ToggleSidebar,
    SplitRight,
    SplitDown,
    ClosePane,
    ToggleMaximize,
    ToggleFloat,
    EqualizeSplits,
    RotateLayout,
    NewWorkspace,
    ToggleGit,
    ToggleScratchpad,
    ToggleSkills,
    ToggleProfiles,
    OpenBroadcast,
    OpenAuditLog,
    OpenShortcuts,
    OpenSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpotlightScope {
    #[default]
    All,
    Commands,
    Panes,
    Tasks,
    Worktrees,
    Spaces,
}

impl SpotlightScope {
    pub const ALL: [SpotlightScope; 6] = [
        SpotlightScope::All,
        SpotlightScope::Commands,
        SpotlightScope::Panes,
        SpotlightScope::Tasks,
        SpotlightScope::Worktrees,
        SpotlightScope::Spaces,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SpotlightScope::All => "All",
            SpotlightScope::Commands => "Commands",
            SpotlightScope::Panes => "Panes",
            SpotlightScope::Tasks => "Tasks",
            SpotlightScope::Worktrees => "Worktrees",
            SpotlightScope::Spaces => "Spaces",
        }
    }

    pub fn next(&self) -> Self {
        match self {
            SpotlightScope::All => SpotlightScope::Commands,
            SpotlightScope::Commands => SpotlightScope::Panes,
            SpotlightScope::Panes => SpotlightScope::Tasks,
            SpotlightScope::Tasks => SpotlightScope::Worktrees,
            SpotlightScope::Worktrees => SpotlightScope::Spaces,
            SpotlightScope::Spaces => SpotlightScope::All,
        }
    }

    pub fn prev(&self) -> Self {
        match self {
            SpotlightScope::All => SpotlightScope::Spaces,
            SpotlightScope::Commands => SpotlightScope::All,
            SpotlightScope::Panes => SpotlightScope::Commands,
            SpotlightScope::Tasks => SpotlightScope::Panes,
            SpotlightScope::Worktrees => SpotlightScope::Tasks,
            SpotlightScope::Spaces => SpotlightScope::Worktrees,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SpotlightAction {
    Command(PaletteCommand),
    JumpPane { ws_id: String, pane_id: String },
    SwitchWorktree { path: String, branch: String },
    OpenTask { task_id: String },
    SelectProject(Project),
}

impl SpotlightAction {
    pub fn frecency_key(&self) -> String {
        match self {
            SpotlightAction::Command(cmd) => format!("cmd:{cmd:?}"),
            SpotlightAction::JumpPane { ws_id, pane_id } => format!("pane:{ws_id}:{pane_id}"),
            SpotlightAction::SwitchWorktree { path, .. } => format!("wt:{path}"),
            SpotlightAction::OpenTask { task_id } => format!("task:{task_id}"),
            SpotlightAction::SelectProject(pr) => format!("proj:{}", pr.id),
        }
    }
}

#[derive(Default)]
pub struct SpotlightContext<'a> {
    pub workspaces: &'a [Workspace],
    pub projects: &'a [Project],
    pub tasks: &'a [AgentTask],
    pub worktrees: &'a [GitWorktreeInfo],
    pub frecency: Option<&'a HashMap<String, FrecencyRecord>>,
    pub urgent_pane_ids: Vec<String>,
}

pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
    pub scope: SpotlightScope,
    pub scroll_to_selection: bool,
    matcher: Matcher,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            selected_idx: 0,
            request_focus: false,
            scope: SpotlightScope::All,
            scroll_to_selection: false,
            matcher: Matcher::new(NucleoConfig::DEFAULT),
        }
    }
}

struct SpotlightEntry {
    scope: SpotlightScope,
    title: String,
    subtitle: String,
    badge: String,
    shortcut: &'static str,
    urgent: bool,
    action: SpotlightAction,
}

fn spotlight_frecency_bonus(
    frecency: Option<&HashMap<String, FrecencyRecord>>,
    key: &str,
) -> i32 {
    let Some(map) = frecency else {
        return 0;
    };
    let Some(rec) = map.get(key) else {
        return 0;
    };
    if rec.count == 0 {
        return 0;
    }
    let age_secs = ((chrono::Utc::now().timestamp_millis() - rec.last_used_ms).max(0)) / 1000;
    let recency_weight = if age_secs <= 3_600 {
        4.0
    } else if age_secs <= 86_400 {
        2.5
    } else if age_secs <= 604_800 {
        1.5
    } else if age_secs <= 2_592_000 {
        1.0
    } else {
        0.6
    };
    let freq_term = 1.0 + (rec.count.min(500) as f64).ln_1p();
    ((12.0 * freq_term * recency_weight).round() as i32).clamp(1, 250)
}

fn build_highlighted_title_job(
    title: &str,
    matched_indices: &[u32],
    base_col: egui::Color32,
    hl_col: egui::Color32,
    font_id: FontId,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    if matched_indices.is_empty() {
        job.append(
            title,
            0.0,
            TextFormat {
                font_id,
                color: base_col,
                ..Default::default()
            },
        );
        return job;
    }

    let mut run_start = 0usize;
    let mut run_hl: Option<bool> = None;

    for (char_idx, (byte_idx, _)) in title.char_indices().enumerate() {
        let is_hl = matched_indices.binary_search(&(char_idx as u32)).is_ok();
        match run_hl {
            Some(prev) if prev == is_hl => {}
            Some(prev) => {
                job.append(
                    &title[run_start..byte_idx],
                    0.0,
                    TextFormat {
                        font_id: font_id.clone(),
                        color: if prev { hl_col } else { base_col },
                        ..Default::default()
                    },
                );
                run_start = byte_idx;
                run_hl = Some(is_hl);
            }
            None => {
                run_hl = Some(is_hl);
            }
        }
    }
    if let Some(last_hl) = run_hl {
        job.append(
            &title[run_start..],
            0.0,
            TextFormat {
                font_id,
                color: if last_hl { hl_col } else { base_col },
                ..Default::default()
            },
        );
    }
    job
}

#[allow(dead_code)]
pub fn render_command_palette(ctx: &Context, state: &mut PaletteState) -> Option<PaletteCommand> {
    match render_omni_spotlight(ctx, state, &SpotlightContext::default()) {
        Some(SpotlightAction::Command(cmd)) => Some(cmd),
        _ => None,
    }
}

pub fn render_omni_spotlight(
    ctx: &Context,
    state: &mut PaletteState,
    spotlight_ctx: &SpotlightContext<'_>,
) -> Option<SpotlightAction> {
    if !state.open {
        return None;
    }
    let p = palette();

    let static_cmds: &[(&str, &str, PaletteCommand)] = &[
        (
            "Jump to Next Blocked Agent (Needs You)",
            "Alt+U",
            PaletteCommand::JumpToUrgent,
        ),
        (
            "Switch to Code Tiling Mode",
            "Ctrl+1",
            PaletteCommand::SwitchMode(crate::types::WorkspaceMode::Code),
        ),
        (
            "Switch to Mission Control Kanban Board",
            "Ctrl+2",
            PaletteCommand::SwitchMode(crate::types::WorkspaceMode::Board),
        ),
        (
            "Switch to Structured Thread & Composer Mode",
            "Ctrl+3",
            PaletteCommand::SwitchMode(crate::types::WorkspaceMode::Thread),
        ),
        (
            "Launch Pair Squad (AGY + Claude)",
            "",
            PaletteCommand::LaunchSquad(crate::types::SquadPreset::PairAgyClaude),
        ),
        (
            "Launch Full-Stack Triad (AGY + Claude + OpenCode)",
            "",
            PaletteCommand::LaunchSquad(crate::types::SquadPreset::TriadFullStack),
        ),
        (
            "Launch 4× Parallel Swarm Grid",
            "",
            PaletteCommand::LaunchSquad(crate::types::SquadPreset::QuadSwarm),
        ),
        (
            "Cycle Studio Theme (Reserve / Graphite / Midnight / Daylight / High Contrast)",
            "Alt+T",
            PaletteCommand::CycleTheme,
        ),
        (
            "Spawn Antigravity CLI Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Agy),
        ),
        (
            "Spawn Claude Code Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Claude),
        ),
        (
            "Spawn OpenCode Session",
            "",
            PaletteCommand::QuickAgent(AgentType::OpenCode),
        ),
        (
            "Spawn Hermes Agent Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Hermes),
        ),
        (
            "Spawn Codex CLI Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Codex),
        ),
        (
            "Spawn Gemini CLI Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Gemini),
        ),
        (
            "Spawn Aider Pair Session",
            "",
            PaletteCommand::QuickAgent(AgentType::Aider),
        ),
        (
            "Spawn Native System Shell",
            "",
            PaletteCommand::QuickAgent(AgentType::Custom),
        ),
        (
            "Open Advanced Session Launcher...",
            "Alt+N",
            PaletteCommand::OpenLauncher,
        ),
        (
            "New Project Wizard...",
            "Alt+O",
            PaletteCommand::NewProjectWizard,
        ),
        (
            "Open Existing Project Folder...",
            "Ctrl+O",
            PaletteCommand::OpenFolder,
        ),
        (
            "Toggle Left Fleet & Spaces Sidebar",
            "Ctrl+B",
            PaletteCommand::ToggleSidebar,
        ),
        (
            "Split Active Pane Right",
            "Alt+Shift+H",
            PaletteCommand::SplitRight,
        ),
        (
            "Split Active Pane Down",
            "Alt+Shift+V",
            PaletteCommand::SplitDown,
        ),
        (
            "Close Active Terminal Pane",
            "Alt+W",
            PaletteCommand::ClosePane,
        ),
        (
            "Maximize / Restore Active Pane",
            "Alt+M",
            PaletteCommand::ToggleMaximize,
        ),
        (
            "Toggle Floating Detached Mode",
            "Alt+F",
            PaletteCommand::ToggleFloat,
        ),
        (
            "Equalize All Pane Splits",
            "Alt+E",
            PaletteCommand::EqualizeSplits,
        ),
        (
            "Rotate Split Directions",
            "Alt+R",
            PaletteCommand::RotateLayout,
        ),
        ("Create New Workspace Tab", "", PaletteCommand::NewWorkspace),
        (
            "Toggle Git Source Control Drawer",
            "Alt+G",
            PaletteCommand::ToggleGit,
        ),
        (
            "Toggle Shared Scratchpad & Prompt Vault",
            "Alt+C",
            PaletteCommand::ToggleScratchpad,
        ),
        (
            "Open Skill Library & Marketplace",
            "Alt+S",
            PaletteCommand::ToggleSkills,
        ),
        (
            "Open Multi-Account Profiles",
            "Alt+P",
            PaletteCommand::ToggleProfiles,
        ),
        (
            "Multi-Cast Broadcast Input...",
            "Ctrl+Shift+B",
            PaletteCommand::OpenBroadcast,
        ),
        (
            "Open Security & Execution Audit Log",
            "Alt+A",
            PaletteCommand::OpenAuditLog,
        ),
        (
            "View Keyboard Shortcuts Reference",
            "Ctrl+/",
            PaletteCommand::OpenShortcuts,
        ),
        (
            "Open Studio Settings (Startup Resume)",
            "",
            PaletteCommand::OpenSettings,
        ),
    ];

    let mut all_entries: Vec<SpotlightEntry> = Vec::with_capacity(
        static_cmds.len()
            + spotlight_ctx.workspaces.len() * 2
            + spotlight_ctx.tasks.len()
            + spotlight_ctx.worktrees.len()
            + spotlight_ctx.projects.len(),
    );

    for (title, shortcut, cmd) in static_cmds {
        all_entries.push(SpotlightEntry {
            scope: SpotlightScope::Commands,
            title: (*title).to_string(),
            subtitle: String::new(),
            badge: "CMD".to_string(),
            shortcut,
            urgent: false,
            action: SpotlightAction::Command(*cmd),
        });
    }

    let urgent_set: HashSet<&str> = spotlight_ctx
        .urgent_pane_ids
        .iter()
        .map(|s| s.as_str())
        .collect();
    for ws in spotlight_ctx.workspaces {
        let mut panes: Vec<&PaneState> = ws.panes.values().collect();
        panes.sort_by(|a, b| a.id.cmp(&b.id));
        for pn in panes {
            let urgent = urgent_set.contains(pn.id.as_str());
            let label = crate::crew::identity::pane_display_with_handle(pn);
            let wt_part = pn
                .worktree_branch
                .as_deref()
                .map(|b| format!(" [{b}]"))
                .unwrap_or_default();
            all_entries.push(SpotlightEntry {
                scope: SpotlightScope::Panes,
                title: format!("Pane: {label}{wt_part} — {}", ws.name),
                subtitle: pn.cwd.clone(),
                badge: if urgent {
                    "NEEDS YOU".to_string()
                } else {
                    pn.agent.short_badge().to_string()
                },
                shortcut: "",
                urgent,
                action: SpotlightAction::JumpPane {
                    ws_id: ws.id.clone(),
                    pane_id: pn.id.clone(),
                },
            });
        }
    }

    for task in spotlight_ctx.tasks {
        all_entries.push(SpotlightEntry {
            scope: SpotlightScope::Tasks,
            title: format!("Task: {}", task.title),
            subtitle: format!("{} · {}", task.status.title(), task.agent.short_badge()),
            badge: "TASK".to_string(),
            shortcut: "",
            urgent: false,
            action: SpotlightAction::OpenTask {
                task_id: task.id.clone(),
            },
        });
    }

    for wt in spotlight_ctx.worktrees {
        let br = if wt.branch.is_empty() {
            "(detached)".to_string()
        } else {
            wt.branch.clone()
        };
        all_entries.push(SpotlightEntry {
            scope: SpotlightScope::Worktrees,
            title: format!("Worktree: {br}"),
            subtitle: wt.path.clone(),
            badge: if wt.is_main { "MAIN" } else { "WT" }.to_string(),
            shortcut: "",
            urgent: false,
            action: SpotlightAction::SwitchWorktree {
                path: wt.path.clone(),
                branch: br,
            },
        });
    }

    for proj in spotlight_ctx.projects {
        all_entries.push(SpotlightEntry {
            scope: SpotlightScope::Spaces,
            title: format!("Space: {}", proj.name),
            subtitle: proj.path.clone(),
            badge: proj.default_agent.short_badge().to_string(),
            shortcut: "",
            urgent: false,
            action: SpotlightAction::SelectProject(proj.clone()),
        });
    }

    let mut chosen: Option<SpotlightAction> = None;
    let mut open = state.open;
    let mut close_win = false;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(360.0);
    let scroll_h = (screen.height() - 215.0).clamp(140.0, 320.0);

    egui::Window::new("Omni-Spotlight")
        .id(egui::Id::new("aqro_omni_spotlight_win"))
        .title_bar(false)
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(580.0_f32.min(max_w))
        .max_width(max_w)
        .anchor(Align2::CENTER_TOP, [0.0, 66.0])
        .show(ctx, |ui| {
            // Header with vector Search icon + scope filter tabs
            ui.horizontal(|ui| {
                ui_icon(ui, Icon::Search, 15.0, p.accent_primary);
                ui.label(
                    RichText::new("Omni-Spotlight")
                        .color(p.fg_primary)
                        .monospace()
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").clicked() {
                        close_win = true;
                    }
                    ui.label(
                        RichText::new("Tab: Scope · > Cmd · @ Pane · # Task · & WT/Space")
                            .color(p.fg_dim)
                            .small(),
                    );
                });
            });

            if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
                state.scope = state.scope.prev();
                state.selected_idx = 0;
                state.scroll_to_selection = true;
            } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
                state.scope = state.scope.next();
                state.selected_idx = 0;
                state.scroll_to_selection = true;
            }

            ui.horizontal_wrapped(|ui| {
                for sc in SpotlightScope::ALL {
                    if ui
                        .selectable_label(state.scope == sc, sc.label())
                        .clicked()
                    {
                        state.scope = sc;
                        state.selected_idx = 0;
                        state.scroll_to_selection = true;
                    }
                }
            });

            ui.add_space(2.0);
            if state.request_focus {
                state.selected_idx = 0;
                state.scroll_to_selection = true;
            }
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .desired_width(f32::INFINITY)
                    .return_key(None)
                    .hint_text("Fuzzy search commands, panes, tasks, worktrees, or spaces..."),
            );
            if state.request_focus {
                resp.request_focus();
                state.request_focus = false;
            }
            if resp.changed() {
                state.selected_idx = 0;
                state.scroll_to_selection = true;
            }

            // Determine effective scope & query (supports Raycast-style prefix shortcuts in All mode)
            let raw_q = state.query.trim();
            let (effective_scope, clean_q) = if state.scope == SpotlightScope::All {
                if let Some(rest) = raw_q.strip_prefix('>') {
                    (Some(SpotlightScope::Commands), rest.trim())
                } else if let Some(rest) = raw_q.strip_prefix('@') {
                    (Some(SpotlightScope::Panes), rest.trim())
                } else if let Some(rest) = raw_q.strip_prefix('#') {
                    (Some(SpotlightScope::Tasks), rest.trim())
                } else if let Some(rest) = raw_q.strip_prefix('&') {
                    (None, rest.trim())
                } else {
                    (Some(SpotlightScope::All), raw_q)
                }
            } else {
                (Some(state.scope), raw_q)
            };

            let pattern = if clean_q.is_empty() {
                None
            } else {
                Some(Pattern::new(
                    clean_q,
                    CaseMatching::Ignore,
                    Normalization::Smart,
                    AtomKind::Fuzzy,
                ))
            };

            struct ScoredItem {
                entry_idx: usize,
                score: i32,
                matched_indices: Vec<u32>,
            }

            let mut utf_buf = Vec::new();
            let mut idx_scratch = Vec::new();
            let mut scored: Vec<ScoredItem> = Vec::new();

            for (entry_idx, entry) in all_entries.iter().enumerate() {
                let in_scope = match effective_scope {
                    None => matches!(
                        entry.scope,
                        SpotlightScope::Worktrees | SpotlightScope::Spaces
                    ),
                    Some(SpotlightScope::All) => true,
                    Some(sc) => entry.scope == sc,
                };
                if !in_scope {
                    continue;
                }

                let frec = spotlight_frecency_bonus(
                    spotlight_ctx.frecency,
                    &entry.action.frecency_key(),
                );
                let urgent_bonus = if entry.urgent { 10_000 } else { 0 };

                if let Some(ref pat) = pattern {
                    idx_scratch.clear();
                    let title_score = pat.indices(
                        Utf32Str::new(&entry.title, &mut utf_buf),
                        &mut state.matcher,
                        &mut idx_scratch,
                    );
                    if let Some(ts) = title_score {
                        idx_scratch.sort_unstable();
                        idx_scratch.dedup();
                        let total = (ts as i32) * 10 + frec + (if entry.urgent { 500 } else { 0 });
                        scored.push(ScoredItem {
                            entry_idx,
                            score: total,
                            matched_indices: idx_scratch.clone(),
                        });
                    } else if !entry.subtitle.is_empty() {
                        let sub_score = pat.score(
                            Utf32Str::new(&entry.subtitle, &mut utf_buf),
                            &mut state.matcher,
                        );
                        if let Some(ss) = sub_score {
                            let total = (ss as i32) * 5 + frec;
                            scored.push(ScoredItem {
                                entry_idx,
                                score: total,
                                matched_indices: Vec::new(),
                            });
                        }
                    }
                } else {
                    let base = match entry.scope {
                        SpotlightScope::Panes => 300,
                        SpotlightScope::Commands => 200,
                        SpotlightScope::Tasks => 150,
                        SpotlightScope::Worktrees => 120,
                        SpotlightScope::Spaces => 100,
                        SpotlightScope::All => 0,
                    };
                    scored.push(ScoredItem {
                        entry_idx,
                        score: urgent_bonus + frec * 4 + base,
                        matched_indices: Vec::new(),
                    });
                }
            }

            scored.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.entry_idx.cmp(&b.entry_idx)));

            if state.selected_idx >= scored.len() {
                state.selected_idx = 0;
            }

            if !scored.is_empty()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown))
            {
                state.selected_idx = (state.selected_idx + 1) % scored.len();
                state.scroll_to_selection = true;
            } else if !scored.is_empty()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp))
            {
                state.selected_idx = (state.selected_idx + scored.len() - 1) % scored.len();
                state.scroll_to_selection = true;
            } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                if let Some(hit) = scored.get(state.selected_idx) {
                    chosen = Some(all_entries[hit.entry_idx].action.clone());
                    close_win = true;
                }
            }

            ui.separator();
            let scroll_now = std::mem::take(&mut state.scroll_to_selection);
            egui::ScrollArea::vertical()
                .id_salt("cmd_palette_scroll")
                .max_height(scroll_h)
                .show(ui, |ui| {
                    if scored.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("No matching commands or workspace items found.")
                                .color(p.fg_muted),
                        );
                    }
                    let title_font = TextStyle::Monospace.resolve(ui.style());
                    let hl_col = if p.is_light {
                        p.accent_primary
                    } else {
                        p.accent_bright
                    };
                    for (idx, hit) in scored.iter().enumerate() {
                        let entry = &all_entries[hit.entry_idx];
                        let is_sel = idx == state.selected_idx;
                        let fill = if is_sel { p.bg_card } else { p.bg_surface };
                        let border_col = if entry.urgent {
                            p.status_needs_you
                        } else if is_sel {
                            p.accent_primary
                        } else {
                            border_subtle()
                        };
                        let r = egui::Frame::new()
                            .fill(fill)
                            .stroke(Stroke::new(1.0, border_col))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let badge_col = if entry.urgent {
                                        p.status_needs_you
                                    } else {
                                        p.accent_secondary
                                    };
                                    ui.label(
                                        RichText::new(format!("[{}]", entry.badge))
                                            .color(badge_col)
                                            .monospace()
                                            .small(),
                                    );
                                    let base_col = if is_sel {
                                        p.accent_primary
                                    } else {
                                        p.fg_primary
                                    };
                                    let job = build_highlighted_title_job(
                                        &entry.title,
                                        &hit.matched_indices,
                                        base_col,
                                        hl_col,
                                        title_font.clone(),
                                    );
                                    ui.add(egui::Label::new(job).truncate());
                                    if !entry.shortcut.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(entry.shortcut)
                                                        .color(p.status_needs_you)
                                                        .small(),
                                                );
                                            },
                                        );
                                    }
                                });
                                if !entry.subtitle.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.subtitle)
                                                .color(p.fg_dim)
                                                .small(),
                                        )
                                        .truncate(),
                                    );
                                }
                            })
                            .response
                            .interact(egui::Sense::click());
                        if is_sel && scroll_now {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                        if r.clicked() {
                            chosen = Some(entry.action.clone());
                            close_win = true;
                        }
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("↑↓ Navigate · Tab Scope · ↵ Run · Esc Close")
                        .color(p.fg_dim)
                        .small(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} results", scored.len()))
                            .color(p.fg_dim)
                            .small(),
                    );
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    state.open = open;
    chosen
}

// ── 7. Security & Execution Audit Log Modal (Alt+A) ──

pub struct AuditLogModalState {
    pub open: bool,
    pub risk_filter: Option<RiskLevel>,
    pub kind_filter: Option<AuditEventKind>,
    pub search_query: String,
    pub cached_events: Vec<AuditEvent>,
    pub chain_verified: bool,
    pub needs_refresh: bool,
    pub status_msg: Option<(String, bool)>,
}

impl Default for AuditLogModalState {
    fn default() -> Self {
        Self {
            open: false,
            risk_filter: None,
            kind_filter: None,
            search_query: String::new(),
            cached_events: Vec::new(),
            chain_verified: true,
            needs_refresh: true,
            status_msg: None,
        }
    }
}

pub fn render_audit_log_modal(
    ctx: &Context,
    state: &mut AuditLogModalState,
    audit: &AuditLogger,
) {
    if !state.open {
        state.needs_refresh = true;
        return;
    }
    if state.needs_refresh {
        state.cached_events = audit.load_recent(500);
        state.chain_verified = audit.verify_integrity();
        state.needs_refresh = false;
    }

    let p = palette();
    let mut open = state.open;
    let mut close_win = false;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(380.0);
    let max_h = (screen.height() - 48.0).max(260.0);

    egui::Window::new("Security & Execution Audit Log")
        .id(egui::Id::new("aqro_audit_log_modal"))
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([760.0_f32.min(max_w), 500.0_f32.min(max_h)])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui_icon(ui, Icon::Shield, 15.0, p.accent_primary);
                if state.chain_verified {
                    ui.label(
                        RichText::new("✓ SHA-256 Chain Verified")
                            .color(p.status_working)
                            .monospace()
                            .small(),
                    );
                } else {
                    ui.label(
                        RichText::new("⚠ Hash Chain Integrity Mismatch")
                            .color(p.status_error)
                            .monospace()
                            .small(),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        close_win = true;
                    }
                    if ui.small_button("⬇ Export JSONL").clicked() {
                        match audit.export_jsonl() {
                            Ok(jsonl) => {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_file_name("aqro-audit.jsonl")
                                    .save_file()
                                {
                                    match std::fs::write(&path, jsonl.as_bytes()) {
                                        Ok(()) => {
                                            state.status_msg = Some((
                                                format!("Exported audit JSONL to {}", path.display()),
                                                false,
                                            ));
                                        }
                                        Err(e) => {
                                            state.status_msg =
                                                Some((format!("Export write failed: {e}"), true));
                                        }
                                    }
                                }
                            }
                            Err(e) => state.status_msg = Some((e, true)),
                        }
                    }
                    if ui.small_button("Copy JSONL").clicked() {
                        match audit.export_jsonl() {
                            Ok(jsonl) => {
                                ctx.copy_text(jsonl);
                                state.status_msg =
                                    Some(("Copied JSONL audit trail to clipboard".into(), false));
                            }
                            Err(e) => state.status_msg = Some((e, true)),
                        }
                    }
                    if ui.small_button("↻ Refresh").clicked() {
                        state.needs_refresh = true;
                    }
                });
            });

            if let Some((ref msg, is_err)) = state.status_msg {
                ui.colored_label(
                    if is_err {
                        p.status_error
                    } else {
                        p.status_working
                    },
                    msg,
                );
            }

            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.search_query)
                        .desired_width(190.0)
                        .hint_text("Filter agent, cwd, summary..."),
                );
                if ui
                    .selectable_label(state.risk_filter.is_none(), "All Risk")
                    .clicked()
                {
                    state.risk_filter = None;
                }
                for (lvl, lbl) in [
                    (RiskLevel::Low, "Low"),
                    (RiskLevel::Medium, "Medium"),
                    (RiskLevel::High, "High"),
                    (RiskLevel::Critical, "Critical"),
                ] {
                    if ui
                        .selectable_label(state.risk_filter == Some(lvl), lbl)
                        .clicked()
                    {
                        state.risk_filter = Some(lvl);
                    }
                }
                let kind_lbl = state
                    .kind_filter
                    .map(|k| k.label())
                    .unwrap_or("All Kinds");
                egui::ComboBox::from_id_salt("audit_kind_filter")
                    .selected_text(kind_lbl)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.kind_filter, None, "All Kinds");
                        for k in AuditEventKind::ALL {
                            ui.selectable_value(&mut state.kind_filter, Some(k), k.label());
                        }
                    });
            });
            ui.separator();

            let q = state.search_query.trim().to_lowercase();
            let filtered: Vec<&AuditEvent> = state
                .cached_events
                .iter()
                .filter(|ev| state.risk_filter.map(|r| ev.risk == r).unwrap_or(true))
                .filter(|ev| state.kind_filter.map(|k| ev.kind == k).unwrap_or(true))
                .filter(|ev| {
                    q.is_empty()
                        || ev.agent.to_lowercase().contains(&q)
                        || ev.cwd.to_lowercase().contains(&q)
                        || ev.summary.to_lowercase().contains(&q)
                })
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("audit_log_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("No audit events match the active filters.")
                                .color(p.fg_muted),
                        );
                    }
                    for ev in filtered {
                        let risk_col = match ev.risk {
                            RiskLevel::Critical => p.status_error,
                            RiskLevel::High => p.status_needs_you,
                            RiskLevel::Medium => p.accent_primary,
                            RiskLevel::Low => p.status_working,
                        };
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0, border_subtle()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::same(8))
                            .outer_margin(Margin::symmetric(0, 3))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("#{}", ev.seq))
                                            .color(p.fg_dim)
                                            .monospace()
                                            .small(),
                                    );
                                    ui.label(
                                        RichText::new(format!("{:?}", ev.risk).to_uppercase())
                                            .color(risk_col)
                                            .monospace()
                                            .small()
                                            .strong(),
                                    );
                                    ui.label(
                                        RichText::new(ev.kind.label())
                                            .color(p.accent_secondary)
                                            .monospace()
                                            .small(),
                                    );
                                    ui.label(
                                        RichText::new(format!("[{} · {:?}]", ev.agent, ev.policy))
                                            .color(p.fg_secondary)
                                            .small(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let hash_short: String =
                                                ev.hash.chars().take(10).collect();
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    ev.timestamp, hash_short
                                                ))
                                                .color(p.fg_dim)
                                                .monospace()
                                                .small(),
                                            );
                                        },
                                    );
                                });
                                ui.label(
                                    RichText::new(&ev.summary)
                                        .color(p.fg_primary)
                                        .monospace()
                                        .size(11.5),
                                );
                                if !ev.cwd.is_empty() {
                                    ui.label(
                                        RichText::new(&ev.cwd).color(p.fg_dim).small(),
                                    );
                                }
                            });
                    }
                });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    state.open = open;
}

// ── 8. Inter-Agent Handoff Modal ──

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HandoffTargetMode {
    #[default]
    ExistingPane,
    SpawnNewTeammate,
}

pub struct HandoffModalState {
    pub open: bool,
    pub source_pane_id: String,
    pub source_label: String,
    pub source_cwd: String,
    pub target_mode: HandoffTargetMode,
    pub target_pane_id: Option<String>,
    pub spawn_agent: AgentType,
    pub isolate_worktree: bool,
    pub excerpt: String,
    pub git_diff_stat: String,
    pub include_diff_stat: bool,
    pub note: String,
    pub submit_enter: bool,
}

impl Default for HandoffModalState {
    fn default() -> Self {
        Self {
            open: false,
            source_pane_id: String::new(),
            source_label: String::new(),
            source_cwd: String::new(),
            target_mode: HandoffTargetMode::ExistingPane,
            target_pane_id: None,
            spawn_agent: AgentType::Claude,
            isolate_worktree: true,
            excerpt: String::new(),
            git_diff_stat: String::new(),
            include_diff_stat: true,
            note: String::new(),
            submit_enter: true,
        }
    }
}

#[derive(Debug, Clone)]
pub enum HandoffAction {
    None,
    SendToPane {
        target_pane_id: String,
        payload: String,
        submit_enter: bool,
    },
    SpawnAndSend {
        agent: AgentType,
        cwd: String,
        isolate_worktree: bool,
        payload: String,
    },
}

pub fn render_handoff_modal(
    ctx: &Context,
    state: &mut HandoffModalState,
    panes: &HashMap<String, PaneState>,
) -> HandoffAction {
    if !state.open {
        return HandoffAction::None;
    }
    if let Some(ref tid) = state.target_pane_id {
        if !panes.contains_key(tid) {
            state.target_pane_id = None;
        }
    }
    if state.target_pane_id.is_none() {
        let mut candidates: Vec<&PaneState> = panes
            .values()
            .filter(|pn| pn.id != state.source_pane_id)
            .collect();
        candidates.sort_by(|a, b| a.id.cmp(&b.id));
        state.target_pane_id = candidates.first().map(|p| p.id.clone());
    }

    let p = palette();
    let mut action = HandoffAction::None;
    let mut open = state.open;
    let mut close_win = false;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(360.0);
    let max_h = (screen.height() - 42.0).max(260.0);

    egui::Window::new("Inter-Agent Handoff")
        .id(egui::Id::new("aqro_handoff_modal"))
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([620.0_f32.min(max_w), 510.0_f32.min(max_h)])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui_icon(ui, Icon::HandOff, 15.0, p.accent_primary);
                ui.label(
                    RichText::new(format!("From: {}", state.source_label))
                        .color(p.accent_primary)
                        .monospace()
                        .strong(),
                );
                ui.label(
                    RichText::new(format!("({})", state.source_cwd))
                        .color(p.fg_dim)
                        .small(),
                );
            });
            ui.separator();

            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut state.target_mode,
                    HandoffTargetMode::ExistingPane,
                    "Existing Pane",
                );
                ui.selectable_value(
                    &mut state.target_mode,
                    HandoffTargetMode::SpawnNewTeammate,
                    "Spawn Isolated Teammate",
                );
            });

            match state.target_mode {
                HandoffTargetMode::ExistingPane => {
                    let mut sorted_panes: Vec<&PaneState> = panes.values().collect();
                    sorted_panes.sort_by(|a, b| a.id.cmp(&b.id));
                    let sel_text = state
                        .target_pane_id
                        .as_deref()
                        .and_then(|id| panes.get(id))
                        .map(|pn| {
                            let lbl = crate::crew::identity::pane_display_with_handle(pn);
                            format!("{lbl} — {}", pn.cwd)
                        })
                        .unwrap_or_else(|| "Select target pane...".to_string());
                    egui::ComboBox::from_id_salt("handoff_target_pane_combo")
                        .width((ui.available_width() - 8.0).max(200.0))
                        .selected_text(sel_text)
                        .show_ui(ui, |ui| {
                            for pn in sorted_panes {
                                let lbl = crate::crew::identity::pane_display_with_handle(pn);
                                let wt = pn
                                    .worktree_branch
                                    .as_deref()
                                    .map(|b| format!(" [{b}]"))
                                    .unwrap_or_default();
                                ui.selectable_value(
                                    &mut state.target_pane_id,
                                    Some(pn.id.clone()),
                                    format!("{lbl}{wt} — {}", pn.cwd),
                                );
                            }
                        });
                    ui.checkbox(&mut state.submit_enter, "Submit immediately (Enter)");
                }
                HandoffTargetMode::SpawnNewTeammate => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Agent:").color(p.fg_secondary).small());
                        for ag in AgentType::ALL_AGENTS {
                            ui.selectable_value(&mut state.spawn_agent, ag, ag.short_badge());
                        }
                    });
                    ui.checkbox(
                        &mut state.isolate_worktree,
                        "Isolate teammate in dedicated Git Worktree",
                    );
                }
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new("Handoff Instructions / Note")
                    .color(p.fg_secondary)
                    .small(),
            );
            ui.add(
                egui::TextEdit::multiline(&mut state.note)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Describe what the receiving agent should review, test, or build..."),
            );

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Context Excerpt")
                        .color(p.fg_secondary)
                        .small(),
                );
                let tok = estimate_skill_tokens(&state.excerpt);
                ui.label(RichText::new(format!("~{tok} tok")).color(p.fg_dim).small());
            });
            ui.add(
                egui::TextEdit::multiline(&mut state.excerpt)
                    .desired_rows(6)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .hint_text("Transcript excerpt..."),
            );

            ui.add_space(4.0);
            ui.checkbox(&mut state.include_diff_stat, "Include git diff --stat");
            if state.include_diff_stat {
                egui::Frame::new()
                    .fill(p.bg_base)
                    .stroke(Stroke::new(1.0, border_subtle()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("handoff_diff_stat_scroll")
                            .max_height(85.0)
                            .show(ui, |ui| {
                                let txt = if state.git_diff_stat.trim().is_empty() {
                                    "(working tree clean)"
                                } else {
                                    state.git_diff_stat.trim()
                                };
                                ui.label(
                                    RichText::new(txt)
                                        .color(p.fg_muted)
                                        .monospace()
                                        .small(),
                                );
                            });
                    });
            }

            ui.add_space(6.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_send = match state.target_mode {
                        HandoffTargetMode::ExistingPane => state.target_pane_id.is_some(),
                        HandoffTargetMode::SpawnNewTeammate => true,
                    };
                    let send_btn = egui::Button::new(
                        RichText::new("↪ Send Handoff")
                            .color(p.fg_on_accent)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add_enabled(can_send, send_btn).clicked() {
                        let mut payload = format!(
                            "[Aqro Handoff from {} ({})]\n",
                            state.source_label, state.source_cwd
                        );
                        if !state.note.trim().is_empty() {
                            payload.push('\n');
                            payload.push_str(state.note.trim());
                            payload.push('\n');
                        }
                        if !state.excerpt.trim().is_empty() {
                            payload.push_str("\n### Context Excerpt\n```\n");
                            payload.push_str(state.excerpt.trim());
                            payload.push_str("\n```\n");
                        }
                        if state.include_diff_stat && !state.git_diff_stat.trim().is_empty() {
                            payload.push_str("\n### git diff --stat\n```\n");
                            payload.push_str(state.git_diff_stat.trim());
                            payload.push_str("\n```\n");
                        }

                        action = match state.target_mode {
                            HandoffTargetMode::ExistingPane => {
                                if let Some(tid) = state.target_pane_id.clone() {
                                    HandoffAction::SendToPane {
                                        target_pane_id: tid,
                                        payload,
                                        submit_enter: state.submit_enter,
                                    }
                                } else {
                                    HandoffAction::None
                                }
                            }
                            HandoffTargetMode::SpawnNewTeammate => HandoffAction::SpawnAndSend {
                                agent: state.spawn_agent,
                                cwd: state.source_cwd.clone(),
                                isolate_worktree: state.isolate_worktree,
                                payload,
                            },
                        };
                        close_win = true;
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    state.open = open;
    action
}

// ── 9. Keyboard Shortcuts Cheat Sheet Modal (Ctrl+/) ──

pub fn render_shortcuts_modal(ctx: &Context, is_open: &mut bool) {
    if !*is_open {
        return;
    }
    let p = palette();
    let mut open = *is_open;
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(360.0);
    let max_h = (screen.height() - 32.0).max(220.0);
    let scroll_h = (screen.height() - 96.0).max(180.0);

    let shortcuts = [
        ("Ctrl + 1 / 2 / 3", "Switch Code Grid / Kanban Board / Thread Mode"),
        ("Alt + U", "Jump to Next Blocked Agent (Needs You)"),
        ("Alt + T", "Cycle Studio Theme (Reserve / Graphite / Midnight / Daylight / High Contrast)"),
        ("Alt + N", "Open Agent Session Launcher"),
        ("Alt + O", "New Project Creation Wizard"),
        ("Ctrl + O", "Open Existing Folder on Disk"),
        ("Ctrl + B / Alt + B", "Toggle Left Fleet & Spaces Sidebar"),
        ("F6 / Shift + F6", "Cycle Landmark Region Focus (Header / Sidebar / Canvas / Drawer)"),
        ("Alt + Shift + H / V", "Split Active Pane Right / Down"),
        ("Alt + H / J / K / L / Arrows", "Spatial Focus Navigation"),
        ("Alt + Shift + Arrows", "Swap Active Pane Spatially"),
        ("Alt + Ctrl + Arrows", "Resize Active Pane Split"),
        ("Drag Pane Header", "Interactive Snap / Swap / Perimeter Split"),
        ("Alt + F / Alt + M", "Toggle Floating Window / Maximize Pane"),
        ("Alt + E / Alt + R", "Equalize Splits / Rotate Split Directions"),
        ("Alt + W", "Close Active Terminal Pane"),
        ("Alt + 1 .. 9", "Switch Workspace Tab 1–9"),
        ("Ctrl + F", "In-Terminal Search (Regex / Case / Word)"),
        ("Ctrl + Click", "Open URL or File:Line Link in Terminal"),
        ("Ctrl + Shift + C / V", "Copy Terminal Selection / Paste Clipboard"),
        ("Ctrl + Enter (Thread)", "Send Thread Prompt Composer"),
        ("Ctrl + Shift + B", "Multi-Cast Broadcast Command Input"),
        ("Alt + A", "Open Security & Execution Audit Log"),
        ("Alt + C", "Toggle Shared Scratchpad & Prompt Vault"),
        ("Alt + G", "Toggle Git Source Control Drawer"),
        ("Alt + S / Alt + P", "Skill Library / Multi-Account Profiles"),
        ("Ctrl + K / Ctrl + Shift + P / F1", "Open Omni Command Palette"),
        ("Ctrl + /", "Open Keyboard Shortcuts Reference"),
    ];

    egui::Window::new("⌨ Keyboard Shortcuts Reference")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(570.0_f32.min(max_w))
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("shortcuts_modal_scroll")
                .max_height(scroll_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("shortcuts_table")
                        .num_columns(2)
                        .striped(true)
                        .spacing([18.0, 6.0])
                        .show(ui, |ui| {
                            for (k, desc) in shortcuts {
                                ui.label(
                                    RichText::new(k)
                                        .color(p.accent_primary)
                                        .monospace()
                                        .strong(),
                                );
                                ui.label(RichText::new(desc).color(p.fg_primary));
                                ui.end_row();
                            }
                        });
                });
        });

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    *is_open = open;
}

// ── 10. Active Fleet Quit Confirmation Modal ──

pub fn render_quit_confirm_modal(
    ctx: &Context,
    is_open: &mut bool,
    active_count: usize,
) -> bool {
    if !*is_open {
        return false;
    }
    let p = palette();
    let mut confirm_quit = false;
    let mut open = *is_open;
    let mut close_win = false;

    egui::Window::new("⚠ Terminate Active Agent Fleet?")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!(
                    "{active_count} agent session(s) are currently working or awaiting confirmation."
                ))
                .color(p.fg_primary)
                .strong(),
            );
            ui.label(
                RichText::new(
                    "Closing Aqro will terminate all child CLI processes and ConPTY trees.",
                )
                .color(p.fg_muted),
            );
            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Stay in Aqro").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let quit_ink = if p.is_light { p.fg_on_accent } else { p.bg_base };
                    let quit_btn = egui::Button::new(
                        RichText::new("Terminate Fleet & Exit")
                            .color(quit_ink)
                            .strong(),
                    )
                    .fill(p.status_error);
                    if ui.add(quit_btn).clicked() {
                        confirm_quit = true;
                        close_win = true;
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    *is_open = open;
    confirm_quit
}
