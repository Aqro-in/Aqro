//! Desktop attention system: native toasts + cute chimes + a floating bubble whenever an agent
//! (Claude Code, Antigravity, …) needs you while Aqro is in the background.

pub mod bubble;
pub mod chime;
pub mod monitor;
pub mod qa;
pub mod toast;
pub mod win;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use monitor::{NotifyConfig, WatchTarget};
use monitor::AttentionShared;

/// Root-side per-frame results.
#[derive(Default)]
pub struct HubFrame {
    /// User clicked a toast / the bubble: focus this (workspace, pane).
    pub jump: Option<(String, String)>,
    /// Bubble was dragged somewhere new: persist this center (physical px).
    pub save_bubble_center: Option<[f32; 2]>,
}

pub struct AttentionHub {
    pub shared: Arc<Mutex<AttentionShared>>,
    bubble: bubble::Bubble,
    _watcher: Option<monitor::Watcher>,
    last_publish: Option<Instant>,
    last_center_save: Option<Instant>,
}

impl AttentionHub {
    pub fn new(
        ctx: &egui::Context,
        cfg: NotifyConfig,
        bubble_center: Option<[f32; 2]>,
        spawn_watcher: bool,
    ) -> Self {
        let shared = Arc::new(Mutex::new(AttentionShared::new(cfg, bubble_center)));
        let watcher = spawn_watcher.then(|| monitor::spawn_watcher(shared.clone(), ctx.clone()));
        Self {
            shared,
            bubble: bubble::Bubble::new(),
            _watcher: watcher,
            last_publish: None,
            last_center_save: None,
        }
    }

    pub fn set_root_hwnd(&self, hwnd: isize) {
        if let Ok(mut s) = self.shared.lock() {
            s.root_hwnd = hwnd;
        }
    }

    /// Target lists are rebuilt at most ~2.5x/s (cheap clones of pane ids + names).
    pub fn wants_targets(&self) -> bool {
        self.last_publish
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(400))
    }

    pub fn publish_targets(&mut self, targets: Vec<WatchTarget>) {
        self.last_publish = Some(Instant::now());
        if let Ok(mut s) = self.shared.lock() {
            s.targets = targets;
        }
    }

    /// Fires a sample toast + chime and previews the bubble (Settings → "Send test notification").
    pub fn request_test(&self) {
        if let Ok(mut s) = self.shared.lock() {
            s.test_requested = true;
        }
    }

    /// Call once per root frame.
    pub fn frame(&mut self, ctx: &egui::Context, app_active: bool, cfg: NotifyConfig) -> HubFrame {
        qa::root_snapshot_tick(ctx);
        let now = Instant::now();
        let mut out = HubFrame::default();
        let (show, preview_left) = {
            let Ok(mut s) = self.shared.lock() else {
                return out;
            };
            s.app_active = app_active;
            s.cfg = cfg;
            out.jump = s.pending_jump.take();
            if s.bubble_center_dirty
                && self
                    .last_center_save
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            {
                s.bubble_center_dirty = false;
                out.save_bubble_center = s.bubble_center;
                self.last_center_save = Some(now);
            }
            let preview_left = s
                .preview_until
                .and_then(|t| t.checked_duration_since(now))
                .filter(|d| !d.is_zero());
            if preview_left.is_none() {
                s.preview_until = None;
            }
            let recent_event = s
                .events
                .back()
                .is_some_and(|e| now.duration_since(e.at) < Duration::from_secs(30));
            let something_to_watch =
                s.live.agents > 0 || !s.live.needs.is_empty() || recent_event;
            let show = cfg.bubble
                && !ctx.embed_viewports()
                && (preview_left.is_some() || (!app_active && something_to_watch));
            (show, preview_left)
        };

        if show {
            self.bubble.show(ctx, &self.shared);
        } else if self.bubble.is_open() {
            self.bubble.hide();
        }
        if let Some(left) = preview_left {
            ctx.request_repaint_after(left + Duration::from_millis(20));
        }
        if out.save_bubble_center.is_none() && self.shared.lock().is_ok_and(|s| s.bubble_center_dirty) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        out
    }

    /// Withdraw Aqro's toasts from Action Center on exit (clicking them would do nothing).
    pub fn shutdown(&self) {
        toast::clear_history();
    }
}
