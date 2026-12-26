use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Grid dimensions for the Timeline hover scrub sprite sheet (5 cols × 4 rows = 20 frames).
pub const STRIP_COLS: usize = 5;
pub const STRIP_ROWS: usize = 4;
pub const STRIP_FRAME_COUNT: usize = STRIP_COLS * STRIP_ROWS;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ThumbKind {
    Card,
    Strip,
}

struct ThumbJob {
    video_path: PathBuf,
    cache_path: PathBuf,
    duration_ms: i64,
    kind: ThumbKind,
}

struct ThumbResult {
    key: (PathBuf, ThumbKind),
    image: Option<ColorImage>,
}

const MAX_CARD_TEXTURES: usize = 80;
const MAX_STRIP_TEXTURES: usize = 4;

enum Slot {
    Pending,
    Ready { tex: TextureHandle, last_used: u64 },
    Failed,
}

/// Asynchronous, single-worker thumbnail & hover-strip cache for Library cards and Timeline scrubbing.
/// Uses 0% CPU when idle; bounds GPU VRAM via LRU eviction and never blocks the UI thread.
pub struct ThumbnailCache {
    slots: HashMap<(PathBuf, ThumbKind), Slot>,
    access_tick: u64,
    job_tx: Sender<ThumbJob>,
    res_rx: Receiver<ThumbResult>,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbnailCache {
    pub fn new() -> Self {
        let (job_tx, job_rx) = channel::<ThumbJob>();
        let (res_tx, res_rx) = channel::<ThumbResult>();

        std::thread::Builder::new()
            .name("upscale-thumb-worker".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let img = load_or_generate_thumb(&job);
                    let _ = res_tx.send(ThumbResult {
                        key: (job.video_path, job.kind),
                        image: img,
                    });
                }
            })
            .ok();

        Self {
            slots: HashMap::new(),
            access_tick: 0,
            job_tx,
            res_rx,
        }
    }

    /// Drains any completed thumbnail decodes from the background worker and uploads them as GPU textures.
    pub fn poll(&mut self, ctx: &Context) {
        let mut updated = false;
        while let Ok(res) = self.res_rx.try_recv() {
            match res.image {
                Some(color_img) => {
                    let kind = res.key.1;
                    let name = format!(
                        "thumb_{}_{}",
                        if kind == ThumbKind::Card { "card" } else { "strip" },
                        res.key.0.file_name().and_then(|n| n.to_str()).unwrap_or("vid")
                    );
                    let tex = ctx.load_texture(name, color_img, TextureOptions::LINEAR);
                    self.access_tick = self.access_tick.wrapping_add(1);
                    self.slots.insert(
                        res.key,
                        Slot::Ready {
                            tex,
                            last_used: self.access_tick,
                        },
                    );
                    self.evict_lru(kind);
                    updated = true;
                }
                None => {
                    self.slots.insert(res.key, Slot::Failed);
                }
            }
        }
        if updated {
            ctx.request_repaint();
        }
    }

    fn evict_lru(&mut self, kind: ThumbKind) {
        let limit = match kind {
            ThumbKind::Card => MAX_CARD_TEXTURES,
            ThumbKind::Strip => MAX_STRIP_TEXTURES,
        };
        let mut ready: Vec<((PathBuf, ThumbKind), u64)> = self
            .slots
            .iter()
            .filter_map(|(k, v)| match v {
                Slot::Ready { last_used, .. } if k.1 == kind => Some((k.clone(), *last_used)),
                _ => None,
            })
            .collect();
        if ready.len() <= limit {
            return;
        }
        ready.sort_by_key(|(_, ts)| *ts);
        let to_evict = ready.len() - limit;
        for (k, _) in ready.into_iter().take(to_evict) {
            self.slots.remove(&k);
        }
    }

    /// Returns a 160×90 card thumbnail for a Library video, queueing background extraction if needed.
    pub fn card_thumb(&mut self, video_path: &Path, duration_ms: i64) -> Option<&TextureHandle> {
        self.get_or_queue(video_path, duration_ms, ThumbKind::Card)
    }

    /// Returns a 5×4 (20-frame) hover-scrub sprite sheet for the currently open Timeline video.
    pub fn hover_strip(&mut self, video_path: &Path, duration_ms: i64) -> Option<&TextureHandle> {
        self.get_or_queue(video_path, duration_ms, ThumbKind::Strip)
    }

    fn get_or_queue(
        &mut self,
        video_path: &Path,
        duration_ms: i64,
        kind: ThumbKind,
    ) -> Option<&TextureHandle> {
        let key = (video_path.to_path_buf(), kind);
        if !self.slots.contains_key(&key) {
            if !video_path.is_file() {
                self.slots.insert(key.clone(), Slot::Failed);
                return None;
            }
            let cache_path = thumb_cache_path(video_path, kind);
            self.slots.insert(key.clone(), Slot::Pending);
            let _ = self.job_tx.send(ThumbJob {
                video_path: video_path.to_path_buf(),
                cache_path,
                duration_ms,
                kind,
            });
            return None;
        }
        self.access_tick = self.access_tick.wrapping_add(1);
        let tick = self.access_tick;
        match self.slots.get_mut(&key) {
            Some(Slot::Ready { tex, last_used }) => {
                *last_used = tick;
                Some(tex)
            }
            _ => None,
        }
    }

    /// Removes cached card & strip JPEGs for a deleted video.
    pub fn invalidate_for(video_path: &Path) {
        let stem = thumb_stem(video_path);
        let dir = thumbs_dir();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let p_card = format!("card_{}_", stem);
            let p_strip = format!("strip_{}_", stem);
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && (name.starts_with(&p_card) || name.starts_with(&p_strip))
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Prunes old thumbnail JPEGs exceeding `max_bytes` or `max_age_secs` (safe to run on background thread).
    pub fn prune(max_bytes: u64, max_age_secs: u64) {
        let dir = thumbs_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let now = std::time::SystemTime::now();
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            let age = now.duration_since(modified).map(|d| d.as_secs()).unwrap_or(0);
            if age > max_age_secs {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            files.push((p, meta.len(), modified));
        }
        let mut total: u64 = files.iter().map(|(_, l, _)| *l).sum();
        if total <= max_bytes {
            return;
        }
        files.sort_by_key(|(_, _, m)| *m);
        for (p, len, _) in files {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(&p).is_ok() {
                total = total.saturating_sub(len);
            }
        }
    }
}

fn thumbs_dir() -> PathBuf {
    app_config::app_data_dir().join("cache").join("thumbs")
}

fn thumb_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("clip")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn thumb_cache_path(video_path: &Path, kind: ThumbKind) -> PathBuf {
    let stem = thumb_stem(video_path);
    let len = std::fs::metadata(video_path).map(|m| m.len()).unwrap_or(0);
    let prefix = match kind {
        ThumbKind::Card => "card",
        ThumbKind::Strip => "strip",
    };
    thumbs_dir().join(format!("{}_{}_{}.jpg", prefix, stem, len))
}

fn load_or_generate_thumb(job: &ThumbJob) -> Option<ColorImage> {
    if job.cache_path.is_file()
        && let Some(img) = decode_jpeg_to_color_image(&job.cache_path)
    {
        return Some(img);
    }

    let ffmpeg = media_manager::find_ffmpeg_exe()?;
    let _ = std::fs::create_dir_all(thumbs_dir());
    let tmp_path = job.cache_path.with_extension("tmp.jpg");

    let ok = match job.kind {
        ThumbKind::Card => generate_card_jpeg(&ffmpeg, &job.video_path, &tmp_path, job.duration_ms),
        ThumbKind::Strip => {
            generate_strip_jpeg(&ffmpeg, &job.video_path, &tmp_path, job.duration_ms)
        }
    };

    if !ok {
        let _ = std::fs::remove_file(&tmp_path);
        return None;
    }

    let _ = std::fs::rename(&tmp_path, &job.cache_path);
    decode_jpeg_to_color_image(&job.cache_path)
}

fn generate_card_jpeg(ffmpeg: &Path, video: &Path, out: &Path, duration_ms: i64) -> bool {
    let seek_secs = if duration_ms > 4_000 {
        ((duration_ms as f64 / 1000.0) * 0.15).clamp(2.0, 20.0)
    } else {
        0.5
    };
    let status = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            &format!("{:.2}", seek_secs),
            "-i",
        ])
        .arg(video)
        .args([
            "-vframes",
            "1",
            "-vf",
            "scale=160:90:force_original_aspect_ratio=increase,crop=160:90",
            "-q:v",
            "6",
        ])
        .arg(out)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    status.is_ok_and(|s| s.success()) && out.is_file()
}

fn generate_strip_jpeg(ffmpeg: &Path, video: &Path, out: &Path, duration_ms: i64) -> bool {
    let dur_secs = (duration_ms.max(2_000) as f64) / 1000.0;
    let fps = (STRIP_FRAME_COUNT as f64 / dur_secs).clamp(0.005, 10.0);
    let vf = format!(
        "fps={:.5},scale=160:90:force_original_aspect_ratio=decrease,pad=160:90:(ow-iw)/2:(oh-ih)/2:black,tile={}x{}",
        fps, STRIP_COLS, STRIP_ROWS
    );
    let status = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(video)
        .args(["-vf", &vf, "-frames:v", "1", "-q:v", "7"])
        .arg(out)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    status.is_ok_and(|s| s.success()) && out.is_file()
}

fn decode_jpeg_to_color_image(path: &Path) -> Option<ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
