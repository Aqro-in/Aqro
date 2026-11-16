use egui::{Align2, Context, CornerRadius, Key, Margin, Modifiers, RichText, Stroke};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};

use crate::managers::profiles::ProfileManager;
use crate::managers::prompts::PromptVaultManager;
use crate::managers::skills::SkillLibrary;
use crate::theme::{border_muted, border_subtle, palette};
use crate::types::{
    AgentInfo, AgentType, NewProjectWizardState, PaneState, Profile, Skill, SkillSource,
    SplitDirection, TemplateType,
};

// ── 1. Session Launcher Modal (Alt+N) ──

pub struct LauncherState {
    pub open: bool,
    pub agent: AgentType,
    pub profile_id: String,
    pub cwd: String,
    pub split_dir: SplitDirection,
    pub isolate_worktree: bool,
    pub worktree_slug: String,
    pub skip_permissions: bool,
    pub effort: String,
    pub custom_args: String,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            open: false,
            agent: AgentType::Agy,
            profile_id: String::new(),
            cwd: String::new(),
            split_dir: SplitDirection::Horizontal,
            isolate_worktree: false,
            worktree_slug: String::new(),
            skip_permissions: true,
            effort: "high".to_string(),
            custom_args: String::new(),
        }
    }
}

pub struct LaunchRequest {
    pub agent: AgentType,
    pub profile_id: Option<String>,
    pub cwd: String,
    pub isolate_worktree: bool,
    pub worktree_slug: String,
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
    let p = palette();
    let mut launched: Option<LaunchRequest> = None;
    let mut open = state.open;
    let mut close_win = false;

    egui::Window::new("▸ New Agent CLI Session")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(470.0)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(RichText::new("Select Agent CLI").color(p.fg_secondary).monospace());
            egui::Grid::new("launcher_agent_cards")
                .num_columns(2)
                .spacing([8.0, 8.0])
                .show(ui, |ui| {
                    for (idx, a) in agents.iter().enumerate() {
                        let selected = state.agent == a.id;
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
                                ui.set_min_width(205.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&a.name)
                                            .color(if selected {
                                                p.accent_primary
                                            } else {
                                                p.fg_primary
                                            })
                                            .monospace()
                                            .strong(),
                                    );
                                    if a.detected {
                                        ui.colored_label(p.status_working, "●");
                                    } else {
                                        ui.colored_label(p.fg_dim, "○");
                                    }
                                });
                                ui.label(
                                    RichText::new(a.version.as_deref().unwrap_or(if a.detected {
                                        "detected"
                                    } else {
                                        "shell fallback (not on PATH)"
                                    }))
                                    .color(p.fg_muted)
                                    .small(),
                                );
                            })
                            .response
                            .interact(egui::Sense::click());

                        if resp.clicked() {
                            state.agent = a.id;
                            let def = profiles
                                .iter()
                                .find(|pr| pr.agent == a.id && pr.is_default)
                                .or_else(|| profiles.iter().find(|pr| pr.agent == a.id));
                            state.profile_id = def.map(|pr| pr.id.clone()).unwrap_or_default();
                        }
                        if idx % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });

            ui.add_space(6.0);
            if ui
                .selectable_label(
                    state.agent == AgentType::Custom,
                    "▸ Native System Shell (PowerShell / Bash)",
                )
                .clicked()
            {
                state.agent = AgentType::Custom;
                state.profile_id.clear();
            }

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

                egui::ComboBox::from_id_salt("launcher_profile_combo")
                    .width(440.0)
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
            ui.label(RichText::new("Working Directory").color(p.fg_secondary).monospace());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.cwd)
                        .desired_width(360.0)
                        .hint_text("C:\\Projects\\my-app"),
                );
                if ui.button("Browse...").clicked() {
                    let mut dlg = rfd::FileDialog::new();
                    if !state.cwd.is_empty() {
                        dlg = dlg.set_directory(&state.cwd);
                    }
                    if let Some(picked) = dlg.pick_folder() {
                        state.cwd = picked.to_string_lossy().to_string();
                    }
                }
            });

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
                        ui.add(
                            egui::TextEdit::singleline(&mut state.worktree_slug)
                                .desired_width(f32::INFINITY)
                                .hint_text("Branch slug (e.g. feat-auth or bugfix-ui)..."),
                        );
                    }
                });

            if state.agent == AgentType::Agy {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, border_subtle()))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.checkbox(
                            &mut state.skip_permissions,
                            "Skip permission prompts (--dangerously-skip-permissions)",
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Reasoning Effort:").color(p.fg_muted).small());
                            for lvl in ["low", "medium", "high"] {
                                ui.selectable_value(
                                    &mut state.effort,
                                    lvl.to_string(),
                                    lvl.to_uppercase(),
                                );
                            }
                        });
                    });
            }

            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.custom_args)
                    .desired_width(f32::INFINITY)
                    .hint_text("Optional extra CLI flags..."),
            );

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let go = egui::Button::new(
                        RichText::new("▸ Launch Session")
                            .color(p.bg_base)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add(go).clicked()
                        || (!ctx.wants_keyboard_input()
                            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)))
                    {
                        let mut args = Vec::new();
                        if state.agent == AgentType::Agy {
                            if state.skip_permissions {
                                args.push("--dangerously-skip-permissions".to_string());
                            }
                            args.push("--effort".to_string());
                            args.push(state.effort.clone());
                        }
                        for tok in state.custom_args.split_whitespace() {
                            args.push(tok.to_string());
                        }
                        launched = Some(LaunchRequest {
                            agent: state.agent,
                            profile_id: if state.profile_id.is_empty() {
                                None
                            } else {
                                Some(state.profile_id.clone())
                            },
                            cwd: state.cwd.trim().to_string(),
                            isolate_worktree: state.isolate_worktree,
                            worktree_slug: state.worktree_slug.trim().to_string(),
                            args,
                            split_dir: state.split_dir,
                        });
                        close_win = true;
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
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

    egui::Window::new("✨ New Project Wizard")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_size([620.0, 470.0])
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
                    if ui
                        .selectable_label(active, RichText::new(label).color(col).monospace())
                        .clicked()
                        && (num == 1 || !wiz.name.trim().is_empty())
                    {
                        wiz.step = num;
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
                .max_height(340.0)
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
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Parent Directory *")
                                .color(p.fg_secondary)
                                .monospace(),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut wiz.path)
                                    .desired_width(480.0)
                                    .hint_text("C:\\Projects"),
                            );
                            if ui.button("Browse...").clicked() {
                                let mut dlg = rfd::FileDialog::new();
                                if !wiz.path.is_empty() {
                                    dlg = dlg.set_directory(&wiz.path);
                                }
                                if let Some(dir) = dlg.pick_folder() {
                                    wiz.path = dir.to_string_lossy().to_string();
                                }
                            }
                        });
                        if !wiz.name.trim().is_empty() {
                            let preview = std::path::Path::new(&wiz.path).join(wiz.name.trim());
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
                                    ui.set_min_width(570.0);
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
                    wiz.step -= 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if wiz.step < 5 {
                        let can_next = !wiz.name.trim().is_empty() && !wiz.path.trim().is_empty();
                        let nxt = egui::Button::new(
                            RichText::new("Next Step →")
                                .color(p.bg_base)
                                .monospace()
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add_enabled(can_next, nxt).clicked() {
                            wiz.error = None;
                            wiz.step += 1;
                        }
                    } else {
                        let create_btn = egui::Button::new(
                            RichText::new("✨ Create & Launch Workspace")
                                .color(p.bg_base)
                                .monospace()
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add(create_btn).clicked() {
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
    pub status_msg: Option<(String, bool)>,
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
            status_msg: None,
        }
    }
}

pub fn render_skill_library_modal(
    ctx: &Context,
    state: &mut SkillModalState,
    skill_lib: &SkillLibrary,
    active_cwd: &str,
) {
    // Poll async URL import completion even if modal was closed
    if let Some(ref rx) = state.import_rx {
        if let Ok(res) = rx.try_recv() {
            match res {
                Ok(sk) => {
                    state.status_msg = Some((format!("Imported skill '{}'!", sk.name), false));
                    state.import_url.clear();
                    state.tab = SkillModalTab::Installed;
                }
                Err(e) => {
                    state.status_msg = Some((e, true));
                }
            }
            state.import_rx = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    if !state.open {
        return;
    }
    let p = palette();
    let mut open = state.open;

    egui::Window::new("📚 Skill Library & Open-Source Hub")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([760.0, 540.0])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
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
                    SkillModalTab::ImportUrl,
                    "🔗 Import GitHub / URL",
                );
                ui.selectable_value(
                    &mut state.tab,
                    SkillModalTab::CreateEdit,
                    "✎ Create / Edit Skill",
                );
            });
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
                    ui.horizontal(|ui| {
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
                            for item in items {
                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .outer_margin(Margin::symmetric(0, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&item.title)
                                                    .color(p.fg_primary)
                                                    .monospace()
                                                    .strong(),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "[{}] ★{}",
                                                    item.source.label(),
                                                    item.stars
                                                ))
                                                .color(p.accent_primary)
                                                .small(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if item.is_installed {
                                                        ui.colored_label(
                                                            p.status_working,
                                                            "✓ Installed",
                                                        );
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
                    ui.horizontal(|ui| {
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
                                egui::Frame::new()
                                    .fill(p.bg_card)
                                    .stroke(Stroke::new(1.0, border_subtle()))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .outer_margin(Margin::symmetric(0, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&sk.title)
                                                    .color(p.accent_primary)
                                                    .monospace()
                                                    .strong(),
                                            );
                                            ui.label(
                                                RichText::new(format!("({})", sk.name))
                                                    .color(p.fg_dim)
                                                    .small(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(
                                                            RichText::new("Delete")
                                                                .color(p.status_error),
                                                        )
                                                        .clicked()
                                                    {
                                                        skill_lib.delete_skill(&sk.name);
                                                    }
                                                    if ui.small_button("Edit").clicked() {
                                                        state.form_name = sk.name.clone();
                                                        state.form_title = sk.title.clone();
                                                        state.form_desc = sk.description.clone();
                                                        state.form_triggers =
                                                            sk.trigger_conditions.join(", ");
                                                        state.form_tags = sk.tags.join(", ");
                                                        state.form_content = sk.content.clone();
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
                                                                state.status_msg = Some((
                                                                    format!(
                                                                        "Injected '{}' into {}",
                                                                        sk.name, active_cwd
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
                SkillModalTab::ImportUrl => {
                    ui.label(
                        RichText::new(
                            "Paste a public HTTPS GitHub SKILL.md URL or raw Markdown endpoint:",
                        )
                        .color(p.fg_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.import_url)
                            .desired_width(f32::INFINITY)
                            .hint_text(
                                "https://github.com/org/repo/blob/main/skills/my-skill/SKILL.md",
                            ),
                    );
                    ui.add_space(6.0);
                    let is_fetching = state.import_rx.is_some();
                    let btn = egui::Button::new(
                        RichText::new(if is_fetching {
                            "⏳ Fetching & Validating HTTPS..."
                        } else {
                            "⬇ Fetch & Install Skill"
                        })
                        .color(p.bg_base)
                        .monospace()
                        .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui
                        .add_enabled(!is_fetching && !state.import_url.trim().is_empty(), btn)
                        .clicked()
                    {
                        let url_copy = state.import_url.clone();
                        let lib_copy = skill_lib.clone();
                        let ctx_copy = ctx.clone();
                        let (tx, rx) = mpsc::channel();
                        state.import_rx = Some(rx);
                        state.status_msg = None;
                        std::thread::Builder::new()
                            .name("aqro-skill-url-import".into())
                            .spawn(move || {
                                let res = lib_copy.import_from_url(&url_copy);
                                let _ = tx.send(res);
                                ctx_copy.request_repaint();
                            })
                            .ok();
                    }
                }
                SkillModalTab::CreateEdit => {
                    egui::ScrollArea::vertical()
                        .id_salt("skill_editor_scroll")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Slug Name *:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_name)
                                        .desired_width(190.0)
                                        .hint_text("custom-rust-skill"),
                                );
                                ui.label("Title:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.form_title)
                                        .desired_width(270.0)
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
                                        .desired_width(340.0)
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
                            let can_save = !state.form_name.trim().is_empty();
                            let save_btn = egui::Button::new(
                                RichText::new("💾 Save Skill to ~/.aqro/skills")
                                    .color(p.bg_base)
                                    .strong(),
                            )
                            .fill(p.accent_primary);
                            if ui.add_enabled(can_save, save_btn).clicked() {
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
    state.open = open;
}

// ── 4. Multi-Account Profile Isolation Modal (Alt+P) ──

pub struct ProfilesModalState {
    pub open: bool,
    pub tab: AgentType,
    pub creating: bool,
    pub alias: String,
    pub name: String,
    pub env_lines: String,
    pub error: Option<String>,
}

impl Default for ProfilesModalState {
    fn default() -> Self {
        Self {
            open: false,
            tab: AgentType::Agy,
            creating: false,
            alias: String::new(),
            name: String::new(),
            env_lines: String::new(),
            error: None,
        }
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

    egui::Window::new("👤 Multi-Account Profile Isolation")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(true)
        .default_size([560.0, 440.0])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for ag in AgentType::ALL_AGENTS {
                    if ui
                        .selectable_label(state.tab == ag, ag.short_badge())
                        .clicked()
                    {
                        state.tab = ag;
                        state.creating = false;
                        state.error = None;
                    }
                }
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
                        state.creating = !state.creating;
                        state.error = None;
                    }
                });
            });
            ui.separator();

            if state.creating {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, border_muted()))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        if let Some(ref e) = state.error {
                            ui.colored_label(p.status_error, e);
                        }
                        ui.horizontal(|ui| {
                            ui.label("Alias *:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.alias)
                                    .desired_width(150.0)
                                    .hint_text("work / personal"),
                            );
                            ui.label("Display Name:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.name)
                                    .desired_width(210.0)
                                    .hint_text("Enterprise Account"),
                            );
                        });
                        ui.add(
                            egui::TextEdit::multiline(&mut state.env_lines)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text("Scoped env vars (KEY=VALUE per line; PATH/COMSPEC blocked)..."),
                        );
                        let save_btn = egui::Button::new(
                            RichText::new("Save Isolated Profile")
                                .color(p.bg_base)
                                .strong(),
                        )
                        .fill(p.accent_primary);
                        if ui.add(save_btn).clicked() {
                            let mut env_map = HashMap::new();
                            for line in state.env_lines.lines() {
                                if let Some((k, v)) = line.split_once('=') {
                                    if !k.trim().is_empty() {
                                        env_map.insert(k.trim().to_string(), v.trim().to_string());
                                    }
                                }
                            }
                            match prof_mgr.create(
                                state.tab,
                                &state.alias,
                                &state.name,
                                "",
                                env_map,
                            ) {
                                Ok(_) => {
                                    state.alias.clear();
                                    state.name.clear();
                                    state.env_lines.clear();
                                    state.creating = false;
                                }
                                Err(e) => state.error = Some(e),
                            }
                        }
                    });
                ui.add_space(6.0);
            }

            let list = prof_mgr.list(Some(state.tab));
            egui::ScrollArea::vertical()
                .id_salt("profiles_list_scroll")
                .show(ui, |ui| {
                    if list.is_empty() {
                        ui.label(
                            RichText::new("No isolated profiles for this agent yet.")
                                .color(p.fg_muted),
                        );
                    }
                    for pr in list {
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0, border_subtle()))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .outer_margin(Margin::symmetric(0, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&pr.alias)
                                                    .color(p.accent_primary)
                                                    .monospace()
                                                    .strong(),
                                            );
                                            if pr.is_default {
                                                ui.colored_label(p.status_working, "★ Default");
                                            }
                                        });
                                        ui.label(RichText::new(&pr.name).color(p.fg_muted).small());
                                        ui.label(
                                            RichText::new(&pr.storage_path).color(p.fg_dim).small(),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button(
                                                    RichText::new("🗑").color(p.status_error),
                                                )
                                                .on_hover_text("Delete profile")
                                                .clicked()
                                            {
                                                prof_mgr.delete(&pr.id);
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
                                            if !pr.is_default
                                                && ui.small_button("Set Default").clicked()
                                            {
                                                prof_mgr.set_default(&pr.id);
                                            }
                                        },
                                    );
                                });
                            });
                    }
                });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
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
}

impl Default for BroadcastState {
    fn default() -> Self {
        Self {
            open: false,
            selected_pane_ids: Vec::new(),
            command: String::new(),
            append_enter: true,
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
    let p = palette();
    let mut result = None;
    let mut open = state.open;
    let mut close_win = false;

    egui::Window::new("📡 Multi-Cast Broadcast Input")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(470.0)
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
                        .max_height(160.0)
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
                                if ui
                                    .checkbox(
                                        &mut checked,
                                        format!("{} — {}", pn.agent.short_badge(), pn.cwd),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        state.selected_pane_ids.push(pn.id.clone());
                                    } else {
                                        state.selected_pane_ids.retain(|x| x != &pn.id);
                                    }
                                }
                            }
                        });
                });

            ui.horizontal_wrapped(|ui| {
                for preset in ["git status", "git diff", "cargo check", "npm test", "clear"] {
                    if ui.small_button(preset).clicked() {
                        state.command = preset.to_string();
                    }
                }
            });

            ui.add(
                egui::TextEdit::singleline(&mut state.command)
                    .desired_width(f32::INFINITY)
                    .hint_text("Command or prompt to send simultaneously..."),
            );
            ui.checkbox(&mut state.append_enter, "Execute immediately (Submit Enter)");

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_send =
                        !state.command.trim().is_empty() && !state.selected_pane_ids.is_empty();
                    let btn = egui::Button::new(
                        RichText::new("➤ Broadcast Now")
                            .color(p.bg_base)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add_enabled(can_send, btn).clicked() {
                        result = Some((
                            state.selected_pane_ids.clone(),
                            state.command.clone(),
                            state.append_enter,
                        ));
                        close_win = true;
                    }
                });
            });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    state.open = open;
    result
}

// ── 6. Omni Command Palette (Ctrl+K / F1) ──

#[derive(Clone, Copy)]
pub enum PaletteCommand {
    QuickAgent(AgentType),
    SwitchMode(crate::types::WorkspaceMode),
    LaunchSquad(crate::types::SquadPreset),
    JumpToUrgent,
    CycleTheme,
    OpenLauncher,
    NewProjectWizard,
    OpenFolder,
    SplitRight,
    SplitDown,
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
    OpenShortcuts,
}

pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
    pub request_focus: bool,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            selected_idx: 0,
            request_focus: false,
        }
    }
}

pub fn render_command_palette(ctx: &Context, state: &mut PaletteState) -> Option<PaletteCommand> {
    if !state.open {
        return None;
    }
    let p = palette();
    let items: &[(&str, &str, PaletteCommand)] = &[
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
            "Cycle Studio Theme (Aqro Gold / Apple Graphite / Bridge Midnight)",
            "Alt+T",
            PaletteCommand::CycleTheme,
        ),
        (
            "Spawn Antigravity CLI Session",
            "Alt+N",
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
            "View Keyboard Shortcuts Reference",
            "Ctrl+/",
            PaletteCommand::OpenShortcuts,
        ),
    ];

    let q = state.query.trim().to_lowercase();
    let filtered: Vec<_> = items
        .iter()
        .filter(|(title, _, _)| q.is_empty() || title.to_lowercase().contains(&q))
        .collect();

    if state.selected_idx >= filtered.len() {
        state.selected_idx = 0;
    }

    let mut chosen: Option<PaletteCommand> = None;
    let mut open = state.open;
    let mut close_win = false;

    egui::Window::new("🔍 Command Palette")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(510.0)
        .anchor(Align2::CENTER_TOP, [0.0, 72.0])
        .show(ctx, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .desired_width(f32::INFINITY)
                    .hint_text("Type a command, mode, or agent name..."),
            );
            if state.request_focus {
                resp.request_focus();
                state.request_focus = false;
            }
            if resp.changed() {
                state.selected_idx = 0;
            }

            if ui.input(|i| i.key_pressed(Key::ArrowDown)) && !filtered.is_empty() {
                state.selected_idx = (state.selected_idx + 1) % filtered.len();
            } else if ui.input(|i| i.key_pressed(Key::ArrowUp)) && !filtered.is_empty() {
                state.selected_idx = (state.selected_idx + filtered.len() - 1) % filtered.len();
            } else if ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(&(_, _, cmd)) = filtered.get(state.selected_idx) {
                    chosen = Some(*cmd);
                    close_win = true;
                }
            }

            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("cmd_palette_scroll")
                .max_height(300.0)
                .show(ui, |ui| {
                    for (idx, &&(title, shortcut, cmd)) in filtered.iter().enumerate() {
                        let is_sel = idx == state.selected_idx;
                        let fill = if is_sel { p.bg_card } else { p.bg_surface };
                        let r = egui::Frame::new()
                            .fill(fill)
                            .stroke(Stroke::new(
                                1.0,
                                if is_sel {
                                    p.accent_primary
                                } else {
                                    border_subtle()
                                },
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(title)
                                            .color(if is_sel {
                                                p.accent_primary
                                            } else {
                                                p.fg_primary
                                            })
                                            .monospace(),
                                    );
                                    if !shortcut.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(shortcut)
                                                        .color(p.status_needs_you)
                                                        .small(),
                                                );
                                            },
                                        );
                                    }
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if r.clicked() {
                            chosen = Some(cmd);
                            close_win = true;
                        }
                    }
                });
        });

    if close_win || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    state.open = open;
    chosen
}

// ── 7. Keyboard Shortcuts Cheat Sheet Modal (Ctrl+/) ──

pub fn render_shortcuts_modal(ctx: &Context, is_open: &mut bool) {
    if !*is_open {
        return;
    }
    let p = palette();
    let mut open = *is_open;

    let shortcuts = [
        ("Ctrl + 1 / 2 / 3", "Switch Code Grid / Kanban Board / Thread Mode"),
        ("Alt + U", "Jump to Next Blocked Agent (Needs You)"),
        ("Alt + T", "Cycle Studio Theme (Gold / Graphite / Midnight)"),
        ("Alt + N", "Open Agent Session Launcher"),
        ("Alt + O", "New Project Creation Wizard"),
        ("Ctrl + O", "Open Existing Folder on Disk"),
        ("Ctrl + B / Alt + B", "Toggle Left Fleet & Spaces Sidebar"),
        ("Alt + Shift + H / V", "Split Active Pane Right / Down"),
        ("Alt + H / J / K / L", "Spatial Focus Navigation"),
        ("Alt + Shift + Arrows", "Swap Active Pane Spatially"),
        ("Drag Pane Header", "Interactive Snap / Swap / Perimeter Split"),
        ("Alt + F / Alt + M", "Toggle Floating Window / Maximize Pane"),
        ("Alt + E / Alt + R", "Equalize Splits / Rotate Split Directions"),
        ("Alt + W", "Close Active Terminal Pane"),
        ("Alt + 1 .. 9", "Switch Workspace Tab 1–9"),
        ("Ctrl + F", "In-Terminal Search (Regex / Case / Word)"),
        ("Ctrl + Shift + B", "Multi-Cast Broadcast Command Input"),
        ("Alt + C", "Toggle Shared Scratchpad & Prompt Vault"),
        ("Alt + G", "Toggle Git Source Control Drawer"),
        ("Alt + S / Alt + P", "Skill Library / Multi-Account Profiles"),
        ("Ctrl + K / F1", "Open Omni Command Palette"),
        ("Ctrl + /", "Open Keyboard Shortcuts Reference"),
    ];

    egui::Window::new("⌨ Keyboard Shortcuts Reference")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .default_width(540.0)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::Grid::new("shortcuts_table")
                .num_columns(2)
                .striped(true)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    for (k, desc) in shortcuts {
                        ui.label(RichText::new(k).color(p.accent_primary).monospace().strong());
                        ui.label(RichText::new(desc).color(p.fg_primary));
                        ui.end_row();
                    }
                });
        });

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        open = false;
    }
    *is_open = open;
}

// ── 8. Active Fleet Quit Confirmation Modal ──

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
                    let quit_btn = egui::Button::new(
                        RichText::new("Terminate Fleet & Exit")
                            .color(egui::Color32::WHITE)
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
