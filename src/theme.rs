use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2,
    Rect, Stroke, StrokeKind, Style, TextStyle, Vec2, Visuals,
};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::types::ThemePreset;

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub is_light: bool,
    pub bg_terminal: Color32,
    pub bg_base: Color32,
    pub bg_surface: Color32,
    pub bg_card: Color32,
    pub bg_hover: Color32,
    pub bg_elevated: Color32,
    pub accent_primary: Color32,
    pub accent_bright: Color32,
    pub accent_secondary: Color32,
    pub status_working: Color32,
    pub status_needs_you: Color32,
    pub status_done: Color32,
    pub status_error: Color32,
    pub fg_primary: Color32,
    pub fg_secondary: Color32,
    pub fg_muted: Color32,
    pub fg_dim: Color32,
    pub border_subtle: Color32,
    pub specular_hairline: Color32,
    pub scrim_color: Color32,
    pub fg_on_accent: Color32,
    pub diff_added_bg: Color32,
    pub diff_removed_bg: Color32,
    pub diff_added_word_bg: Color32,
    pub diff_removed_word_bg: Color32,
    pub ansi_bright: [Color32; 8],
}

/// Aqro Reserve — Warm Espresso Dark Material + Champagne Gold (WCAG AA calibrated)
pub const PALETTE_AQRO_RESERVE: ThemePalette = ThemePalette {
    is_light: false,
    bg_terminal: Color32::from_rgb(0x0B, 0x09, 0x07),
    bg_base: Color32::from_rgb(0x11, 0x0D, 0x0A),
    bg_surface: Color32::from_rgb(0x18, 0x13, 0x10),
    bg_card: Color32::from_rgb(0x21, 0x1A, 0x15),
    bg_hover: Color32::from_rgb(0x2B, 0x22, 0x1C),
    bg_elevated: Color32::from_rgb(0x35, 0x2A, 0x22),
    accent_primary: Color32::from_rgb(0xD8, 0xB4, 0x42),
    accent_bright: Color32::from_rgb(0xF0, 0xCF, 0x68),
    accent_secondary: Color32::from_rgb(0xC9, 0x9B, 0x74),
    status_working: Color32::from_rgb(0x7C, 0xC4, 0x68),
    status_needs_you: Color32::from_rgb(0xF2, 0xAE, 0x3D),
    status_done: Color32::from_rgb(0x64, 0xAA, 0xE6),
    status_error: Color32::from_rgb(0xE5, 0x5C, 0x6C),
    fg_primary: Color32::from_rgb(0xF4, 0xEC, 0xE2),
    fg_secondary: Color32::from_rgb(0xCB, 0xBF, 0xB2),
    fg_muted: Color32::from_rgb(0xA4, 0x97, 0x8A),
    fg_dim: Color32::from_rgb(0x90, 0x83, 0x76),
    border_subtle: Color32::from_rgba_premultiplied(18, 18, 18, 18),
    specular_hairline: Color32::from_rgba_premultiplied(22, 22, 22, 22),
    scrim_color: Color32::from_black_alpha(128),
    fg_on_accent: Color32::from_rgb(0x11, 0x0D, 0x0A),
    diff_added_bg: Color32::from_rgb(0x14, 0x28, 0x1B),
    diff_removed_bg: Color32::from_rgb(0x2C, 0x15, 0x19),
    diff_added_word_bg: Color32::from_rgb(0x1E, 0x42, 0x2A),
    diff_removed_word_bg: Color32::from_rgb(0x4A, 0x20, 0x28),
    ansi_bright: [
        Color32::from_rgb(0x90, 0x83, 0x76),
        Color32::from_rgb(0xEB, 0x74, 0x7E),
        Color32::from_rgb(0x9E, 0xCC, 0x7E),
        Color32::from_rgb(0xF0, 0xCF, 0x68),
        Color32::from_rgb(0x82, 0xBE, 0xFF),
        Color32::from_rgb(0xCF, 0x84, 0xE6),
        Color32::from_rgb(0x78, 0xDE, 0xDB),
        Color32::from_rgb(0xF4, 0xEC, 0xE2),
    ],
};

/// Apple Pro Graphite — Neutral macOS Dark Material + Electric System Blue (WCAG AA calibrated)
pub const PALETTE_APPLE_GRAPHITE: ThemePalette = ThemePalette {
    is_light: false,
    bg_terminal: Color32::from_rgb(0x09, 0x0A, 0x0D),
    bg_base: Color32::from_rgb(0x0E, 0x10, 0x14),
    bg_surface: Color32::from_rgb(0x15, 0x18, 0x1E),
    bg_card: Color32::from_rgb(0x1D, 0x21, 0x29),
    bg_hover: Color32::from_rgb(0x26, 0x2B, 0x36),
    bg_elevated: Color32::from_rgb(0x30, 0x36, 0x44),
    accent_primary: Color32::from_rgb(0x52, 0xA8, 0xFF),
    accent_bright: Color32::from_rgb(0x80, 0xC2, 0xFF),
    accent_secondary: Color32::from_rgb(0xB4, 0xB8, 0xC5),
    status_working: Color32::from_rgb(0x36, 0xDB, 0x52),
    status_needs_you: Color32::from_rgb(0xFF, 0xAA, 0x1D),
    status_done: Color32::from_rgb(0x64, 0xD2, 0xFF),
    status_error: Color32::from_rgb(0xFF, 0x5C, 0x52),
    fg_primary: Color32::from_rgb(0xF5, 0xF6, 0xFA),
    fg_secondary: Color32::from_rgb(0xC4, 0xC6, 0xCE),
    fg_muted: Color32::from_rgb(0x96, 0x9A, 0xA6),
    fg_dim: Color32::from_rgb(0x85, 0x8A, 0x96),
    border_subtle: Color32::from_rgba_premultiplied(18, 18, 18, 18),
    specular_hairline: Color32::from_rgba_premultiplied(22, 22, 22, 22),
    scrim_color: Color32::from_black_alpha(128),
    fg_on_accent: Color32::from_rgb(0x09, 0x0A, 0x0D),
    diff_added_bg: Color32::from_rgb(0x11, 0x27, 0x1C),
    diff_removed_bg: Color32::from_rgb(0x2A, 0x14, 0x1A),
    diff_added_word_bg: Color32::from_rgb(0x1A, 0x40, 0x2B),
    diff_removed_word_bg: Color32::from_rgb(0x49, 0x1E, 0x28),
    ansi_bright: [
        Color32::from_rgb(0x85, 0x8A, 0x96),
        Color32::from_rgb(0xEB, 0x74, 0x7E),
        Color32::from_rgb(0x9E, 0xCC, 0x7E),
        Color32::from_rgb(0x80, 0xC2, 0xFF),
        Color32::from_rgb(0x82, 0xBE, 0xFF),
        Color32::from_rgb(0xCF, 0x84, 0xE6),
        Color32::from_rgb(0x78, 0xDE, 0xDB),
        Color32::from_rgb(0xF5, 0xF6, 0xFA),
    ],
};

/// Bridge Midnight — Deep Slate-Indigo + Crisp Violet-Cyan (WCAG AA calibrated)
pub const PALETTE_BRIDGE_MIDNIGHT: ThemePalette = ThemePalette {
    is_light: false,
    bg_terminal: Color32::from_rgb(0x07, 0x0A, 0x12),
    bg_base: Color32::from_rgb(0x0B, 0x10, 0x1B),
    bg_surface: Color32::from_rgb(0x11, 0x18, 0x27),
    bg_card: Color32::from_rgb(0x18, 0x22, 0x35),
    bg_hover: Color32::from_rgb(0x21, 0x2E, 0x46),
    bg_elevated: Color32::from_rgb(0x2B, 0x3B, 0x59),
    accent_primary: Color32::from_rgb(0x8B, 0x95, 0xFA),
    accent_bright: Color32::from_rgb(0xB0, 0xBE, 0xFE),
    accent_secondary: Color32::from_rgb(0x47, 0xC4, 0xFB),
    status_working: Color32::from_rgb(0x38, 0xDB, 0xA0),
    status_needs_you: Color32::from_rgb(0xFB, 0xBF, 0x24),
    status_done: Color32::from_rgb(0x68, 0xAE, 0xFC),
    status_error: Color32::from_rgb(0xF9, 0x75, 0x75),
    fg_primary: Color32::from_rgb(0xF1, 0xF5, 0xF9),
    fg_secondary: Color32::from_rgb(0xCB, 0xD5, 0xE1),
    fg_muted: Color32::from_rgb(0x94, 0xA3, 0xB8),
    fg_dim: Color32::from_rgb(0x7E, 0x8F, 0xA7),
    border_subtle: Color32::from_rgba_premultiplied(18, 18, 18, 18),
    specular_hairline: Color32::from_rgba_premultiplied(22, 22, 22, 22),
    scrim_color: Color32::from_black_alpha(128),
    fg_on_accent: Color32::from_rgb(0x07, 0x0A, 0x12),
    diff_added_bg: Color32::from_rgb(0x0F, 0x26, 0x22),
    diff_removed_bg: Color32::from_rgb(0x29, 0x14, 0x1F),
    diff_added_word_bg: Color32::from_rgb(0x18, 0x3E, 0x35),
    diff_removed_word_bg: Color32::from_rgb(0x47, 0x1E, 0x30),
    ansi_bright: [
        Color32::from_rgb(0x7E, 0x8F, 0xA7),
        Color32::from_rgb(0xEB, 0x74, 0x7E),
        Color32::from_rgb(0x9E, 0xCC, 0x7E),
        Color32::from_rgb(0xB0, 0xBE, 0xFE),
        Color32::from_rgb(0x82, 0xBE, 0xFF),
        Color32::from_rgb(0xCF, 0x84, 0xE6),
        Color32::from_rgb(0x78, 0xDE, 0xDB),
        Color32::from_rgb(0xF1, 0xF5, 0xF9),
    ],
};

/// Aqro Daylight — Warm Stone Light Studio + Light-Safe Dark ANSI Ink (WCAG AA calibrated)
pub const PALETTE_AQRO_DAYLIGHT: ThemePalette = ThemePalette {
    is_light: true,
    bg_terminal: Color32::from_rgb(0xFA, 0xF8, 0xF4),
    bg_base: Color32::from_rgb(0xF4, 0xF0, 0xE8),
    bg_surface: Color32::from_rgb(0xEB, 0xE5, 0xDA),
    bg_card: Color32::from_rgb(0xFD, 0xFC, 0xF9),
    bg_hover: Color32::from_rgb(0xE2, 0xDB, 0xCF),
    bg_elevated: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    accent_primary: Color32::from_rgb(0x7A, 0x54, 0x00),
    accent_bright: Color32::from_rgb(0x58, 0x3B, 0x00),
    accent_secondary: Color32::from_rgb(0x6E, 0x47, 0x2B),
    status_working: Color32::from_rgb(0x16, 0x6A, 0x32),
    status_needs_you: Color32::from_rgb(0x8C, 0x4E, 0x00),
    status_done: Color32::from_rgb(0x14, 0x52, 0x9E),
    status_error: Color32::from_rgb(0xB0, 0x1E, 0x2B),
    fg_primary: Color32::from_rgb(0x16, 0x13, 0x10),
    fg_secondary: Color32::from_rgb(0x32, 0x2C, 0x26),
    fg_muted: Color32::from_rgb(0x52, 0x4A, 0x40),
    fg_dim: Color32::from_rgb(0x5E, 0x55, 0x4A),
    border_subtle: Color32::from_rgba_premultiplied(3, 3, 2, 30),
    specular_hairline: Color32::from_rgba_premultiplied(190, 190, 190, 190),
    scrim_color: Color32::from_rgba_premultiplied(6, 5, 4, 72),
    fg_on_accent: Color32::from_rgb(0xFF, 0xFD, 0xF8),
    diff_added_bg: Color32::from_rgb(0xE4, 0xF4, 0xE8),
    diff_removed_bg: Color32::from_rgb(0xFA, 0xE5, 0xE7),
    diff_added_word_bg: Color32::from_rgb(0xC4, 0xE7, 0xCD),
    diff_removed_word_bg: Color32::from_rgb(0xF2, 0xC4, 0xC9),
    ansi_bright: [
        Color32::from_rgb(0x5E, 0x55, 0x4A),
        Color32::from_rgb(0x9C, 0x1A, 0x26),
        Color32::from_rgb(0x14, 0x5E, 0x2C),
        Color32::from_rgb(0x58, 0x3B, 0x00),
        Color32::from_rgb(0x10, 0x42, 0x87),
        Color32::from_rgb(0x6E, 0x1B, 0x80),
        Color32::from_rgb(0x0C, 0x5A, 0x5E),
        Color32::from_rgb(0x16, 0x13, 0x10),
    ],
};

/// High Contrast Dark — WCAG AAA (>= 7:1) Pure Clarity Studio
pub const PALETTE_HIGH_CONTRAST_DARK: ThemePalette = ThemePalette {
    is_light: false,
    bg_terminal: Color32::from_rgb(0x00, 0x00, 0x00),
    bg_base: Color32::from_rgb(0x05, 0x05, 0x07),
    bg_surface: Color32::from_rgb(0x0C, 0x0D, 0x12),
    bg_card: Color32::from_rgb(0x14, 0x16, 0x1E),
    bg_hover: Color32::from_rgb(0x1E, 0x22, 0x2E),
    bg_elevated: Color32::from_rgb(0x28, 0x2D, 0x3C),
    accent_primary: Color32::from_rgb(0xFF, 0xD4, 0x47),
    accent_bright: Color32::from_rgb(0xFF, 0xEA, 0x8A),
    accent_secondary: Color32::from_rgb(0x70, 0xE0, 0xFF),
    status_working: Color32::from_rgb(0x5E, 0xEB, 0x7A),
    status_needs_you: Color32::from_rgb(0xFF, 0xC2, 0x33),
    status_done: Color32::from_rgb(0x70, 0xC8, 0xFF),
    status_error: Color32::from_rgb(0xFF, 0x7A, 0x85),
    fg_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    fg_secondary: Color32::from_rgb(0xE6, 0xEA, 0xF2),
    fg_muted: Color32::from_rgb(0xC2, 0xC9, 0xD6),
    fg_dim: Color32::from_rgb(0xA6, 0xB0, 0xC2),
    border_subtle: Color32::from_rgba_premultiplied(92, 92, 92, 92),
    specular_hairline: Color32::from_rgba_premultiplied(80, 80, 80, 80),
    scrim_color: Color32::from_black_alpha(184),
    fg_on_accent: Color32::from_rgb(0x00, 0x00, 0x00),
    diff_added_bg: Color32::from_rgb(0x0D, 0x2B, 0x18),
    diff_removed_bg: Color32::from_rgb(0x33, 0x0E, 0x15),
    diff_added_word_bg: Color32::from_rgb(0x16, 0x46, 0x27),
    diff_removed_word_bg: Color32::from_rgb(0x55, 0x16, 0x23),
    ansi_bright: [
        Color32::from_rgb(0xA6, 0xB0, 0xC2),
        Color32::from_rgb(0xFF, 0x8A, 0x95),
        Color32::from_rgb(0x85, 0xF2, 0x9A),
        Color32::from_rgb(0xFF, 0xEA, 0x8A),
        Color32::from_rgb(0x8C, 0xD4, 0xFF),
        Color32::from_rgb(0xE3, 0x9E, 0xFA),
        Color32::from_rgb(0x80, 0xF0, 0xEC),
        Color32::from_rgb(0xFF, 0xFF, 0xFF),
    ],
};

pub fn set_active_theme_preset(preset: ThemePreset) {
    let idx = match preset {
        ThemePreset::AqroReserve => 0,
        ThemePreset::AppleGraphite => 1,
        ThemePreset::BridgeMidnight => 2,
        ThemePreset::AqroDaylight => 3,
        ThemePreset::HighContrastDark => 4,
    };
    ACTIVE_THEME.store(idx, Ordering::Relaxed);
}

pub fn active_theme_preset() -> ThemePreset {
    match ACTIVE_THEME.load(Ordering::Relaxed) {
        1 => ThemePreset::AppleGraphite,
        2 => ThemePreset::BridgeMidnight,
        3 => ThemePreset::AqroDaylight,
        4 => ThemePreset::HighContrastDark,
        _ => ThemePreset::AqroReserve,
    }
}

pub const CREW_PALETTE_LEN: usize = 8;

/// Distinct theme-calibrated agent identity colors (safe across dark and light presets).
pub fn crew_palette_colors(p: &ThemePalette) -> [Color32; CREW_PALETTE_LEN] {
    [
        p.accent_primary,
        p.status_done,
        p.status_working,
        p.status_needs_you,
        p.ansi_bright[5],
        p.ansi_bright[6],
        p.ansi_bright[1],
        p.accent_secondary,
    ]
}

/// Resolves a pane's `color_idx` to a `Color32` in the active theme palette.
#[allow(dead_code)]
pub fn crew_color(idx: u8) -> Color32 {
    let p = palette();
    let colors = crew_palette_colors(&p);
    colors[(idx as usize) % colors.len()]
}

pub fn palette() -> ThemePalette {
    match active_theme_preset() {
        ThemePreset::AqroReserve => PALETTE_AQRO_RESERVE,
        ThemePreset::AppleGraphite => PALETTE_APPLE_GRAPHITE,
        ThemePreset::BridgeMidnight => PALETTE_BRIDGE_MIDNIGHT,
        ThemePreset::AqroDaylight => PALETTE_AQRO_DAYLIGHT,
        ThemePreset::HighContrastDark => PALETTE_HIGH_CONTRAST_DARK,
    }
}

pub fn border_subtle() -> Color32 {
    palette().border_subtle
}

pub fn border_muted() -> Color32 {
    let p = palette();
    with_alpha(p.accent_primary, if p.is_light { 76 } else { 54 })
}

pub fn border_accent() -> Color32 {
    let p = palette();
    with_alpha(p.accent_primary, if p.is_light { 170 } else { 140 })
}

pub fn specular_hairline() -> Color32 {
    palette().specular_hairline
}

#[allow(dead_code)]
fn relative_luminance(c: Color32) -> f64 {
    let chan = |v: u8| -> f64 {
        let s = (v as f64) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(c.r()) + 0.7152 * chan(c.g()) + 0.0722 * chan(c.b())
}

#[allow(dead_code)]
pub fn wcag_contrast_ratio(fg: Color32, bg: Color32) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn paint_focus_ring(ui: &egui::Ui, rect: Rect, radius: u8, resp: &egui::Response) {
    if !resp.has_focus() || !ui.is_rect_visible(rect) {
        return;
    }
    let p = palette();
    let ring_col = if p.is_light {
        p.accent_primary
    } else {
        p.accent_bright
    };
    ui.painter().rect_stroke(
        rect.expand(1.5),
        CornerRadius::same(radius.saturating_add(2)),
        Stroke::new(3.0, with_alpha(ring_col, 64)),
        StrokeKind::Outside,
    );
    ui.painter().rect_stroke(
        rect.expand(0.5),
        CornerRadius::same(radius.saturating_add(1)),
        Stroke::new(1.75, ring_col),
        StrokeKind::Outside,
    );
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn draw_box(
    painter: &egui::Painter,
    rect: Rect,
    radius: u8,
    fill: Color32,
    stroke: Stroke,
) {
    painter.rect(
        rect,
        CornerRadius::same(radius),
        fill,
        stroke,
        StrokeKind::Inside,
    );
}

/// Apple-inspired dual-depth surface card with soft drop shadow + top specular hairline
pub fn draw_elevated_card(
    painter: &egui::Painter,
    rect: Rect,
    radius: u8,
    fill: Color32,
    stroke: Stroke,
    shadow_alpha: u8,
) {
    if shadow_alpha > 0 {
        let shadow_rect = rect.translate(Vec2::new(0.0, 3.0)).expand(1.5);
        painter.rect_filled(
            shadow_rect,
            CornerRadius::same(radius.saturating_add(2)),
            Color32::from_black_alpha(shadow_alpha),
        );
    }
    painter.rect(
        rect,
        CornerRadius::same(radius),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    if rect.width() > (radius as f32 * 2.5) {
        let inset = (radius as f32 * 0.75).max(3.0);
        painter.line_segment(
            [
                Pos2::new(rect.left() + inset, rect.top() + 1.0),
                Pos2::new(rect.right() - inset, rect.top() + 1.0),
            ],
            Stroke::new(1.0, specular_hairline()),
        );
    }
}

/// Paints a dim translucent scrim behind active modal windows and blocks background pointer input
pub fn paint_modal_scrim(ctx: &Context) {
    let screen = ctx.screen_rect();
    let scrim = palette().scrim_color;
    egui::Area::new(egui::Id::new("aqro_modal_scrim"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, scrim);
        });
}

/// Maps vt100::Color to active studio terminal palette
pub fn vt100_color_to_egui(color: vt100::Color, is_fg: bool) -> Color32 {
    let p = palette();
    match color {
        vt100::Color::Default => {
            if is_fg {
                p.fg_primary
            } else {
                p.bg_terminal
            }
        }
        vt100::Color::Idx(idx) => ansi_idx_to_color(idx, &p),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

pub fn ansi_idx_to_color(idx: u8, p: &ThemePalette) -> Color32 {
    match idx {
        0 => p.bg_surface,
        1 => p.status_error,
        2 => p.status_working,
        3 => p.accent_primary,
        4 => p.status_done,
        5 => {
            if p.is_light {
                Color32::from_rgb(0x7E, 0x22, 0x8A)
            } else {
                Color32::from_rgb(0xB4, 0x84, 0xC8)
            }
        }
        6 => {
            if p.is_light {
                Color32::from_rgb(0x0E, 0x6B, 0x6E)
            } else {
                Color32::from_rgb(0x64, 0xC2, 0xBF)
            }
        }
        7 => p.fg_secondary,
        8..=15 => p.ansi_bright[(idx - 8) as usize],
        16..=231 => {
            let n = idx - 16;
            let r_i = n / 36;
            let g_i = (n % 36) / 6;
            let b_i = n % 6;
            let to_val = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
            Color32::from_rgb(to_val(r_i), to_val(g_i), to_val(b_i))
        }
        232..=255 => {
            let gray = 8 + (idx - 232) * 10;
            Color32::from_rgb(gray, gray, gray)
        }
    }
}

pub fn install_fonts_once(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(target_os = "windows")]
    {
        let sys_root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        let fonts_dir = sys_root.join("Fonts");

        let mono_candidates = ["CascadiaMono.ttf", "CascadiaCode.ttf", "consola.ttf"];
        for name in mono_candidates {
            if let Ok(bytes) = std::fs::read(fonts_dir.join(name)) {
                fonts.font_data.insert(
                    "system_mono".to_owned(),
                    Arc::new(FontData::from_owned(bytes)),
                );
                if let Some(vec) = fonts.families.get_mut(&FontFamily::Monospace) {
                    vec.insert(0, "system_mono".to_owned());
                }
                break;
            }
        }

        let sans_candidates = ["segoeui.ttf", "arial.ttf"];
        for name in sans_candidates {
            if let Ok(bytes) = std::fs::read(fonts_dir.join(name)) {
                fonts.font_data.insert(
                    "system_sans".to_owned(),
                    Arc::new(FontData::from_owned(bytes)),
                );
                if let Some(vec) = fonts.families.get_mut(&FontFamily::Proportional) {
                    vec.insert(0, "system_sans".to_owned());
                }
                break;
            }
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme_visuals(ctx: &Context, preset: ThemePreset) {
    set_active_theme_preset(preset);
    let p = palette();

    let mut style = Style::default();
    let mut visuals = if p.is_light {
        Visuals::light()
    } else {
        Visuals::dark()
    };

    visuals.panel_fill = p.bg_surface;
    visuals.window_fill = p.bg_surface;
    visuals.extreme_bg_color = p.bg_terminal;
    visuals.faint_bg_color = p.bg_card;
    visuals.code_bg_color = p.bg_base;
    visuals.override_text_color = None;
    visuals.hyperlink_color = p.accent_primary;
    visuals.warn_fg_color = p.status_needs_you;
    visuals.error_fg_color = p.status_error;

    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, border_muted());
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if p.is_light { 42 } else { 140 }),
    };
    visuals.window_shadow = egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 2,
        color: Color32::from_black_alpha(if p.is_light { 60 } else { 170 }),
    };

    visuals.selection.bg_fill = with_alpha(p.accent_primary, if p.is_light { 44 } else { 52 });
    visuals.selection.stroke = Stroke::new(
        1.0,
        if p.is_light {
            p.accent_primary
        } else {
            p.accent_bright
        },
    );

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border_subtle());
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.fg_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border_subtle());
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.fg_secondary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, border_accent());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.fg_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);

    visuals.widgets.active.bg_fill = p.bg_elevated;
    visuals.widgets.active.weak_bg_fill = p.bg_elevated;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, p.accent_primary);
    visuals.widgets.active.fg_stroke = Stroke::new(
        1.0,
        if p.is_light {
            p.fg_primary
        } else {
            p.accent_bright
        },
    );
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    visuals.widgets.open.bg_fill = p.bg_elevated;
    visuals.widgets.open.weak_bg_fill = p.bg_elevated;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent_primary);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.fg_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(7);

    style.visuals = visuals;
    style.animation_time = 0.16;
    style.spacing.item_spacing = egui::vec2(7.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.5);
    style.spacing.window_margin = Margin::same(14);

    style.text_styles = [
        (TextStyle::Heading, FontId::new(16.5, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        (TextStyle::Button, FontId::new(12.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
    ]
    .into();

    ctx.set_style(style);
}
