use alhazen_core::backend::{Backend, Registry};
use alhazen_core::decode::{
    AacAudioDecoder, AudioBuffer, AudioDecoder, Mp3AudioDecoder, VideoDecoder,
};
use alhazen_core::demux::{
    Codec, ContainerFormat, Demuxer, MatroskaDemuxer, Packet, PcmFormat, StreamInfo, StreamKind,
};
use alhazen_core::ffmpeg::FfmpegCliBackend;
use alhazen_core::source::{FileSource, MediaSource};
use alhazen_core::{OutputPrefs, Player, PlayerConfig, PlayerEvent, PlayerState, VideoFrame};
use anyhow::{Result, anyhow};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::VecDeque;
use std::io::Read;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static NEXT_PREVIEW_TMP_ID: AtomicU64 = AtomicU64::new(1);

pub struct VideoPlayerView {
    player: Option<Player>,
    texture: Option<TextureHandle>,
    rgba_buf: Vec<u8>,
    last_pts: Option<Duration>,
    last_error: Option<String>,
    last_warning: Option<String>,
    opened_path: Option<PathBuf>,
    active_mkv_path: Option<PathBuf>,
    used_ffmpeg_fallback: bool,
    failed_path: Option<(PathBuf, String)>,
    pending_preview: Option<(PathBuf, Receiver<Result<(PathBuf, bool)>>)>,
    pending_preview_cancel: Option<Arc<AtomicBool>>,
    duration_ms: i64,
    last_max_size: Option<(u32, u32)>,
    desired_volume: f32,
    desired_muted: bool,
    desired_speed: f64,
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
            last_warning: None,
            opened_path: None,
            active_mkv_path: None,
            used_ffmpeg_fallback: false,
            failed_path: None,
            pending_preview: None,
            pending_preview_cancel: None,
            duration_ms: 0,
            last_max_size: None,
            desired_volume: 1.0,
            desired_muted: false,
            desired_speed: 1.0,
        }
    }

    pub fn clear_error(&mut self) {
        self.failed_path = None;
        self.last_error = None;
    }

    pub fn invalidate_cache_for(path: &Path) {
        let stem = preview_cache_stem(path);
        let prefix = format!("preview_v2_{}_", stem);
        let cache_dir = app_config::app_data_dir().join("cache");
        if let Ok(entries) = std::fs::read_dir(&cache_dir) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str()
                    && name.starts_with(&prefix)
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Prunes orphaned `.tmp.mkv` files and evicts oldest preview MKVs exceeding `max_bytes` or `max_age_secs`.
    pub fn prune_preview_cache(max_bytes: u64, max_age_secs: u64) {
        let cache_dir = app_config::app_data_dir().join("cache");
        let Ok(entries) = std::fs::read_dir(&cache_dir) else {
            return;
        };
        let now = std::time::SystemTime::now();
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("preview_") {
                continue;
            }
            if name.ends_with(".tmp.mkv") {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            let age_secs = now.duration_since(modified).map(|d| d.as_secs()).unwrap_or(0);
            if age_secs > max_age_secs {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            files.push((p, meta.len(), modified));
        }

        let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
        if total <= max_bytes {
            return;
        }
        // Oldest modified first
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

    pub fn open(&mut self, path: &Path, autoplay: bool) -> Result<()> {
        if self.opened_path.as_deref() == Some(path) && self.player.is_some() {
            return Ok(());
        }
        if let Some((failed, err)) = &self.failed_path
            && failed.as_path() == path
        {
            if err.contains("Install FFmpeg") && media_manager::find_ffmpeg_exe().is_some() {
                self.failed_path = None;
            } else {
                return Err(anyhow!("{}", err));
            }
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

        if let Some((direct, mkv_path, used_fb)) = try_open_direct_or_cached(path, autoplay)? {
            direct.set_volume(self.desired_volume);
            direct.set_muted(self.desired_muted);
            direct.set_speed(self.desired_speed);
            self.duration_ms = direct.duration().map(|d| d.as_millis() as i64).unwrap_or(0);
            self.opened_path = Some(path.to_path_buf());
            self.active_mkv_path = Some(mkv_path);
            self.used_ffmpeg_fallback = used_fb;
            self.last_warning = None;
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
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let res = build_preview_mkv(&ffmpeg, &src, &preview_mkv, &cancel_bg)
                .map(|p| (p, autoplay));
            let _ = tx.send(res);
        });
        self.pending_preview = Some((path.to_path_buf(), rx));
        self.pending_preview_cancel = Some(cancel);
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
                self.pending_preview_cancel = None;
                match open_matroska_with_fallback(&mkv_path, autoplay) {
                    Ok((p, used_fb)) => {
                        p.set_volume(self.desired_volume);
                        p.set_muted(self.desired_muted);
                        p.set_speed(self.desired_speed);
                        self.duration_ms = p.duration().map(|d| d.as_millis() as i64).unwrap_or(0);
                        self.opened_path = Some(src);
                        self.active_mkv_path = Some(mkv_path);
                        self.used_ffmpeg_fallback = used_fb;
                        self.last_warning = None;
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
                self.pending_preview_cancel = None;
                self.failed_path = Some((src, err.to_string()));
                ctx.request_repaint();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let src = src_path.clone();
                self.pending_preview = None;
                self.pending_preview_cancel = None;
                self.failed_path = Some((src, "Preview worker stopped".to_string()));
            }
        }
    }

    pub fn is_preparing_preview(&self) -> bool {
        self.pending_preview.is_some()
    }

    pub fn unload(&mut self) {
        if let Some(cancel) = self.pending_preview_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.player = None;
        self.texture = None;
        self.rgba_buf.clear();
        self.rgba_buf.shrink_to_fit();
        self.last_pts = None;
        self.last_error = None;
        self.last_warning = None;
        self.opened_path = None;
        self.active_mkv_path = None;
        self.used_ffmpeg_fallback = false;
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

    pub fn last_warning(&self) -> Option<&str> {
        self.last_warning.as_deref()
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
        self.player
            .as_ref()
            .map(|p| p.volume())
            .unwrap_or(self.desired_volume)
    }

    pub fn set_volume(&mut self, vol: f32) {
        let clamped = vol.clamp(0.0, 1.0);
        self.desired_volume = clamped;
        if let Some(p) = &self.player {
            p.set_volume(clamped);
        }
    }

    pub fn is_muted(&self) -> bool {
        self.player
            .as_ref()
            .map(|p| p.is_muted())
            .unwrap_or(self.desired_muted)
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.desired_muted = muted;
        if let Some(p) = &self.player {
            p.set_muted(muted);
        }
    }

    pub fn speed(&self) -> f64 {
        self.player
            .as_ref()
            .map(|p| p.speed())
            .unwrap_or(self.desired_speed)
    }

    pub fn set_speed(&mut self, speed: f64) {
        let clamped = speed.clamp(0.25, 2.0);
        self.desired_speed = clamped;
        if let Some(p) = &self.player {
            p.set_speed(clamped);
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
        let mut runtime_error: Option<String> = None;
        let mut audio_warning: Option<String> = None;
        {
            let player = self.player.as_ref()?;

            for ev in player.events().try_iter() {
                match ev {
                    PlayerEvent::Error(err) => {
                        runtime_error = Some(err.to_string());
                    }
                    PlayerEvent::Warning(warn) => {
                        log::warn!("Video player warning: {}", warn);
                        if warn.to_ascii_lowercase().contains("audio") {
                            audio_warning = Some(warn);
                        }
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
        }

        let fallback_trigger = runtime_error.clone().or_else(|| {
            audio_warning.as_ref().and_then(|w| {
                // If an audio decoder failed (not a missing Windows audio device), retry via ffmpeg-cli.
                if !w.to_ascii_lowercase().contains("no audio output") {
                    Some(w.clone())
                } else {
                    None
                }
            })
        });

        if let Some(reason) = fallback_trigger {
            if !self.used_ffmpeg_fallback
                && let Some(mkv_path) = self.active_mkv_path.clone()
                && media_manager::find_ffmpeg_exe().is_some()
            {
                log::warn!(
                    "Primary decoder issue ({}), retrying {} with ffmpeg-cli backend",
                    reason,
                    mkv_path.display()
                );
                let was_playing = self.is_playing();
                let pos = self.position_ms();
                self.used_ffmpeg_fallback = true;
                self.last_max_size = None;
                let cfg = ffmpeg_fallback_player_config(was_playing);
                match open_matroska_player(&mkv_path, cfg) {
                    Ok(p) => {
                        p.set_volume(self.desired_volume);
                        p.set_muted(self.desired_muted);
                        if pos > 0 {
                            p.seek(Duration::from_millis(pos as u64));
                        }
                        self.duration_ms = p.duration().map(|d| d.as_millis() as i64).unwrap_or(self.duration_ms);
                        self.last_error = None;
                        self.last_warning = None;
                        self.player = Some(p);
                        ctx.request_repaint();
                        return self.texture.as_ref();
                    }
                    Err(fb_err) => {
                        if runtime_error.is_some() {
                            self.last_error = Some(format!("{} (FFmpeg fallback: {})", reason, fb_err));
                        } else {
                            self.last_warning = Some(reason);
                        }
                    }
                }
            } else if let Some(err) = runtime_error {
                self.last_error = Some(err);
            } else if let Some(warn) = audio_warning {
                self.last_warning = Some(warn);
            }
        } else if let Some(warn) = audio_warning {
            self.last_warning = Some(warn);
        }

        let player = self.player.as_ref()?;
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

/// Pure-Rust audio backend exposing `alhazen-core`'s compiled `rusty_aac` / `rusty_mp3` + PCM
/// decoders even when the `native` (rav1d) feature is disabled. Validates AAC AudioSpecificConfig
/// eagerly at open time so any unsupported stream cleanly falls back to `ffmpeg-cli`.
struct PureRustAudioBackend;

impl Backend for PureRustAudioBackend {
    fn name(&self) -> &'static str {
        "native-audio"
    }

    fn priority(&self) -> i32 {
        20
    }

    fn supports_container(&self, _: ContainerFormat) -> bool {
        false
    }

    fn open_demuxer(&self, _: ContainerFormat, _: Box<dyn MediaSource>) -> alhazen_core::Result<Box<dyn Demuxer>> {
        Err(alhazen_core::Error::Unsupported("native-audio demuxing"))
    }

    fn supports_video(&self, _: &StreamInfo) -> bool {
        false
    }

    fn open_video_decoder(&self, _: &StreamInfo, _: usize, _: OutputPrefs) -> alhazen_core::Result<Box<dyn VideoDecoder>> {
        Err(alhazen_core::Error::Unsupported("native-audio video"))
    }

    fn supports_audio(&self, stream: &StreamInfo) -> bool {
        stream.kind == StreamKind::Audio
            && matches!(stream.codec, Codec::Aac | Codec::Mp3 | Codec::Pcm(_))
    }

    fn open_audio_decoder(&self, stream: &StreamInfo) -> alhazen_core::Result<Box<dyn AudioDecoder>> {
        match stream.codec {
            Codec::Aac => Ok(Box::new(AacAudioDecoder::new(stream)?)),
            Codec::Mp3 => Ok(Box::new(Mp3AudioDecoder::new(stream)?)),
            Codec::Pcm(fmt) => Ok(Box::new(SimplePcmDecoder::new(stream, fmt)?)),
            _ => Err(alhazen_core::Error::Unsupported("codec")),
        }
    }
}

struct SimplePcmDecoder {
    fmt: PcmFormat,
    rate: u32,
    channels: u16,
    out: VecDeque<AudioBuffer>,
}

impl SimplePcmDecoder {
    fn new(stream: &StreamInfo, fmt: PcmFormat) -> alhazen_core::Result<Self> {
        if !matches!(fmt.bits, 8 | 16 | 24 | 32) {
            return Err(alhazen_core::Error::Unsupported("pcm bit depth"));
        }
        Ok(Self {
            fmt,
            rate: stream.sample_rate.max(1),
            channels: stream.channels.max(1),
            out: VecDeque::new(),
        })
    }
}

impl AudioDecoder for SimplePcmDecoder {
    fn send_packet(&mut self, packet: &Packet) -> alhazen_core::Result<()> {
        if packet.data.is_empty() {
            return Ok(());
        }
        let d = &packet.data;
        let samples: Vec<f32> = match (self.fmt.float, self.fmt.bits, self.fmt.big_endian) {
            (true, 32, false) => d.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
            (true, 32, true) => d.chunks_exact(4).map(|b| f32::from_be_bytes([b[0], b[1], b[2], b[3]])).collect(),
            (false, 16, false) => d.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0).collect(),
            (false, 16, true) => d.chunks_exact(2).map(|b| i16::from_be_bytes([b[0], b[1]]) as f32 / 32_768.0).collect(),
            (false, 24, false) => d.chunks_exact(3).map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0).collect(),
            (false, 24, true) => d.chunks_exact(3).map(|b| (i32::from_be_bytes([b[0], b[1], b[2], 0]) >> 8) as f32 / 8_388_608.0).collect(),
            (false, 32, false) => d.chunks_exact(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0).collect(),
            (false, 32, true) => d.chunks_exact(4).map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0).collect(),
            (false, 8, _) if !self.fmt.signed => d.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect(),
            (false, 8, _) => d.iter().map(|&b| (b as i8) as f32 / 128.0).collect(),
            _ => Vec::new(),
        };
        if !samples.is_empty() {
            self.out.push_back(AudioBuffer {
                samples,
                channels: self.channels,
                rate: self.rate,
                pts: packet.pts,
            });
        }
        Ok(())
    }

    fn receive_samples(&mut self) -> alhazen_core::Result<Option<AudioBuffer>> {
        Ok(self.out.pop_front())
    }

    fn flush(&mut self) {
        self.out.clear();
    }
}

/// Wraps Windows Media Foundation for hardware-accelerated video decoding only, preventing lazy
/// `MfAudioDecoder` failures from preempting pure-Rust AAC or `ffmpeg-cli` audio decoding.
#[cfg(windows)]
struct VideoOnlyMfBackend {
    inner: alhazen_core::mf::MfBackend,
}

#[cfg(windows)]
impl Backend for VideoOnlyMfBackend {
    fn name(&self) -> &'static str {
        "media-foundation-video"
    }

    fn priority(&self) -> i32 {
        self.inner.priority()
    }

    fn supports_container(&self, _: ContainerFormat) -> bool {
        false
    }

    fn open_demuxer(&self, _: ContainerFormat, _: Box<dyn MediaSource>) -> alhazen_core::Result<Box<dyn Demuxer>> {
        Err(alhazen_core::Error::Unsupported("mf video demuxing"))
    }

    fn supports_video(&self, stream: &StreamInfo) -> bool {
        self.inner.supports_video(stream)
    }

    fn open_video_decoder(&self, stream: &StreamInfo, threads: usize, prefs: OutputPrefs) -> alhazen_core::Result<Box<dyn VideoDecoder>> {
        self.inner.open_video_decoder(stream, threads, prefs)
    }

    fn supports_audio(&self, _: &StreamInfo) -> bool {
        false
    }
}

/// Last-resort Windows Media Foundation audio decoder, tried only if both `native-audio` and
/// `ffmpeg-cli` are unavailable or refuse the stream.
#[cfg(windows)]
struct FallbackMfAudioBackend {
    inner: alhazen_core::mf::MfBackend,
}

#[cfg(windows)]
impl Backend for FallbackMfAudioBackend {
    fn name(&self) -> &'static str {
        "media-foundation-audio-fallback"
    }

    fn priority(&self) -> i32 {
        -20
    }

    fn supports_container(&self, _: ContainerFormat) -> bool {
        false
    }

    fn open_demuxer(&self, _: ContainerFormat, _: Box<dyn MediaSource>) -> alhazen_core::Result<Box<dyn Demuxer>> {
        Err(alhazen_core::Error::Unsupported("mf audio demuxing"))
    }

    fn supports_video(&self, _: &StreamInfo) -> bool {
        false
    }

    fn open_video_decoder(&self, _: &StreamInfo, _: usize, _: OutputPrefs) -> alhazen_core::Result<Box<dyn VideoDecoder>> {
        Err(alhazen_core::Error::Unsupported("mf audio-only backend"))
    }

    fn supports_audio(&self, stream: &StreamInfo) -> bool {
        self.inner.supports_audio(stream)
    }

    fn open_audio_decoder(&self, stream: &StreamInfo) -> alhazen_core::Result<Box<dyn AudioDecoder>> {
        self.inner.open_audio_decoder(stream)
    }
}

fn build_player_registry(ffmpeg: &alhazen_core::FfmpegConfig, prefer_hardware: bool) -> Arc<Registry> {
    let mut reg = Registry::empty();
    reg.register(Arc::new(PureRustAudioBackend));
    #[cfg(windows)]
    {
        reg.register(Arc::new(VideoOnlyMfBackend {
            inner: alhazen_core::mf::MfBackend::new(prefer_hardware),
        }));
    }
    if ffmpeg.enabled {
        reg.register(Arc::new(FfmpegCliBackend::new(ffmpeg.clone())));
    }
    #[cfg(windows)]
    {
        reg.register(Arc::new(FallbackMfAudioBackend {
            inner: alhazen_core::mf::MfBackend::new(false),
        }));
    }
    #[cfg(not(windows))]
    let _ = prefer_hardware;
    Arc::new(reg)
}

fn default_player_config(autoplay: bool) -> PlayerConfig {
    let mut cfg = PlayerConfig::default();
    cfg.autoplay = autoplay;
    cfg.prefer_hardware = true;
    cfg.auto_fallback = true;
    let ffmpeg = media_manager::find_ffmpeg_exe();
    cfg.ffmpeg.enabled = ffmpeg.is_some();
    cfg.ffmpeg.path = ffmpeg;
    cfg.registry = Some(build_player_registry(&cfg.ffmpeg, true));
    cfg
}

fn ffmpeg_fallback_player_config(autoplay: bool) -> PlayerConfig {
    let mut cfg = PlayerConfig::default();
    cfg.autoplay = autoplay;
    cfg.prefer_hardware = false;
    cfg.auto_fallback = false;
    cfg.backend_order = Some(vec!["ffmpeg-cli"]);
    let ffmpeg = media_manager::find_ffmpeg_exe();
    cfg.ffmpeg.enabled = ffmpeg.is_some();
    cfg.ffmpeg.path = ffmpeg;
    cfg.ffmpeg.hwaccel = false;
    cfg.registry = Some(build_player_registry(&cfg.ffmpeg, false));
    cfg
}

fn open_matroska_player(path: &Path, cfg: PlayerConfig) -> Result<Player> {
    let file_src = FileSource::open(path)?;
    let demuxer = MatroskaDemuxer::open(Box::new(file_src))?;
    Ok(Player::open_with_demuxer(Box::new(demuxer), true, cfg)?)
}

fn open_matroska_with_fallback(path: &Path, autoplay: bool) -> Result<(Player, bool)> {
    let primary_cfg = default_player_config(autoplay);
    match open_matroska_player(path, primary_cfg) {
        Ok(p) => Ok((p, false)),
        Err(primary_err) => {
            if media_manager::find_ffmpeg_exe().is_some() {
                let fb_cfg = ffmpeg_fallback_player_config(autoplay);
                if let Ok(p) = open_matroska_player(path, fb_cfg) {
                    return Ok((p, true));
                }
            }
            Err(primary_err)
        }
    }
}

fn preview_cache_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("clip")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn preview_cache_path(path: &Path) -> PathBuf {
    let stem = preview_cache_stem(path);
    let file_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    app_config::app_data_dir()
        .join("cache")
        .join(format!("preview_v2_{}_{}.mkv", stem, file_len))
}

fn try_open_direct_or_cached(path: &Path, autoplay: bool) -> Result<Option<(Player, PathBuf, bool)>> {
    let is_ebml = is_matroska_file(path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if is_ebml || ext == "mkv" || ext == "webm" {
        let (p, used_fb) = open_matroska_with_fallback(path, autoplay)?;
        return Ok(Some((p, path.to_path_buf(), used_fb)));
    }

    let preview_mkv = preview_cache_path(path);
    if preview_mkv.is_file()
        && std::fs::metadata(&preview_mkv).map(|m| m.len()).unwrap_or(0) > 1024
        && is_matroska_file(&preview_mkv)
    {
        if let Ok((p, used_fb)) = open_matroska_with_fallback(&preview_mkv, autoplay) {
            return Ok(Some((p, preview_mkv, used_fb)));
        }
        let _ = std::fs::remove_file(&preview_mkv);
    }

    Ok(None)
}

fn run_ffmpeg_cancellable(cmd: &mut Command, cancel: &AtomicBool) -> Result<Output> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let stderr_handle = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.read_to_end(&mut buf);
            buf
        })
    });

    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(h) = stderr_handle {
                let _ = h.join();
            }
            return Err(anyhow!("Preview cancelled"));
        }
        if let Some(s) = child.try_wait()? {
            break s;
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(Output {
        status,
        stdout: Vec::new(),
        stderr,
    })
}

fn build_preview_mkv(
    ffmpeg: &Path,
    path: &Path,
    preview_mkv: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Preview cancelled"));
    }
    if let Some(parent) = preview_mkv.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_id = NEXT_PREVIEW_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let stem = preview_mkv
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    let tmp_mkv = preview_mkv.with_file_name(format!("{}.tmp.{}.{}.mkv", stem, std::process::id(), tmp_id));
    let _ = std::fs::remove_file(&tmp_mkv);

    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args([
        "-y",
        "-v",
        "error",
        "-fflags",
        "+genpts",
        "-i",
        path.to_string_lossy().as_ref(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c",
        "copy",
        "-avoid_negative_ts",
        "make_zero",
        "-max_muxing_queue_size",
        "4096",
        tmp_mkv.to_string_lossy().as_ref(),
    ]);
    let copy_out = match run_ffmpeg_cancellable(&mut cmd, cancel) {
        Ok(out) => out,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_mkv);
            return Err(e);
        }
    };

    if copy_out.status.success()
        && String::from_utf8_lossy(&copy_out.stderr).trim().is_empty()
        && !cancel.load(Ordering::Relaxed)
        && media_manager::verify_video_playable(ffmpeg, &tmp_mkv)
    {
        if preview_mkv.exists() {
            let _ = std::fs::remove_file(preview_mkv);
        }
        std::fs::rename(&tmp_mkv, preview_mkv)?;
        return Ok(preview_mkv.to_path_buf());
    }
    let _ = std::fs::remove_file(&tmp_mkv);
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("Preview cancelled"));
    }

    // Fallback: rebuild a clean CFR preview MKV if the source MP4 has broken timestamps/bitstream.
    let mut trans_cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        trans_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    trans_cmd.args([
        "-y",
        "-v",
        "error",
        "-fflags",
        "+genpts+discardcorrupt",
        "-err_detect",
        "ignore_err",
        "-i",
        path.to_string_lossy().as_ref(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-avoid_negative_ts",
        "make_zero",
        "-fps_mode",
        "cfr",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-profile:v",
        "high",
        "-bf",
        "0",
        "-crf",
        "22",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-max_muxing_queue_size",
        "4096",
        tmp_mkv.to_string_lossy().as_ref(),
    ]);
    let trans_out = match run_ffmpeg_cancellable(&mut trans_cmd, cancel) {
        Ok(out) => out,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_mkv);
            return Err(e);
        }
    };

    if !trans_out.status.success()
        || cancel.load(Ordering::Relaxed)
        || !media_manager::verify_video_playable(ffmpeg, &tmp_mkv)
    {
        let _ = std::fs::remove_file(&tmp_mkv);
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("Preview cancelled"));
        }
        let stderr = String::from_utf8_lossy(&trans_out.stderr);
        return Err(anyhow!("FFmpeg failed to prepare preview: {}", stderr.trim()));
    }
    if preview_mkv.exists() {
        let _ = std::fs::remove_file(preview_mkv);
    }
    std::fs::rename(&tmp_mkv, preview_mkv)?;
    Ok(preview_mkv.to_path_buf())
}

pub fn open_player_for_path(path: &Path, mut cfg: PlayerConfig) -> Result<Player> {
    let ffmpeg = media_manager::find_ffmpeg_exe();
    cfg.ffmpeg.enabled = ffmpeg.is_some();
    cfg.ffmpeg.path = ffmpeg;
    if cfg.registry.is_none() {
        cfg.registry = Some(build_player_registry(&cfg.ffmpeg, cfg.prefer_hardware));
    }
    if let Some((p, _, _)) = try_open_direct_or_cached(path, cfg.autoplay)? {
        return Ok(p);
    }
    if let Some(ffmpeg) = &cfg.ffmpeg.path {
        let preview_mkv = preview_cache_path(path);
        let cancel = AtomicBool::new(false);
        build_preview_mkv(ffmpeg, path, &preview_mkv, &cancel)?;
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
