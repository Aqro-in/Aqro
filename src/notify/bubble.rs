//! Floating attention bubble — a tiny always-on-top pill (Wispr Flow style) that appears while
//! Aqro is in the background and tells you what your agents are up to.
//!
//! * Collapsed: a small pill with a cute blob mascot + live activity (waveform while agents work,
//!   an amber count badge when something needs you, sleepy eyes when all is quiet).
//! * Expanded: springs open on new events or hover, showing who needs you and why.
//! * Click → jumps straight to that agent's pane in Aqro. Drag → move it anywhere (remembered).
//!   Right-click or × → dismiss.
//! * Never steals focus (`WS_EX_NOACTIVATE`), stays out of the taskbar and Alt+Tab.
//! * Runs as an eframe *deferred* viewport: it repaints on its own schedule without re-running the
//!   (much heavier) main UI, and idles at ~0 CPU between blinks.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Color32, Context, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Stroke,
    TextFormat, Vec2, ViewportBuilder, ViewportClass, ViewportCommand,
};

use super::monitor::{bubble_viewport_id, AttentionEvent, AttentionKind, AttentionShared, LiveSummary};
use super::win;
use crate::theme::{palette, with_alpha};

const COLLAPSED: Vec2 = vec2(84.0, 30.0);
const EXPANDED: Vec2 = vec2(320.0, 54.0);
/// Transparent room around the pill for its soft shadow + pop overshoot.
const MARGIN: f32 = 12.0;
const HOVER_LINGER: Duration = Duration::from_millis(380);
/// How long ambient animations (waveform, alert pulse) run at full rate after something happens.
const LIVELY_FOR: Duration = Duration::from_secs(8);
/// After this much quiet time ambient motion freezes entirely (only blinks) — ~0% CPU at rest.
const AMBIENT_FOR: Duration = Duration::from_secs(30);

fn window_size(pill: Vec2) -> Vec2 {
    pill + Vec2::splat(MARGIN * 2.0)
}

// ---------------------------------------------------------------------------------------------
// Springs: the smooth, slightly bouncy motion is what makes it feel alive.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Spring {
    pos: f32,
    vel: f32,
}

impl Spring {
    fn new(pos: f32) -> Self {
        Self { pos, vel: 0.0 }
    }

    fn step(&mut self, target: f32, dt: f32, stiffness: f32, damping_ratio: f32) {
        let c = 2.0 * stiffness.sqrt() * damping_ratio;
        let mut remaining = dt;
        while remaining > 0.0 {
            let h = remaining.min(1.0 / 240.0);
            let a = -stiffness * (self.pos - target) - c * self.vel;
            self.vel += a * h;
            self.pos += self.vel * h;
            remaining -= h;
        }
    }

    fn settled(&self, target: f32, eps: f32) -> bool {
        (self.pos - target).abs() < eps && self.vel.abs() < eps * 6.0
    }

    fn snap(&mut self, target: f32) {
        self.pos = target;
        self.vel = 0.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mood {
    Sleepy,
    Working,
    Alert,
    Happy,
    Sad,
}

#[derive(Clone, Debug)]
struct Content {
    title: String,
    subtitle: String,
    mood: Mood,
    target: Option<(String, String)>,
    extra: usize,
}

impl Default for Content {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            mood: Mood::Sleepy,
            target: None,
            extra: 0,
        }
    }
}

pub struct BubbleAnim {
    title: String,
    w: Spring,
    h: Spring,
    appear: Spring,
    bounce: Spring,
    first_frame: bool,
    seen_seq: u64,
    spotlight: Option<AttentionEvent>,
    spotlight_until: Option<Instant>,
    happy_until: Option<Instant>,
    hover_at: Option<Instant>,
    suppress_hover: bool,
    big_window: bool,
    hwnd: Option<isize>,
    find_tries: u16,
    placed: bool,
    last_center: Option<[f32; 2]>,
    last_frame: Option<Instant>,
    next_blink: Instant,
    blink_start: Option<Instant>,
    rng: u32,
    content: Content,
    last_snapshot: Option<Instant>,
    /// Full-rate ambient animation until this instant, then a calm low-fps mode (CPU budget).
    lively_until: Instant,
    /// (working, needs) last seen — a change wakes ambient animation back up.
    live_sig: (usize, usize),
    /// Continuously accumulated animation phase (seconds), so speed changes never jump.
    phase: f32,
}

impl BubbleAnim {
    fn new(title: String) -> Self {
        let now = Instant::now();
        Self {
            title,
            w: Spring::new(COLLAPSED.x),
            h: Spring::new(COLLAPSED.y),
            appear: Spring::new(0.0),
            bounce: Spring::new(0.0),
            first_frame: true,
            seen_seq: 0,
            spotlight: None,
            spotlight_until: None,
            happy_until: None,
            hover_at: None,
            suppress_hover: false,
            big_window: false,
            hwnd: None,
            find_tries: 0,
            placed: false,
            last_center: None,
            last_frame: None,
            next_blink: now + Duration::from_millis(1800),
            blink_start: None,
            rng: 0x9E37_79B9 ^ std::process::id(),
            content: Content::default(),
            last_snapshot: None,
            lively_until: now + LIVELY_FOR,
            live_sig: (0, 0),
            phase: 0.0,
        }
    }

    fn rand01(&mut self) -> f32 {
        // xorshift32 — only used for blink timing.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng % 10_000) as f32 / 10_000.0
    }
}

/// Owned by the main app; shows/hides the deferred bubble viewport.
pub struct Bubble {
    anim: Arc<Mutex<BubbleAnim>>,
    builder: Option<ViewportBuilder>,
    title: String,
}

impl Bubble {
    pub fn new() -> Self {
        let title = format!("Aqro Bubble {}", std::process::id());
        Self {
            anim: Arc::new(Mutex::new(BubbleAnim::new(title.clone()))),
            builder: None,
            title,
        }
    }

    pub fn is_open(&self) -> bool {
        self.builder.is_some()
    }

    /// Must be called every root frame while the bubble should be visible.
    pub fn show(&mut self, ctx: &Context, shared: &Arc<Mutex<AttentionShared>>) {
        if self.builder.is_none() {
            if let Ok(mut a) = self.anim.lock() {
                *a = BubbleAnim::new(self.title.clone());
            }
            let saved = shared.lock().ok().and_then(|s| s.bubble_center);
            self.builder = Some(initial_builder(ctx, &self.title, saved));
        }
        let Some(builder) = self.builder.clone() else { return };
        let anim = self.anim.clone();
        let shared = shared.clone();
        ctx.show_viewport_deferred(bubble_viewport_id(), builder, move |ctx, class| {
            if class == ViewportClass::Embedded {
                return; // backend without multi-window support: never draw inside the main UI
            }
            if let Ok(mut a) = anim.lock() {
                bubble_frame(ctx, &shared, &mut a);
            }
        });
    }

    /// Stop showing; egui closes the OS window at the end of this root frame.
    pub fn hide(&mut self) {
        self.builder = None;
    }
}

/// Default spot: bottom-center of the primary work area, just above the taskbar (like Wispr Flow).
fn default_center_px(ppp: f32) -> Option<[f32; 2]> {
    let wa = win::work_area()?;
    Some([
        (wa[0] + wa[2]) as f32 * 0.5,
        wa[3] as f32 - (COLLAPSED.y * 0.5 + 34.0) * ppp,
    ])
}

/// Keeps a saved position on-screen (monitors may have been unplugged since).
fn clamp_center_px(c: [f32; 2], size_px: Vec2) -> [f32; 2] {
    match win::virtual_screen() {
        Some(vs) => {
            let hx = size_px.x * 0.5;
            let hy = size_px.y * 0.5;
            [
                c[0].clamp(vs[0] as f32 + hx, (vs[2] as f32 - hx).max(vs[0] as f32 + hx)),
                c[1].clamp(vs[1] as f32 + hy, (vs[3] as f32 - hy).max(vs[1] as f32 + hy)),
            ]
        }
        None => c,
    }
}

fn initial_builder(ctx: &Context, title: &str, saved_center_px: Option<[f32; 2]>) -> ViewportBuilder {
    let ppp = ctx.pixels_per_point().max(0.5);
    let size = window_size(COLLAPSED);
    let mut b = ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(false)
        .with_drag_and_drop(false)
        .with_inner_size(size);
    let center = saved_center_px.or_else(|| default_center_px(ppp));
    if let Some(c) = center {
        let c = clamp_center_px(c, size * ppp);
        b = b.with_position(pos2(c[0] / ppp - size.x * 0.5, c[1] / ppp - size.y * 0.5));
    } else if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
        b = b.with_position(pos2(m.x * 0.5 - size.x * 0.5, m.y - size.y - 72.0));
    }
    b
}

fn derive_content(a: &BubbleAnim, live: &LiveSummary, now: Instant) -> Content {
    if let (Some(ev), Some(_)) = (&a.spotlight, a.spotlight_until) {
        let mood = match ev.kind {
            AttentionKind::NeedsInput => Mood::Alert,
            AttentionKind::Finished => Mood::Happy,
            AttentionKind::Crashed(_) => Mood::Sad,
        };
        let others = live.needs.iter().filter(|n| n.pane_id != ev.pane_id).count();
        return Content {
            title: ev.kind.headline(&ev.name),
            subtitle: ev.detail.clone(),
            mood,
            target: ev.target(),
            extra: others,
        };
    }
    if let Some(n) = live.needs.first() {
        return Content {
            title: format!("{} needs your input", n.name),
            subtitle: n.detail.clone(),
            mood: Mood::Alert,
            target: (!n.ws_id.is_empty()).then(|| (n.ws_id.clone(), n.pane_id.clone())),
            extra: live.needs.len() - 1,
        };
    }
    if live.working > 0 {
        return Content {
            title: if live.working == 1 {
                "1 agent is working".into()
            } else {
                format!("{} agents are working", live.working)
            },
            subtitle: "I'll ping you the moment one needs you".into(),
            mood: Mood::Working,
            target: None,
            extra: 0,
        };
    }
    let happy = a.happy_until.is_some_and(|t| now < t);
    Content {
        title: if live.agents > 0 { "All quiet".into() } else { "Aqro is watching".into() },
        subtitle: if live.agents > 0 {
            format!("{} agent(s) idle — nothing needs you", live.agents)
        } else {
            "No agents running".into()
        },
        mood: if happy { Mood::Happy } else { Mood::Sleepy },
        target: None,
        extra: 0,
    }
}

fn live_mood(a: &BubbleAnim, live: &LiveSummary, now: Instant) -> Mood {
    if !live.needs.is_empty() {
        Mood::Alert
    } else if a.happy_until.is_some_and(|t| now < t) {
        Mood::Happy
    } else if live.working > 0 {
        Mood::Working
    } else {
        Mood::Sleepy
    }
}

fn one_line(ctx: &Context, text: &str, size: f32, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: max_w.max(10.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ctx.fonts(|f| f.layout_job(job))
}

fn bubble_frame(ctx: &Context, shared: &Arc<Mutex<AttentionShared>>, a: &mut BubbleAnim) {
    let now = Instant::now();
    let real_dt = a
        .last_frame
        .map(|t| now.duration_since(t).as_secs_f32())
        .unwrap_or(0.0)
        .min(0.25);
    let dt = if a.last_frame.is_some() { real_dt.min(1.0 / 30.0) } else { 1.0 / 60.0 };
    a.last_frame = Some(now);
    let ppp = ctx.pixels_per_point().max(0.5);

    // --- Native window setup: non-activating + exact placement (retry until the HWND exists) ---
    if a.hwnd.is_none() && a.find_tries < 120 {
        a.find_tries += 1;
        if let Some(h) = win::find_own_window(&a.title) {
            win::make_non_activating(h);
            a.hwnd = Some(h);
        }
    }

    // --- Snapshot shared state (short lock) ---
    let (live, new_event, reduced_motion, root_hwnd, saved_center) = {
        let Ok(s) = shared.lock() else { return };
        if a.first_frame {
            // Don't replay old news when the bubble pops up; only events from the last moment.
            a.seen_seq = s
                .events
                .iter()
                .filter(|e| now.duration_since(e.at) > Duration::from_millis(2500))
                .map(|e| e.seq)
                .max()
                .unwrap_or(0);
        }
        let newest = s
            .events
            .iter()
            .filter(|e| e.seq > a.seen_seq)
            .max_by_key(|e| (e.kind.priority(), e.seq))
            .cloned();
        a.seen_seq = s.latest_seq();
        (s.live.clone(), newest, s.cfg.reduced_motion, s.root_hwnd, s.bubble_center)
    };

    if let Some(h) = a.hwnd {
        if win::restore_if_minimized(h) {
            a.placed = false; // re-apply exact size + position below
            a.big_window = false;
        }
        if !a.placed {
            a.placed = true;
            let size_px = window_size(COLLAPSED) * ppp;
            if let Some(c) = a.last_center.or(saved_center).or_else(|| default_center_px(ppp)) {
                let c = clamp_center_px(c, size_px);
                win::place_centered(h, c, [size_px.x, size_px.y]);
                a.last_center = Some(c);
            }
        }
    }
    a.first_frame = false;

    if let Some(ev) = new_event {
        let hold = match ev.kind {
            AttentionKind::NeedsInput => 9.0,
            AttentionKind::Crashed(_) => 7.0,
            AttentionKind::Finished => 5.5,
        };
        if ev.kind == AttentionKind::Finished {
            a.happy_until = Some(now + Duration::from_secs(20));
        }
        a.spotlight_until = Some(now + Duration::from_secs_f32(hold));
        a.spotlight = Some(ev);
        a.lively_until = now + LIVELY_FOR;
        a.bounce.vel -= if reduced_motion { 0.0 } else { 240.0 };
        a.suppress_hover = false;
    }
    if a.spotlight_until.is_some_and(|t| now >= t) {
        a.spotlight_until = None;
    }
    let sig = (live.working, live.needs.len());
    if sig != a.live_sig {
        a.live_sig = sig;
        a.lively_until = now + LIVELY_FOR;
    }

    // --- Hover / expansion intent ---
    let screen = ctx.screen_rect();
    let center = screen.center();
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    let cur_pill = Rect::from_center_size(center, vec2(a.w.pos, a.h.pos));
    let over = pointer.is_some_and(|p| cur_pill.expand(3.0).contains(p));
    if over && !a.suppress_hover {
        a.hover_at = Some(now);
        a.lively_until = now + LIVELY_FOR;
    }
    if !over {
        a.suppress_hover = false;
    }
    let hovering = a.hover_at.is_some_and(|t| now.duration_since(t) < HOVER_LINGER);
    let want_expanded = a.spotlight_until.is_some() || hovering;
    if want_expanded {
        a.content = derive_content(a, &live, now);
    }
    let target = if want_expanded { EXPANDED } else { COLLAPSED };

    // --- Window sizing: grow instantly before expanding, shrink only once collapsed ---
    let mut resize_to: Option<Vec2> = None;
    if want_expanded && !a.big_window {
        resize_to = Some(window_size(EXPANDED));
        a.big_window = true;
    } else if !want_expanded
        && a.big_window
        && a.w.settled(COLLAPSED.x, 0.6)
        && a.h.settled(COLLAPSED.y, 0.6)
    {
        resize_to = Some(window_size(COLLAPSED));
        a.big_window = false;
    }
    if let Some(size) = resize_to {
        match a.hwnd.and_then(|h| win::window_rect(h).map(|r| (h, r))) {
            Some((h, r)) => {
                let c = [(r[0] + r[2]) as f32 * 0.5, (r[1] + r[3]) as f32 * 0.5];
                win::place_centered(h, c, [size.x * ppp, size.y * ppp]);
                a.last_center = Some(c);
            }
            None => {
                if let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(outer.center() - size * 0.5));
                }
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            }
        }
    }

    // --- Remember where the user dragged it (our own resizes keep the center fixed) ---
    if let Some(r) = a.hwnd.and_then(win::window_rect) {
        let c = [(r[0] + r[2]) as f32 * 0.5, (r[1] + r[3]) as f32 * 0.5];
        let moved = a
            .last_center
            .is_none_or(|lc| (lc[0] - c[0]).abs() > 2.0 || (lc[1] - c[1]).abs() > 2.0);
        if moved && a.placed {
            a.last_center = Some(c);
            if let Ok(mut s) = shared.lock() {
                s.bubble_center = Some(c);
                s.bubble_center_dirty = true;
            }
        }
    }

    // --- Physics ---
    let (k_w, z_w, k_a, z_a) = if reduced_motion {
        (520.0, 1.0, 520.0, 1.0)
    } else {
        (240.0, 0.74, 210.0, 0.62)
    };
    a.w.step(target.x, dt, k_w, z_w);
    a.h.step(target.y, dt, k_w * 1.15, (z_w + 0.08).min(1.0));
    a.appear.step(1.0, dt, k_a, z_a);
    a.bounce.step(0.0, dt, 380.0, 0.32);
    if reduced_motion {
        a.bounce.snap(0.0);
    }

    // Blink scheduling
    if now >= a.next_blink && a.blink_start.is_none() {
        a.blink_start = Some(now);
        let r = a.rand01();
        a.next_blink = now + Duration::from_secs_f32(2.6 + r * 3.2);
    }
    let blink = match a.blink_start {
        Some(t0) => {
            let ph = now.duration_since(t0).as_secs_f32() / 0.15;
            if ph >= 1.0 {
                a.blink_start = None;
                1.0
            } else {
                1.0 - (ph * std::f32::consts::PI).sin() * 0.88
            }
        }
        None => 1.0,
    };

    // Calm mode: ambient motion slows down so the lower repaint rate still reads as smooth.
    let lively = now < a.lively_until;
    // Resting: ambient motion stops (phase frozen, so bars hold their shape — no visual jump).
    let ambient = lively || now < a.lively_until + (AMBIENT_FOR - LIVELY_FOR);
    a.phase += real_dt * if lively { 1.0 } else if ambient { 0.45 } else { 0.0 };
    let anim_t = a.phase;
    let content_alpha = ((a.w.pos - COLLAPSED.x) / (EXPANDED.x - COLLAPSED.x) * 1.7 - 0.55).clamp(0.0, 1.0);
    let mood = if content_alpha > 0.05 { a.content.mood } else { live_mood(a, &live, now) };

    // --- Paint + interact ---
    let mut clicked_body = false;
    let mut dismiss = false;
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let p = palette();
            let appear = a.appear.pos.max(0.0);
            let alpha = appear.min(1.0);
            let al = |v: f32| (v * alpha).clamp(0.0, 255.0) as u8;
            let scale = 0.7 + 0.3 * appear;
            let size = vec2(a.w.pos, a.h.pos) * scale;
            let pill = Rect::from_center_size(center + vec2(0.0, (1.0 - alpha) * 10.0), size);
            let radius = (size.y * 0.5).clamp(0.0, 255.0) as u8;
            let painter = ui.painter();

            let accent = match mood {
                Mood::Alert => p.status_needs_you,
                Mood::Working => p.status_working,
                Mood::Happy => p.status_done,
                Mood::Sad => p.status_error,
                Mood::Sleepy => p.accent_primary,
            };

            // Soft drop shadow
            let shadow = egui::epaint::Shadow {
                offset: [0, 3],
                blur: 11,
                spread: 0,
                color: Color32::from_black_alpha(al(78.0)),
            };
            painter.add(shadow.as_shape(pill, CornerRadius::same(radius)));

            // Alert halo pulse
            let pulse = if reduced_motion { 0.5 } else { 0.5 + 0.5 * (anim_t * 3.4).sin() };
            if mood == Mood::Alert {
                painter.rect_stroke(
                    pill.expand(1.5 + pulse * 2.5),
                    CornerRadius::same(radius.saturating_add(3)),
                    Stroke::new(1.6, with_alpha(accent, al(110.0 * (1.0 - pulse * 0.65)))),
                    egui::StrokeKind::Outside,
                );
            }

            // Glass pill body + hairline + specular highlight
            painter.rect(
                pill,
                CornerRadius::same(radius),
                with_alpha(p.bg_elevated, al(247.0)),
                Stroke::new(
                    1.0,
                    if mood == Mood::Alert {
                        with_alpha(accent, al(120.0 + 80.0 * pulse))
                    } else {
                        with_alpha(p.fg_primary, al(30.0))
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let r = radius as f32;
            painter.line_segment(
                [pill.left_top() + vec2(r, 1.2), pill.right_top() + vec2(-r, 1.2)],
                Stroke::new(1.0, with_alpha(Color32::WHITE, al(20.0))),
            );

            // Mascot
            let face_r = size.y * 0.33;
            let face_c = pos2(
                pill.left() + size.y * 0.5,
                pill.center().y + a.bounce.pos.clamp(-12.0, 12.0) * 0.45 * scale,
            );
            paint_face(painter, face_c, face_r, mood, accent, blink, anim_t, alpha, reduced_motion);

            // Collapsed indicator (fades out as text fades in)
            let ind_alpha = alpha * (1.0 - content_alpha);
            if ind_alpha > 0.02 {
                let x0 = face_c.x + face_r + 7.0 * scale;
                let x1 = pill.right() - 11.0 * scale;
                let mid = pos2((x0 + x1) * 0.5, pill.center().y);
                paint_indicator(painter, ctx, mid, &live, mood, accent, anim_t, ind_alpha, scale, reduced_motion);
            }

            // Expanded text
            let close_rect = Rect::from_center_size(
                pos2(pill.right() - size.y * 0.42, pill.center().y),
                Vec2::splat(18.0),
            );
            let show_close = hovering && content_alpha > 0.6;
            if content_alpha > 0.01 {
                let ca = alpha * content_alpha;
                let text_x = face_c.x + face_r + 11.0;
                let right_pad = if show_close || a.content.extra > 0 { 34.0 } else { 16.0 };
                let max_w = (pill.right() - right_pad - text_x).max(10.0);
                let title = one_line(ctx, &a.content.title, 12.5, with_alpha(p.fg_primary, (255.0 * ca) as u8), max_w);
                let has_sub = !a.content.subtitle.is_empty();
                let ty = if has_sub { pill.center().y - title.size().y + 1.0 } else { pill.center().y - title.size().y * 0.5 };
                painter.galley(pos2(text_x, ty), title, p.fg_primary);
                if has_sub {
                    let sub = one_line(ctx, &a.content.subtitle, 11.0, with_alpha(p.fg_muted, (255.0 * ca) as u8), max_w);
                    painter.galley(pos2(text_x, pill.center().y + 1.5), sub, p.fg_muted);
                }

                if show_close {
                    let hot = pointer.is_some_and(|pp| close_rect.contains(pp));
                    painter.circle_filled(
                        close_rect.center(),
                        9.0,
                        with_alpha(p.fg_primary, (if hot { 46.0 } else { 22.0 } * ca) as u8),
                    );
                    let d = 3.4;
                    let c = close_rect.center();
                    let st = Stroke::new(1.4, with_alpha(p.fg_primary, (220.0 * ca) as u8));
                    painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], st);
                    painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], st);
                } else if a.content.extra > 0 {
                    let chip = one_line(ctx, &format!("+{}", a.content.extra), 10.5, with_alpha(p.fg_on_accent, (255.0 * ca) as u8), 40.0);
                    let cr = Rect::from_center_size(close_rect.center(), chip.size() + vec2(10.0, 4.0));
                    painter.rect_filled(cr, CornerRadius::same(8), with_alpha(p.status_needs_you, (235.0 * ca) as u8));
                    painter.galley(cr.center() - chip.size() * 0.5, chip, p.fg_on_accent);
                }
            }

            // Interaction
            let resp = ui.interact(pill, egui::Id::new("aqro_bubble_pill"), Sense::click_and_drag());
            if resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if resp.secondary_clicked() {
                dismiss = true;
            } else if resp.clicked() {
                if show_close && pointer.is_some_and(|pp| close_rect.contains(pp)) {
                    dismiss = true;
                } else {
                    clicked_body = true;
                }
            }
        });

    if dismiss {
        a.spotlight_until = None;
        a.hover_at = None;
        a.suppress_hover = true;
    } else if clicked_body {
        let jump = if content_alpha > 0.3 {
            a.content.target.clone()
        } else {
            derive_content(a, &live, now).target
        };
        if let Ok(mut s) = shared.lock() {
            s.pending_jump = jump;
        }
        win::bring_to_front(root_hwnd);
        #[cfg(not(windows))]
        {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
        a.spotlight_until = None;
        a.hover_at = None;
        a.suppress_hover = true;
    }

    // --- Repaint budget: full frame rate only while something is actually moving ---
    let snap_label = format!("{mood:?}-{}", if content_alpha > 0.5 { "open" } else { "pill" });
    let snapping = super::qa::bubble_snapshot_tick(ctx, &mut a.last_snapshot, &snap_label);
    let moving = snapping
        || !a.w.settled(target.x, 0.3)
        || !a.h.settled(target.y, 0.3)
        || !a.appear.settled(1.0, 0.004)
        || !a.bounce.settled(0.0, 0.15)
        || a.blink_start.is_some()
        || resize_to.is_some()
        || dismiss
        || clicked_body;
    if moving {
        ctx.request_repaint();
    } else {
        let mut next = a.next_blink.saturating_duration_since(now);
        if !reduced_motion && ambient {
            // (lively ms, calm ms). Waveform bars only show while collapsed; expanded "working"
            // just blinks + glances, so it can tick slower.
            let budget = match mood {
                Mood::Working if content_alpha < 0.05 => Some((40, 100)),
                Mood::Working => Some((66, 140)),
                Mood::Alert => Some((50, 90)),
                _ => None,
            };
            if let Some((fast, calm)) = budget {
                next = next.min(Duration::from_millis(if lively { fast } else { calm }));
            }
            if lively {
                next = next.min(a.lively_until.saturating_duration_since(now));
            } else {
                next = next.min(
                    (a.lively_until + (AMBIENT_FOR - LIVELY_FOR)).saturating_duration_since(now),
                );
            }
        }
        if let Some(until) = a.spotlight_until {
            next = next.min(until.saturating_duration_since(now));
        }
        if let Some(h) = a.hover_at {
            if hovering {
                next = next.min((h + HOVER_LINGER + Duration::from_millis(10)).saturating_duration_since(now));
            }
        }
        if let Some(hu) = a.happy_until {
            if hu > now {
                next = next.min(hu.saturating_duration_since(now));
            }
        }
        ctx.request_repaint_after(next.max(Duration::from_millis(16)));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_face(
    painter: &egui::Painter,
    c: Pos2,
    r: f32,
    mood: Mood,
    col: Color32,
    blink: f32,
    t: f32,
    alpha: f32,
    reduced_motion: bool,
) {
    let al = |v: f32| (v * alpha).clamp(0.0, 255.0) as u8;
    let ink = Color32::from_rgba_unmultiplied(30, 22, 18, al(240.0));
    // Halo + body + shine
    painter.circle_filled(c, r + 2.6, with_alpha(col, al(46.0)));
    painter.circle_filled(c, r, with_alpha(col, al(255.0)));
    painter.circle_filled(c + vec2(-r * 0.4, -r * 0.44), r * 0.2, with_alpha(Color32::WHITE, al(95.0)));

    let ex = r * 0.37;
    let ey = c.y - r * 0.06;
    let ew = r * 0.15;
    let eh = r * 0.25;
    let look = if mood == Mood::Working && !reduced_motion {
        (t * 1.4).sin() * r * 0.11
    } else {
        0.0
    };

    let blush = |painter: &egui::Painter| {
        for s in [-1.0, 1.0] {
            painter.circle_filled(
                pos2(c.x + s * r * 0.58, c.y + r * 0.3),
                r * 0.16,
                Color32::from_rgba_unmultiplied(255, 120, 140, al(110.0)),
            );
        }
    };

    match mood {
        Mood::Sleepy => {
            let st = Stroke::new((r * 0.12).max(1.2), ink);
            for s in [-1.0, 1.0] {
                let x = c.x + s * ex;
                painter.line_segment([pos2(x - ew * 1.3, ey + 0.5), pos2(x + ew * 1.3, ey + 0.5)], st);
            }
            blush(painter);
            painter.text(
                pos2(c.x + r * 0.95, c.y - r * 0.95),
                egui::Align2::CENTER_CENTER,
                "z",
                FontId::proportional((r * 0.75).max(7.0)),
                with_alpha(col, al(200.0)),
            );
        }
        Mood::Happy => {
            let st = Stroke::new((r * 0.12).max(1.2), ink);
            for s in [-1.0, 1.0] {
                let x = c.x + s * ex;
                painter.line_segment([pos2(x - ew * 1.3, ey + eh * 0.35), pos2(x, ey - eh * 0.45)], st);
                painter.line_segment([pos2(x, ey - eh * 0.45), pos2(x + ew * 1.3, ey + eh * 0.35)], st);
            }
            blush(painter);
            // little smile
            let m = pos2(c.x, c.y + r * 0.34);
            painter.line_segment([m + vec2(-r * 0.16, -r * 0.05), m + vec2(0.0, r * 0.07)], st);
            painter.line_segment([m + vec2(0.0, r * 0.07), m + vec2(r * 0.16, -r * 0.05)], st);
        }
        Mood::Sad => {
            for s in [-1.0, 1.0] {
                painter.circle_filled(pos2(c.x + s * ex, ey), ew * 1.05, ink);
            }
            let st = Stroke::new((r * 0.11).max(1.1), ink);
            let m = pos2(c.x, c.y + r * 0.42);
            painter.line_segment([m + vec2(-r * 0.17, r * 0.05), m + vec2(0.0, -r * 0.05)], st);
            painter.line_segment([m + vec2(0.0, -r * 0.05), m + vec2(r * 0.17, r * 0.05)], st);
        }
        Mood::Working | Mood::Alert => {
            let big = if mood == Mood::Alert { 1.22 } else { 1.0 };
            for s in [-1.0, 1.0] {
                let e = pos2(c.x + s * ex + look, ey);
                let h = (eh * 2.0 * big * blink).max(1.2);
                let rect = Rect::from_center_size(e, vec2(ew * 2.0 * big, h));
                painter.rect_filled(rect, CornerRadius::same((ew * big).clamp(1.0, 255.0) as u8), ink);
                if blink > 0.6 {
                    painter.circle_filled(
                        e + vec2(ew * 0.4, -h * 0.22),
                        ew * 0.48,
                        with_alpha(Color32::WHITE, al(215.0)),
                    );
                }
            }
            if mood == Mood::Alert {
                painter.circle_stroke(
                    pos2(c.x, c.y + r * 0.42),
                    r * 0.12,
                    Stroke::new((r * 0.1).max(1.0), ink),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_indicator(
    painter: &egui::Painter,
    ctx: &Context,
    mid: Pos2,
    live: &LiveSummary,
    mood: Mood,
    accent: Color32,
    t: f32,
    alpha: f32,
    scale: f32,
    reduced_motion: bool,
) {
    let al = |v: f32| (v * alpha).clamp(0.0, 255.0) as u8;
    match mood {
        Mood::Alert => {
            let n = live.needs.len().max(1);
            let p = palette();
            let txt = one_line(ctx, &n.to_string(), 11.0 * scale, with_alpha(p.fg_on_accent, al(255.0)), 30.0);
            let w = (txt.size().x + 10.0 * scale).max(18.0 * scale);
            let rect = Rect::from_center_size(mid, vec2(w, 18.0 * scale));
            painter.rect_filled(rect, CornerRadius::same((9.0 * scale) as u8), with_alpha(accent, al(240.0)));
            painter.galley(rect.center() - txt.size() * 0.5, txt, p.fg_on_accent);
        }
        _ => {
            // Waveform bars (Wispr Flow-style) — live while agents work, resting dots otherwise.
            let bars = 5;
            let bw = 2.6 * scale;
            let gap = 3.0 * scale;
            let total = bars as f32 * bw + (bars - 1) as f32 * gap;
            let working = mood == Mood::Working;
            for i in 0..bars {
                let fi = i as f32;
                let h = if working && !reduced_motion {
                    let a = 0.5 + 0.5 * (t * 6.0 + fi * 0.9).sin();
                    let b = 0.6 + 0.4 * (t * 2.2 + fi * 1.7).sin();
                    (3.0 + 10.0 * a * b) * scale
                } else if working {
                    [5.0, 9.0, 12.0, 9.0, 5.0][i] * scale
                } else {
                    bw
                };
                let x = mid.x - total * 0.5 + fi * (bw + gap) + bw * 0.5;
                let rect = Rect::from_center_size(pos2(x, mid.y), vec2(bw, h));
                let col = if working { accent } else { palette().fg_dim };
                painter.rect_filled(rect, CornerRadius::same((bw * 0.5) as u8), with_alpha(col, al(if working { 230.0 } else { 150.0 })));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_with_soft_overshoot() {
        let mut s = Spring::new(COLLAPSED.x);
        let mut max = s.pos;
        for _ in 0..240 {
            s.step(EXPANDED.x, 1.0 / 120.0, 240.0, 0.74);
            max = max.max(s.pos);
        }
        assert!(s.settled(EXPANDED.x, 0.5), "pos {} vel {}", s.pos, s.vel);
        assert!(max > EXPANDED.x, "a touch of bounce is expected");
        assert!(max < EXPANDED.x + 20.0, "but never cartoonishly large: {max}");
    }

    #[test]
    fn spring_is_stable_with_large_frame_gaps() {
        let mut s = Spring::new(0.0);
        for _ in 0..60 {
            s.step(1.0, 1.0 / 30.0, 520.0, 1.0);
            assert!(s.pos.is_finite() && s.pos < 1.2);
        }
        assert!(s.settled(1.0, 0.01));
    }

    #[test]
    fn content_prioritizes_spotlight_then_needs_then_working() {
        let now = Instant::now();
        let mut a = BubbleAnim::new("t".into());
        let mut live = LiveSummary {
            agents: 2,
            working: 1,
            needs: vec![],
        };
        assert_eq!(derive_content(&a, &live, now).mood, Mood::Working);

        live.needs.push(super::super::monitor::NeedsEntry {
            ws_id: "w".into(),
            pane_id: "p2".into(),
            name: "AGY 1".into(),
            detail: "Allow edit?".into(),
        });
        let c = derive_content(&a, &live, now);
        assert_eq!(c.mood, Mood::Alert);
        assert_eq!(c.title, "AGY 1 needs your input");
        assert_eq!(c.target, Some(("w".into(), "p2".into())));

        a.spotlight = Some(AttentionEvent {
            seq: 1,
            kind: AttentionKind::Finished,
            ws_id: "w".into(),
            pane_id: "p1".into(),
            name: "Claude 1".into(),
            agent: crate::types::AgentType::Claude,
            folder: String::new(),
            detail: "Done".into(),
            at: now,
        });
        a.spotlight_until = Some(now + Duration::from_secs(3));
        let c = derive_content(&a, &live, now);
        assert_eq!(c.mood, Mood::Happy);
        assert_eq!(c.title, "Claude 1 finished");
        assert_eq!(c.extra, 1, "AGY 1 still waiting shows as +1");
    }
}
