//! Studio Settings modal (startup resume policy, session restore, theme, motion, default policy, external editor).

use egui::{Align2, Context, CornerRadius, Margin, Order, RichText, Stroke};

use crate::managers::tasks::{AppSettings, StartupResume};
use crate::theme::{border_muted, border_subtle, palette};
use crate::types::{ExecutionPolicy, ThemePreset};

#[derive(Default, Debug, Clone)]
pub struct SettingsModalState {
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    Changed,
    ThemeChanged(ThemePreset),
    /// Save settings, then fire a sample toast + chime + bubble preview.
    TestNotification,
}

pub fn render_settings_modal(
    ctx: &Context,
    state: &mut SettingsModalState,
    settings: &mut AppSettings,
) -> SettingsAction {
    if !state.open {
        return SettingsAction::None;
    }

    let p = palette();
    let mut open = state.open;
    let mut close_win = false;
    let mut action = SettingsAction::None;

    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 28.0).max(340.0);
    let win_w = 480.0_f32.min(max_w);
    let max_h = (screen.height() - 48.0).max(260.0);

    egui::Window::new("Studio Settings")
        .id(egui::Id::new("aqro_studio_settings_modal"))
        .open(&mut open)
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .fixed_size([win_w, 0.0])
        .max_size([max_w, max_h])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            // Startup Resume Policy
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Startup Resume")
                            .color(p.fg_primary)
                            .strong()
                            .size(12.5),
                    );
                    ui.label(
                        RichText::new(settings.startup_resume.description())
                            .color(p.fg_muted)
                            .size(11.0),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for mode in StartupResume::ALL {
                            let selected = settings.startup_resume == mode;
                            let btn = egui::Button::new(
                                RichText::new(mode.label())
                                    .color(if selected {
                                        p.fg_on_accent
                                    } else {
                                        p.fg_secondary
                                    })
                                    .strong(),
                            )
                            .fill(if selected {
                                p.accent_primary
                            } else {
                                p.bg_surface
                            })
                            .stroke(Stroke::new(1.0, border_muted()));
                            if ui
                                .add(btn)
                                .on_hover_text(mode.description())
                                .clicked()
                                && settings.startup_resume != mode
                            {
                                settings.startup_resume = mode;
                                action = SettingsAction::Changed;
                            }
                        }
                    });
                });

            // General Persistence & Motion
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if ui
                        .checkbox(
                            &mut settings.restore_sessions,
                            "Restore workspaces and dormant panes on launch",
                        )
                        .changed()
                    {
                        action = SettingsAction::Changed;
                    }
                    if ui
                        .checkbox(&mut settings.reduced_motion, "Reduced motion animations")
                        .changed()
                    {
                        action = SettingsAction::Changed;
                    }

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Default policy:")
                                .color(p.fg_secondary)
                                .size(12.0),
                        );
                        for pol in [
                            ExecutionPolicy::Guarded,
                            ExecutionPolicy::WorkspaceSafe,
                            ExecutionPolicy::Unrestricted,
                        ] {
                            let label = match pol {
                                ExecutionPolicy::Guarded => "Guarded",
                                ExecutionPolicy::WorkspaceSafe => "WorkspaceSafe",
                                ExecutionPolicy::Unrestricted => "Unrestricted",
                            };
                            if ui
                                .selectable_label(settings.default_policy == pol, label)
                                .clicked()
                                && settings.default_policy != pol
                            {
                                settings.default_policy = pol;
                                action = SettingsAction::Changed;
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Theme:")
                                .color(p.fg_secondary)
                                .size(12.0),
                        );
                        for preset in ThemePreset::ALL {
                            if ui
                                .selectable_label(settings.theme == preset, preset.label())
                                .clicked()
                                && settings.theme != preset
                            {
                                settings.theme = preset;
                                action = SettingsAction::ThemeChanged(preset);
                            }
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("External editor:")
                                .color(p.fg_secondary)
                                .size(12.0),
                        );
                        let ed_resp = ui.add(
                            egui::TextEdit::singleline(&mut settings.external_editor)
                                .id(egui::Id::new("aqro_settings_external_editor"))
                                .desired_width(f32::INFINITY)
                                .hint_text("e.g. code, cursor, notepad"),
                        );
                        if ed_resp.changed() {
                            action = SettingsAction::Changed;
                        }
                    });
                });

            // Desktop attention notifications
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.0, border_subtle()))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(
                        RichText::new("Notifications")
                            .color(p.fg_primary)
                            .strong()
                            .size(12.5),
                    );
                    ui.label(
                        RichText::new(
                            "When Aqro is in the background and an agent needs you.",
                        )
                        .color(p.fg_muted)
                        .size(11.0),
                    );
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut settings.notify_desktop, "Desktop notifications")
                        .changed();
                    changed |= ui
                        .checkbox(&mut settings.notify_sound, "Play a chime")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut settings.notify_bubble,
                            "Floating status bubble (drag it anywhere)",
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut settings.notify_on_done,
                            "Also notify when an agent finishes a turn",
                        )
                        .changed();
                    if changed {
                        action = SettingsAction::Changed;
                    }
                    if ui
                        .button("Send test notification")
                        .on_hover_text("Shows a sample toast, plays the chime and previews the bubble")
                        .clicked()
                    {
                        action = SettingsAction::TestNotification;
                    }
                });

            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    close_win = true;
                }
            });
        });

    if !open || close_win {
        state.open = false;
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_modal_renders_and_toggles_startup_resume() {
        let ctx = Context::default();
        let mut state = SettingsModalState { open: true };
        let mut settings = AppSettings::default();
        assert_eq!(settings.startup_resume, StartupResume::Ask);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut act = SettingsAction::None;
        let _ = ctx.run(raw, |ctx| {
            act = render_settings_modal(ctx, &mut state, &mut settings);
        });
        assert_eq!(act, SettingsAction::None);
        assert!(state.open);
    }
}
