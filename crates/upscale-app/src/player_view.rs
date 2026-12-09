use alhazen_core::demux::MatroskaDemuxer;
use alhazen_core::source::FileSource;
use alhazen_core::{Player, PlayerConfig, PlayerEvent, PlayerState, VideoFrame};
use anyhow::{Result, anyhow};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::io::Read;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct VideoPlayerView {
    player: Option<Player>,
    texture: Option<TextureHandle>,
    rgba_buf: Vec<u8>,
    last_pts: Option<Duration>,
    last_error: Option<String>,
    opened_path: Option<PathBuf>,
    failed_path: Option<(PathBuf, String)>,
    pending_preview: Option<(PathBuf, Receiver<Result<(PathBuf, bool)>>)>,
    duration_ms: i64,
    last_max_size: Option<(u32, u32)>,
}

impl Default for VideoPlayerView {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoPlayerView {
    pub fn new() -> Self {
        Self {
            player: None,
            texture: None,
            rgba_buf: Vec::new(),
            last_pts: None,
            last_error: None,
            opened_path: None,
            failed_path: None,
            pending_preview: None,
            duration_ms: 0,
            last_max_size: None,
        }
    }

    pub fn open(&mut self, path: &Path, autoplay: bool) -> Result<()> {
        if self.opened_path.as_deref() == Some(path) && self.player.is_some() {
            return Ok(());
        }
        if let Some((failed, err)) = &self.failed_path
            && failed.as_path() == path
        {
            return Err(anyhow!("{}", err));
        }
        if let Some((pending, _)) = &self.pending_preview
            && pending.as_path() == path
        {
            return Ok(());
        }
        self.unload();

        if !path.is_file() {
            let msg = format!("Video file not found: {}", path.display());
            self.failed_path = Some((path.to_path_buf(), msg.clone()));
            return Err(anyhow!(msg));
        }

        if let Some(direct) = try_open_direct_or_cached(path, autoplay)? {
            self.duration_ms = direct.duration().map(|d| d.as_millis() as i64).unwrap_or(0);
            self.opened_path = Some(path.to_path_buf());
            self.player = Some(direct);
            return Ok(());
        }

        let Some(ffmpeg) = media_manager::find_ffmpeg_exe() else {
            let msg = "Install FFmpeg in Settings to play MP4 clips directly".to_string();
            self.failed_path = Some((path.to_path_buf(), msg.clone()));
            return Err(anyhow!(msg));
        };

        let src = path.to_path_buf();
        let preview_mkv = preview_cache_path(path);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let res = build_preview_mkv(&ffmpeg, &src, &preview_mkv).map(|p| (p, autoplay));
            let _ = tx.send(res);
        });
        self.pending_preview = Some((path.to_path_buf(), rx));
        Ok(())
    }

    pub fn poll_pending_open(&mut self, ctx: &Context) {
        let Some((src_path, rx)) = &self.pending_preview else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((mkv_path, autoplay))) => {
                let src = src_path.clone();
                self.pending_preview = None;
                let mut cfg = default_player_config(autoplay);
                cfg.ffmpeg.path = media_manager::find_ffmpeg_exe();
                match open_matroska_player(&mkv_path, cfg) {
                    Ok(p) => {
                        self.duration_ms = p.duration().map(|d| d.as_millis() as i64).unwrap_or(0);
                        self.opened_path = Some(src);
                        self.player = Some(p);
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        self.failed_path = Some((src, msg));
                    }
                }
                ctx.request_repaint();
            }
            Ok(Err(err)) => {
                let src = src_path.clone();
                self.pending_preview = None;
                self.failed_path = Some((src, err.to_string()));
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let src = src_path.clone();
                self.pending_preview = None;
                self.failed_path = Some((src, "Preview worker stopped".to_string()));
            }
        }
    }

    pub fn is_preparing_preview(&self) -> bool {
        self.pending_preview.is_some()
    }

    pub fn unload(&mut self) {
        self.player = None;
        self.texture = None;
        self.rgba_buf.clear();
        self.rgba_buf.shrink_to_fit();
        self.last_pts = None;
        self.last_error = None;
        self.opened_path = None;
        self.failed_path = None;
        self.pending_preview = None;
        self.duration_ms = 0;
        self.last_max_size = None;
    }

    pub fn opened_path(&self) -> Option<&Path> {
        self.opened_path.as_deref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn is_playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|p| p.state() == PlayerState::Playing)
    }

    pub fn toggle_play_pause(&self) {
        if let Some(p) = &self.player {
            match p.state() {
                PlayerState::Playing => p.pause(),
                PlayerState::Ended => {
                    p.seek(Duration::ZERO);
                    p.play();
                }
                _ => p.play(),
            }
        }
    }

    pub fn seek_ms(&self, ms: i64) {
        if let Some(p) = &self.player {
            p.seek(Duration::from_millis(ms.max(0) as u64));
        }
    }

    pub fn position_ms(&self) -> i64 {
        self.player
            .as_ref()
            .map(|p| p.position().as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn duration_ms(&self) -> i64 {
        if let Some(p) = &self.player
            && let Some(d) = p.duration()
        {
            return d.as_millis() as i64;
        }
        self.duration_ms
    }

    pub fn volume(&self) -> f32 {
        self.player.as_ref().map(|p| p.volume()).unwrap_or(1.0)
    }

    pub fn set_volume(&self, vol: f32) {
        if let Some(p) = &self.player {
            p.set_volume(vol.clamp(0.0, 1.0));
        }
    }

    pub fn is_muted(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.is_muted())
    }

    pub fn set_muted(&self, muted: bool) {
        if let Some(p) = &self.player {
            p.set_muted(muted);
        }
    }

    pub fn set_target_display_size(&mut self, w: u32, h: u32) {
        let clamped = (w.max(320), h.max(180));
        if self.last_max_size != Some(clamped)
            && let Some(p) = &self.player
        {
            p.set_max_output_size(Some(clamped));
            self.last_max_size = Some(clamped);
        }
    }

    pub fn update_frame(&mut self, ctx: &Context) -> Option<&TextureHandle> {
        let player = self.player.as_ref()?;

        for ev in player.events().try_iter() {
            match ev {
                PlayerEvent::Error(err) => {
                    self.last_error = Some(err.to_string());
                }
                PlayerEvent::StateChanged(PlayerState::Playing) => {
                    self.last_error = None;
                }
                PlayerEvent::FrameReady | PlayerEvent::Ended => {
                    ctx.request_repaint();
                }
                _ => {}
            }
        }

        if player.state() == PlayerState::Playing {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        if let Some(VideoFrame::Bgra {
            width,
            height,
            bgra,
            pts,
        }) = player.current_frame()
            && self.last_pts != Some(pts)
        {
            let w = width as usize;
            let h = height as usize;
            let expected = w * h * 4;
            if bgra.len() >= expected && w > 0 && h > 0 {
                self.rgba_buf.resize(expected, 0);
                for (dst, src) in self
                    .rgba_buf
                    .chunks_exact_mut(4)
                    .zip(bgra[..expected].chunks_exact(4))
                {
                    dst[0] = src[2];
                    dst[1] = src[1];
                    dst[2] = src[0];
                    dst[3] = src[3];
                }
                let image = ColorImage::from_rgba_unmultiplied([w, h], &self.rgba_buf);
                match &mut self.texture {
                    Some(tex) => tex.set(image, TextureOptions::LINEAR),
                    None => {
                        self.texture =
                            Some(ctx.load_texture("upscale_video_frame", image, TextureOptions::LINEAR));
                    }
                }
                self.last_pts = Some(pts);
            }
        }

        self.texture.as_ref()
    }
}

fn default_player_config(autoplay: bool) -> PlayerConfig {
    let mut cfg = PlayerConfig::default();
    cfg.autoplay = autoplay;
    cfg.prefer_hardware = true;
    cfg.auto_fallback = true;
    cfg
}

fn open_matroska_player(path: &Path, cfg: PlayerConfig) -> Result<Player> {
    let file_src = FileSource::open(path)?;
    let demuxer = MatroskaDemuxer::open(Box::new(file_src))?;
    Ok(Player::open_with_demuxer(Box::new(demuxer), true, cfg)?)
}

fn preview_cache_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("clip")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>();
    let file_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    app_config::app_data_dir()
        .join("cache")
        .join(format!("preview_{}_{}.mkv", stem, file_len))
}

fn try_open_direct_or_cached(path: &Path, autoplay: bool) -> Result<Option<Player>> {
    let mut cfg = default_player_config(autoplay);
    cfg.ffmpeg.path = media_manager::find_ffmpeg_exe();
    let is_ebml = is_matroska_file(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if is_ebml || ext == "mkv" || ext == "webm" {
        return Ok(Some(open_matroska_player(path, cfg)?));
    }

    let preview_mkv = preview_cache_path(path);
    if preview_mkv.is_file()
        && std::fs::metadata(&preview_mkv).map(|m| m.len()).unwrap_or(0) > 1024
    {
        return Ok(Some(open_matroska_player(&preview_mkv, cfg)?));
    }

    Ok(None)
}

fn build_preview_mkv(ffmpeg: &Path, path: &Path, preview_mkv: &Path) -> Result<PathBuf> {
    if let Some(parent) = preview_mkv.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let status = cmd
        .args([
            "-y",
            "-v",
            "error",
            "-i",
            path.to_string_lossy().as_ref(),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c",
            "copy",
            preview_mkv.to_string_lossy().as_ref(),
        ])
        .status()?;
    if !status.success() {
        return Err(anyhow!("FFmpeg failed to prepare preview"));
    }
    Ok(preview_mkv.to_path_buf())
}

pub fn open_player_for_path(path: &Path, mut cfg: PlayerConfig) -> Result<Player> {
    cfg.ffmpeg.path = media_manager::find_ffmpeg_exe();
    if let Some(p) = try_open_direct_or_cached(path, cfg.autoplay)? {
        return Ok(p);
    }
    if let Some(ffmpeg) = &cfg.ffmpeg.path {
        let preview_mkv = preview_cache_path(path);
        build_preview_mkv(ffmpeg, path, &preview_mkv)?;
        return open_matroska_player(&preview_mkv, cfg);
    }
    Err(anyhow!(
        "Install FFmpeg in Settings to play MP4 clips directly"
    ))
}

fn is_matroska_file(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == [0x1A, 0x45, 0xDF, 0xA3]
}

pub fn probe_playback_headlessly(path: &Path) -> Result<(u32, u32, String)> {
    let mut cfg = PlayerConfig::default();
    cfg.autoplay = true;
    cfg.prefer_hardware = true;
    cfg.auto_fallback = true;

    let player = open_player_for_path(path, cfg)?;
    let start = std::time::Instant::now();
    let timeout = Duration::from_secs(6);

    while start.elapsed() < timeout {
        for ev in player.events().try_iter() {
            if let PlayerEvent::Error(e) = ev {
                anyhow::bail!("Player error: {}", e);
            }
        }
        if let Some(frame) = player.current_frame() {
            let (w, h) = frame.size();
            if w > 0 && h > 0 {
                let stats = player.stats();
                return Ok((
                    w,
                    h,
                    format!(
                        "backend={:?} conversion={}",
                        stats.video_backend, stats.conversion
                    ),
                ));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    anyhow::bail!("Timed out waiting for first frame from {}", path.display())
}
