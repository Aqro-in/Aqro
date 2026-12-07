//! Dev-only QA hooks (inactive unless the env vars are set):
//!
//! * `AQRO_BUBBLE_SNAPSHOT_DIR=<dir>` — saves the bubble's real GL frames as PNGs (~1.4/s),
//!   composited onto a desktop-gray backdrop, so animation states can be reviewed headlessly.
//! * `AQRO_ROOT_SNAPSHOT=<file.png>` — saves one frame of the main window ~4 s after launch and
//!   writes `<file.png>.txt` with alpha statistics (the main window must stay 100% opaque even
//!   though its GL surface has an alpha channel for the bubble).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn bubble_snapshot_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| env_path("AQRO_BUBBLE_SNAPSHOT_DIR")).as_ref()
}

fn root_snapshot_path() -> Option<&'static PathBuf> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| env_path("AQRO_ROOT_SNAPSHOT")).as_ref()
}

fn take_screenshots(ctx: &egui::Context) -> Vec<std::sync::Arc<egui::ColorImage>> {
    ctx.input(|i| {
        i.raw
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
            .collect()
    })
}

/// Composites a premultiplied frame onto an opaque backdrop and saves it.
fn save_over_backdrop(img: &egui::ColorImage, path: &std::path::Path, bg: [u8; 3]) {
    let [w, h] = img.size;
    let mut out = Vec::with_capacity(w * h * 4);
    for px in &img.pixels {
        let a = px.a() as f32 / 255.0;
        for (c, b) in [px.r(), px.g(), px.b()].into_iter().zip(bg) {
            out.push((c as f32 + b as f32 * (1.0 - a)).round().min(255.0) as u8);
        }
        out.push(255);
    }
    if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, out) {
        let _ = buf.save(path);
    }
}

/// Called from the bubble's frame. Returns true if it requested a screenshot (needs a repaint).
pub fn bubble_snapshot_tick(ctx: &egui::Context, last: &mut Option<Instant>, label: &str) -> bool {
    let Some(dir) = bubble_snapshot_dir() else {
        return false;
    };
    static N: AtomicU32 = AtomicU32::new(0);
    for img in take_screenshots(ctx) {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let _ = std::fs::create_dir_all(dir);
        save_over_backdrop(&img, &dir.join(format!("bubble-{n:03}-{label}.png")), [58, 63, 71]);
        let (inner, ppp) = ctx.input(|i| (i.viewport().inner_rect, i.pixels_per_point));
        let line = format!(
            "{n:03} {label} img={}x{} screen_rect={:?} inner_rect={:?} ppp={ppp}\n",
            img.size[0],
            img.size[1],
            ctx.screen_rect().size(),
            inner.map(|r| r.size())
        );
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("frames.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
    if last.is_none_or(|t| t.elapsed() >= Duration::from_millis(700)) {
        *last = Some(Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        return true;
    }
    false
}

/// Called from the root frame.
pub fn root_snapshot_tick(ctx: &egui::Context) {
    let Some(path) = root_snapshot_path() else {
        return;
    };
    static STARTED: OnceLock<Instant> = OnceLock::new();
    static REQUESTED: AtomicU32 = AtomicU32::new(0);
    let started = *STARTED.get_or_init(Instant::now);
    for img in take_screenshots(ctx) {
        let total = img.pixels.len().max(1);
        let translucent = img.pixels.iter().filter(|p| p.a() < 255).count();
        let min_a = img.pixels.iter().map(|p| p.a()).min().unwrap_or(255);
        save_over_backdrop(&img, path, [255, 0, 255]); // magenta would reveal any see-through pixel
        let _ = std::fs::write(
            path.with_extension("txt"),
            format!(
                "size={}x{} translucent_pixels={} ({:.4}%) min_alpha={}\n",
                img.size[0],
                img.size[1],
                translucent,
                translucent as f64 * 100.0 / total as f64,
                min_a
            ),
        );
    }
    if started.elapsed() >= Duration::from_secs(4) && REQUESTED.swap(1, Ordering::Relaxed) == 0 {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
    }
    if REQUESTED.load(Ordering::Relaxed) == 0 {
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}
