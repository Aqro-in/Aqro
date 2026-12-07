//! F2: "Welcome back" startup modal for selecting and staggering dormant pane resumes.

use std::collections::HashMap;

use egui::{Align2, Context, CornerRadius, Margin, Order, RichText, Stroke};

use crate::crew::identity::pane_display_name;
use crate::crew::native_session::resolver_for_agent;
use crate::managers::session_store::resolve_native_resume_args;
use crate::managers::tasks::StartupResume;
use crate::theme::{border_muted, border_subtle, crew_color, palette, with_alpha};
use crate::types::{AgentType, PaneLifecycle, PaneState, Workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeKind {
    Exact,
    Latest,
    Fresh,
}

impl ResumeKind {
    pub fn badge_label(&self) -> &'static str {
        match self {
            ResumeKind::Exact => "✓ exact",
            ResumeKind::Latest => "~ latest",
            ResumeKind::Fresh => "✗ fresh",
        }
    }
}

pub fn classify_resume_kind(pane: &PaneState) -> ResumeKind {
    if pane.agent == AgentType::Custom {
        return ResumeKind::Fresh;
    }
    if let Some(ref native) = pane.native {
        let has_args = resolver_for_agent(pane.agent)
            .map(|r| !r.resume_args(native).is_empty())
            .unwrap_or(false);
        if has_args {
            return if native.exact {
                ResumeKind::Exact
            } else {
                ResumeKind::Latest
            };
        }
    }
    if !resolve_native_resume_args(pane.agent, &pane.cwd).is_empty() {
        ResumeKind::Latest
    } else {
        ResumeKind::Fresh
    }
}

pub fn format_last_active(last_active_at: Option<i64>, now_secs: i64) -> String {
    let Some(ts) = last_active_at else {
        return "—".to_string();
    };
    if ts <= 0 {
        return "—".to_string();
    }
    let delta = now_secs.saturating_sub(ts);
    if delta < 60 {
        "just now".to_string()
    } else if delta < 3600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3600)
    } else {
        format!("{}d ago", delta / 86_400)
    }
}

fn truncate_cell(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let keep = max_chars.saturating_sub(1);
        let prefix: String = s.chars().take(keep).collect();
        format!("{prefix}…")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DormantPaneRow {
    pub pane_id: String,
    pub ws_id: String,
    pub ws_name: String,
    pub display_name: String,
    pub role_alias: Option<String>,
    pub color_idx: Option<u8>,
    pub agent: AgentType,
    pub account_alias: String,
    pub branch: String,
    pub last_active_at: Option<i64>,
    pub resume_kind: ResumeKind,
}

#[derive(Default, Debug, Clone)]
pub struct ResumeDialogState {
    pub open: bool,
    pub rows: Vec<DormantPaneRow>,
    pub selected: HashMap<String, bool>,
}

impl ResumeDialogState {
    pub fn from_workspaces(workspaces: &[Workspace]) -> Self {
        let mut rows = Vec::new();
        let mut selected = HashMap::new();
        for ws in workspaces {
            let mut panes: Vec<&PaneState> = ws
                .panes
                .values()
                .filter(|p| matches!(p.lifecycle, PaneLifecycle::Dormant { .. }))
                .collect();
            panes.sort_by(|a, b| a.id.cmp(&b.id));
            for pane in panes {
                let account_alias = pane
                    .profile_alias
                    .clone()
                    .unwrap_or_else(|| "default".to_string());
                let branch = pane
                    .worktree_branch
                    .clone()
                    .or_else(|| pane.base_branch.clone())
                    .unwrap_or_else(|| "—".to_string());
                let row = DormantPaneRow {
                    pane_id: pane.id.clone(),
                    ws_id: ws.id.clone(),
                    ws_name: ws.name.clone(),
                    display_name: pane_display_name(pane).to_string(),
                    role_alias: pane.role_alias.clone(),
                    color_idx: pane.color_idx,
                    agent: pane.agent,
                    account_alias,
                    branch,
                    last_active_at: pane.last_active_at,
                    resume_kind: classify_resume_kind(pane),
                };
                selected.insert(row.pane_id.clone(), true);
                rows.push(row);
            }
        }
        Self {
            open: false,
            rows,
            selected,
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn selected_pane_ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| self.selected.get(&r.pane_id).copied().unwrap_or(false))
            .map(|r| r.pane_id.clone())
            .collect()
    }

    pub fn all_pane_ids(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.pane_id.clone()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeDialogAction {
    None,
    ResumeSelected(Vec<String>),
    ResumeAll(Vec<String>),
    KeepDormant,
    StartFreshClear,
    SetStartupResume(StartupResume),
}

pub fn render_resume_dialog(
    ctx: &Context,
    state: &mut ResumeDialogState,
    startup_resume: StartupResume,
) -> ResumeDialogAction {
    if !state.open || state.rows.is_empty() {
        state.open = false;
        return ResumeDialogAction::None;
    }

    let p = palette();
    let now_secs = chrono::Utc::now().timestamp();
    let mut open = state.open;
    let mut close_win = false;
    let mut action = ResumeDialogAction::None;

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(360.0);
    let win_w = 740.0_f32.min(max_w);
    let max_h = (screen.height() - 48.0).max(260.0);
    let scroll_h = (max_h - 150.0).clamp(120.0, 360.0);

    let selected_count = state
        .rows
        .iter()
        .filter(|r| state.selected.get(&r.pane_id).copied().unwrap_or(false))
        .count();
    let total_count = state.rows.len();

    egui::Window::new("Welcome back — Restore previous sessions")
        .id(egui::Id::new("aqro_welcome_back_resume_dialog"))
        .open(&mut open)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .fixed_size([win_w, 0.0])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{total_count} dormant session(s) restored from your previous studio state."
                    ))
                    .color(p.fg_secondary)
                    .size(12.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for mode in StartupResume::ALL.iter().rev() {
                        let active = startup_resume == *mode;
                        let btn = egui::Button::new(
                            RichText::new(mode.label())
                                .color(if active {
                                    p.fg_on_accent
                                } else {
                                    p.fg_secondary
                                })
                                .size(11.0),
                        )
                        .fill(if active {
                            p.accent_primary
                        } else {
                            p.bg_card
                        })
                        .small();
                        if ui
                            .add(btn)
                            .on_hover_text(mode.description())
                            .clicked()
                            && startup_resume != *mode
                        {
                            action = ResumeDialogAction::SetStartupResume(*mode);
                        }
                    }
                    ui.label(RichText::new("On startup:").color(p.fg_muted).size(11.0));
                });
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.small_button("Select all").clicked() {
                    for row in &state.rows {
                        state.selected.insert(row.pane_id.clone(), true);
                    }
                }
                if ui.small_button("Select none").clicked() {
                    for row in &state.rows {
                        state.selected.insert(row.pane_id.clone(), false);
                    }
                }
                ui.label(
                    RichText::new(format!("{selected_count} of {total_count} selected"))
                        .color(p.fg_dim)
                        .small(),
                );
            });

            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("aqro_resume_dialog_rows_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("aqro_resume_dialog_table")
                                .num_columns(7)
                                .striped(true)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    for hdr in [
                                        "Pick",
                                        "Name",
                                        "Agent",
                                        "Account",
                                        "Branch",
                                        "Last active",
                                        "Resume type",
                                    ] {
                                        ui.label(
                                            RichText::new(hdr)
                                                .color(p.fg_dim)
                                                .monospace()
                                                .size(11.0)
                                                .strong(),
                                        );
                                    }
                                    ui.end_row();

                                    for row in &state.rows {
                                        let checked = state
                                            .selected
                                            .entry(row.pane_id.clone())
                                            .or_insert(true);
                                        ui.checkbox(checked, "");

                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            if let Some(cidx) = row.color_idx {
                                                let (dot_r, _) = ui.allocate_exact_size(
                                                    egui::vec2(8.0, 8.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    dot_r.center(),
                                                    3.5,
                                                    crew_color(cidx),
                                                );
                                            }
                                            ui.label(
                                                RichText::new(truncate_cell(&row.display_name, 20))
                                                    .color(p.fg_primary)
                                                    .size(12.0)
                                                    .strong(),
                                            );
                                            if let Some(ref handle) = row.role_alias {
                                                ui.label(
                                                    RichText::new(truncate_cell(handle, 18))
                                                        .color(p.fg_muted)
                                                        .monospace()
                                                        .size(10.5),
                                                );
                                            }
                                        });

                                        ui.label(
                                            RichText::new(row.agent.short_badge())
                                                .color(p.fg_secondary)
                                                .monospace()
                                                .size(11.0),
                                        );

                                        ui.label(
                                            RichText::new(truncate_cell(&row.account_alias, 14))
                                                .color(p.fg_secondary)
                                                .size(11.5),
                                        );

                                        ui.label(
                                            RichText::new(truncate_cell(&row.branch, 18))
                                                .color(p.fg_muted)
                                                .monospace()
                                                .size(11.0),
                                        );

                                        ui.label(
                                            RichText::new(format_last_active(
                                                row.last_active_at,
                                                now_secs,
                                            ))
                                            .color(p.fg_muted)
                                            .size(11.5),
                                        );

                                        let (badge_col, badge_bg) = match row.resume_kind {
                                            ResumeKind::Exact => (
                                                p.status_done,
                                                with_alpha(p.status_done, 24),
                                            ),
                                            ResumeKind::Latest => (
                                                p.accent_primary,
                                                with_alpha(p.accent_primary, 24),
                                            ),
                                            ResumeKind::Fresh => (
                                                p.fg_muted,
                                                with_alpha(p.fg_muted, 20),
                                            ),
                                        };
                                        egui::Frame::new()
                                            .fill(badge_bg)
                                            .stroke(Stroke::new(1.0, with_alpha(badge_col, 110)))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(row.resume_kind.badge_label())
                                                        .color(badge_col)
                                                        .monospace()
                                                        .size(10.5)
                                                        .strong(),
                                                );
                                            });

                                        ui.end_row();
                                    }
                                });
                        });
                });

            ui.separator();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui
                    .add(
                        egui::Button::new(RichText::new("Keep dormant").color(p.fg_secondary))
                            .stroke(Stroke::new(1.0, border_muted())),
                    )
                    .on_hover_text("Close dialog and leave all sessions dormant")
                    .clicked()
                {
                    action = ResumeDialogAction::KeepDormant;
                    close_win = true;
                }

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Start fresh (clears)").color(p.status_error),
                        )
                        .stroke(Stroke::new(1.0, with_alpha(p.status_error, 120))),
                    )
                    .on_hover_text("Clear restored dormant panes and start with a clean workspace")
                    .clicked()
                {
                    action = ResumeDialogAction::StartFreshClear;
                    close_win = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    let all_btn = egui::Button::new(
                        RichText::new(format!("Resume all ({total_count})"))
                            .color(p.fg_on_accent)
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui
                        .add(all_btn)
                        .on_hover_text("Wake all dormant panes (staggered 1 every 250ms)")
                        .clicked()
                    {
                        action = ResumeDialogAction::ResumeAll(state.all_pane_ids());
                        close_win = true;
                    }

                    let sel_btn = egui::Button::new(
                        RichText::new(format!("Resume selected ({selected_count})"))
                            .color(p.fg_primary)
                            .strong(),
                    )
                    .stroke(Stroke::new(1.0, border_muted()));
                    if ui
                        .add_enabled(selected_count > 0, sel_btn)
                        .on_hover_text("Wake checked panes (staggered 1 every 250ms)")
                        .clicked()
                    {
                        action = ResumeDialogAction::ResumeSelected(state.selected_pane_ids());
                        close_win = true;
                    }
                });
            });
        });

    if !open || close_win {
        state.open = false;
        if matches!(action, ResumeDialogAction::None) {
            action = ResumeDialogAction::KeepDormant;
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ExecutionPolicy, NativeSessionRef, PaneRect};

    fn sample_dormant_pane(
        id: &str,
        agent: AgentType,
        native: Option<NativeSessionRef>,
    ) -> PaneState {
        PaneState {
            id: id.to_string(),
            session_id: String::new(),
            agent,
            title: agent.short_badge().to_string(),
            profile_id: Some("prof-1".to_string()),
            profile_alias: Some("work".to_string()),
            worktree_branch: Some("feat/crew".to_string()),
            cwd: ".".to_string(),
            args: Vec::new(),
            is_maximized: false,
            is_floating: false,
            floating_rect: PaneRect {
                x: 0.0,
                y: 0.0,
                width: 400.0,
                height: 300.0,
            },
            z_index: 100,
            font_size: 13.0,
            lifecycle: PaneLifecycle::Dormant {
                last_exit: Some(0),
                snapshot_lines: Vec::new(),
            },
            policy: ExecutionPolicy::Guarded,
            base_branch: Some("main".to_string()),
            role_alias: Some(format!("@{id}")),
            custom_title: Some(format!("Agent {id}")),
            color_idx: Some(1),
            native,
            last_active_at: Some(1_700_000_000),
        }
    }

    #[test]
    fn classify_resume_kind_reflects_exact_latest_and_fresh() {
        let exact_claude = sample_dormant_pane(
            "p1",
            AgentType::Claude,
            Some(NativeSessionRef {
                id: "11111111-1111-4111-8111-111111111111".to_string(),
                exact: true,
                profile_id: Some("prof-1".into()),
                captured_at: 1_700_000_000,
            }),
        );
        assert_eq!(classify_resume_kind(&exact_claude), ResumeKind::Exact);
        assert_eq!(ResumeKind::Exact.badge_label(), "✓ exact");

        let latest_claude = sample_dormant_pane("p2", AgentType::Claude, None);
        assert_eq!(classify_resume_kind(&latest_claude), ResumeKind::Latest);
        assert_eq!(ResumeKind::Latest.badge_label(), "~ latest");

        let fresh_hermes = sample_dormant_pane("p3", AgentType::Hermes, None);
        assert_eq!(classify_resume_kind(&fresh_hermes), ResumeKind::Fresh);
        assert_eq!(ResumeKind::Fresh.badge_label(), "✗ fresh");

        let fresh_shell = sample_dormant_pane("p4", AgentType::Custom, None);
        assert_eq!(classify_resume_kind(&fresh_shell), ResumeKind::Fresh);
    }

    #[test]
    fn format_last_active_formats_relative_buckets() {
        assert_eq!(format_last_active(None, 1_700_000_000), "—");
        assert_eq!(format_last_active(Some(0), 1_700_000_000), "—");
        assert_eq!(format_last_active(Some(1_699_999_970), 1_700_000_000), "just now");
        assert_eq!(format_last_active(Some(1_699_999_700), 1_700_000_000), "5m ago");
        assert_eq!(format_last_active(Some(1_699_992_800), 1_700_000_000), "2h ago");
        assert_eq!(format_last_active(Some(1_699_800_000), 1_700_000_000), "2d ago");
    }

    #[test]
    fn resume_dialog_from_workspaces_collects_dormant_only_and_renders() {
        let mut panes = HashMap::new();
        panes.insert(
            "p1".to_string(),
            sample_dormant_pane(
                "p1",
                AgentType::Claude,
                Some(NativeSessionRef {
                    id: "11111111-1111-4111-8111-111111111111".to_string(),
                    exact: true,
                    profile_id: None,
                    captured_at: 1_700_000_000,
                }),
            ),
        );
        let mut live_pane = sample_dormant_pane("p2", AgentType::Codex, None);
        live_pane.lifecycle = PaneLifecycle::Live;
        panes.insert("p2".to_string(), live_pane);

        let ws = Workspace {
            id: "ws-1".into(),
            name: "1: Main".into(),
            layout: None,
            panes,
            active_pane_id: Some("p1".into()),
        };

        let mut dlg = ResumeDialogState::from_workspaces(&[ws]);
        assert_eq!(dlg.rows.len(), 1);
        assert_eq!(dlg.rows[0].pane_id, "p1");
        assert_eq!(dlg.rows[0].resume_kind, ResumeKind::Exact);
        assert_eq!(dlg.selected_pane_ids(), vec!["p1".to_string()]);

        dlg.open = true;
        let ctx = Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut act = ResumeDialogAction::None;
        let _ = ctx.run(raw, |ctx| {
            act = render_resume_dialog(ctx, &mut dlg, StartupResume::Ask);
        });
        assert_eq!(act, ResumeDialogAction::None);
        assert!(dlg.open);
    }
}
