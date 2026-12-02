//! F1: Inline popup for renaming a pane's display name, `@handle`, and color swatch.

use egui::{
    Align2, Context, CornerRadius, CursorIcon, Key, Modifiers, Order, RichText, Sense, Stroke,
    Vec2,
};

use crate::crew::identity::{
    collect_workspace_identities, ensure_unique, handle_from_name, normalize_handle_display,
    pane_display_name, validate_and_prepare_rename,
};
use crate::theme::{border_subtle, crew_palette_colors, paint_focus_ring, palette, CREW_PALETTE_LEN};
use crate::types::{PaneState, Workspace};

#[derive(Default, Clone, Debug)]
pub struct RenamePopupState {
    pub open: bool,
    pub pane_id: String,
    pub name: String,
    pub handle: String,
    pub handle_edited: bool,
    pub color_idx: u8,
    pub error: Option<String>,
    pub request_focus: bool,
}

impl RenamePopupState {
    pub fn open_for_pane(&mut self, pane: &PaneState) {
        let current_name = pane_display_name(pane).to_string();
        let auto_handle = handle_from_name(&current_name);
        let current_handle = pane
            .role_alias
            .as_deref()
            .and_then(normalize_handle_display)
            .unwrap_or_else(|| auto_handle.clone());
        let handle_edited = current_handle != auto_handle
            && !current_handle.starts_with(&format!("{auto_handle}-"));

        self.open = true;
        self.pane_id = pane.id.clone();
        self.name = current_name;
        self.handle = current_handle;
        self.handle_edited = handle_edited;
        self.color_idx = pane.color_idx.unwrap_or(0) % (CREW_PALETTE_LEN as u8);
        self.error = None;
        self.request_focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.error = None;
        self.request_focus = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameAction {
    None,
    Save {
        pane_id: String,
        name: String,
        handle: String,
        color_idx: u8,
    },
    Cancel,
}

pub fn render_rename_popup(
    ctx: &Context,
    state: &mut RenamePopupState,
    workspaces: &[Workspace],
) -> RenameAction {
    if !state.open {
        return RenameAction::None;
    }

    let esc_pressed = !ctx.memory(|m| m.any_popup_open())
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if esc_pressed {
        state.close();
        return RenameAction::Cancel;
    }

    let enter_pressed = !ctx.memory(|m| m.any_popup_open())
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));

    let p = palette();
    let mut open = state.open;
    let mut close_win = false;
    let mut save_requested = enter_pressed;
    let mut action = RenameAction::None;

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(300.0);
    let win_w = 360.0_f32.min(max_w);

    egui::Window::new("Rename Agent Pane")
        .id(egui::Id::new("aqro_rename_pane_popup"))
        .open(&mut open)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .fixed_size([win_w, 0.0])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;

            ui.label(
                RichText::new("Name")
                    .color(p.fg_secondary)
                    .monospace()
                    .size(11.5),
            );
            let name_resp = ui.add(
                egui::TextEdit::singleline(&mut state.name)
                    .id(egui::Id::new("aqro_rename_name_input"))
                    .desired_width(f32::INFINITY)
                    .return_key(None)
                    .hint_text("e.g. Builder, Code Reviewer"),
            );
            if state.request_focus {
                name_resp.request_focus();
                state.request_focus = false;
            }
            if name_resp.changed() {
                state.error = None;
                if !state.handle_edited {
                    let (_, other_handles) =
                        collect_workspace_identities(workspaces, Some(&state.pane_id));
                    state.handle = ensure_unique(&handle_from_name(&state.name), &other_handles);
                }
            }

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Handle")
                        .color(p.fg_secondary)
                        .monospace()
                        .size(11.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = if state.handle_edited {
                        "custom"
                    } else {
                        "auto-follows name"
                    };
                    ui.label(RichText::new(hint).color(p.fg_dim).small());
                });
            });
            let handle_resp = ui.add(
                egui::TextEdit::singleline(&mut state.handle)
                    .id(egui::Id::new("aqro_rename_handle_input"))
                    .desired_width(f32::INFINITY)
                    .return_key(None)
                    .hint_text("@builder"),
            );
            if handle_resp.changed() {
                state.handle_edited = true;
                state.error = None;
            }

            ui.label(
                RichText::new("Color")
                    .color(p.fg_secondary)
                    .monospace()
                    .size(11.5),
            );
            let swatches = crew_palette_colors(&p);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (idx, swatch_col) in swatches.iter().enumerate() {
                    let selected = state.color_idx as usize == idx;
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    paint_focus_ring(ui, rect, 6, &resp);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let stroke = if selected {
                        Stroke::new(2.0, p.fg_primary)
                    } else if resp.hovered() {
                        Stroke::new(1.5, p.fg_secondary)
                    } else {
                        Stroke::new(1.0, border_subtle())
                    };
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(6),
                        *swatch_col,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    if selected {
                        let dot_col = if p.is_light {
                            p.fg_primary
                        } else {
                            p.bg_base
                        };
                        ui.painter().circle_filled(rect.center(), 3.2, dot_col);
                    }
                    if resp.clicked() {
                        state.color_idx = idx as u8;
                    }
                }
            });

            if let Some(ref err) = state.error {
                ui.label(RichText::new(err).color(p.status_error).small());
            }

            ui.add_space(2.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_win = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_btn = egui::Button::new(
                        RichText::new("Save")
                            .color(p.fg_on_accent)
                            .monospace()
                            .strong(),
                    )
                    .fill(p.accent_primary);
                    if ui.add(save_btn).clicked() {
                        save_requested = true;
                    }
                });
            });
        });

    if save_requested {
        match validate_and_prepare_rename(
            workspaces,
            &state.pane_id,
            &state.name,
            &state.handle,
            state.handle_edited,
        ) {
            Ok((valid_name, valid_handle)) => {
                state.close();
                return RenameAction::Save {
                    pane_id: state.pane_id.clone(),
                    name: valid_name,
                    handle: valid_handle,
                    color_idx: state.color_idx,
                };
            }
            Err(err) => {
                state.error = Some(err);
                open = true;
            }
        }
    }

    if !open || close_win {
        state.close();
        if matches!(action, RenameAction::None) {
            action = RenameAction::Cancel;
        }
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AgentType, ExecutionPolicy, PaneLifecycle, PaneRect};
    use std::collections::HashMap;

    fn sample_pane(id: &str, name: &str, handle: &str, color_idx: u8) -> PaneState {
        PaneState {
            id: id.to_string(),
            session_id: format!("s-{id}"),
            agent: AgentType::Claude,
            title: "CLAUDE".to_string(),
            profile_id: None,
            profile_alias: None,
            worktree_branch: None,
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
            lifecycle: PaneLifecycle::Live,
            policy: ExecutionPolicy::Guarded,
            base_branch: None,
            role_alias: Some(handle.to_string()),
            custom_title: Some(name.to_string()),
            color_idx: Some(color_idx),
            native: None,
            last_active_at: None,
        }
    }

    fn step_popup(
        ctx: &Context,
        state: &mut RenamePopupState,
        workspaces: &[Workspace],
        events: Vec<egui::Event>,
    ) -> RenameAction {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1024.0, 768.0),
            )),
            events,
            ..Default::default()
        };
        raw.focused = true;
        let mut out = RenameAction::None;
        let _ = ctx.run(raw, |ctx| {
            out = render_rename_popup(ctx, state, workspaces);
        });
        out
    }

    #[test]
    fn rename_popup_auto_follows_until_edited_saves_on_enter_and_cancels_on_esc() {
        let mut panes = HashMap::new();
        panes.insert("p1".to_string(), sample_pane("p1", "Claude 1", "@claude-1", 0));
        panes.insert("p2".to_string(), sample_pane("p2", "Builder", "@builder", 1));
        let workspaces = vec![Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: None,
            panes,
            active_pane_id: Some("p1".to_string()),
        }];

        let ctx = Context::default();
        let mut state = RenamePopupState::default();
        state.open_for_pane(&workspaces[0].panes["p1"]);
        assert!(state.open);
        assert!(!state.handle_edited);

        // First frame focuses Name input
        let _ = step_popup(&ctx, &mut state, &workspaces, vec![]);

        // Esc cancels without saving
        let cancel_act = step_popup(
            &ctx,
            &mut state,
            &workspaces,
            vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(cancel_act, RenameAction::Cancel);
        assert!(!state.open);

        // Reopen, replace Name with "Builder" -> Handle auto-follows to "@builder-2" (since @builder is taken)
        state.open_for_pane(&workspaces[0].panes["p1"]);
        let _ = step_popup(&ctx, &mut state, &workspaces, vec![]);
        let _ = step_popup(
            &ctx,
            &mut state,
            &workspaces,
            vec![
                egui::Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL | Modifiers::COMMAND,
                },
                egui::Event::Key {
                    key: Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::Text("Builder".into()),
            ],
        );
        assert_eq!(state.name, "Builder");
        assert_eq!(state.handle, "@builder-2");
        assert!(!state.handle_edited);

        // Press Enter -> saves
        let save_act = step_popup(
            &ctx,
            &mut state,
            &workspaces,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            save_act,
            RenameAction::Save {
                pane_id: "p1".to_string(),
                name: "Builder".to_string(),
                handle: "@builder-2".to_string(),
                color_idx: 0,
            }
        );
        assert!(!state.open);
    }

    #[test]
    fn rename_popup_refuses_reserved_handles_with_inline_error() {
        let mut panes = HashMap::new();
        panes.insert("p1".to_string(), sample_pane("p1", "Claude 1", "@claude-1", 0));
        let workspaces = vec![Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: None,
            panes,
            active_pane_id: Some("p1".to_string()),
        }];

        let ctx = Context::default();
        let mut state = RenamePopupState::default();
        state.open_for_pane(&workspaces[0].panes["p1"]);
        state.handle = "@all".to_string();
        state.handle_edited = true;

        let act = step_popup(
            &ctx,
            &mut state,
            &workspaces,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(act, RenameAction::None);
        assert!(state.open, "popup must stay open on validation error");
        assert!(state.error.as_deref().is_some_and(|e| e.contains("reserved")));
    }
}
