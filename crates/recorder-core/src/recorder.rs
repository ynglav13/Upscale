use crate::capabilities::{SystemCapabilities, probe_capabilities};
use crate::encoder::create_configured_video_encoder;
use crate::windows_enum::{CapturableWindow, find_discord_window, find_valorant_window};
use anyhow::{Result, anyhow};
use app_config::{
    AppSettings, AudioCaptureMode, MicFilterMode, QualityPreset, RateControlMode, app_data_dir,
};
use chrono::Utc;
use libobs_simple::sources::windows::{
    MonitorCaptureSourceBuilder, ObsDisplayCaptureMethod, ObsWindowCaptureMethod,
    ObsWindowPriority, WindowCaptureSourceBuilder,
};
use libobs_wrapper::capabilities::{SourceTypeInfo, ListValue, PropertyKind};
use libobs_wrapper::context::ObsContext;
use libobs_wrapper::data::audio::{AudioEncoderSlot, AudioMixIndex, AudioMixMask, LinearVolume};
use libobs_wrapper::data::output::{
    ObsOutputPipeline, ObsOutputStatisticsExt, ObsOutputTrait, ObsReplayBufferOutputRef,
};
use libobs_wrapper::data::video::ObsVideoInfoBuilder;
use libobs_wrapper::data::ObsDataSetters;
use libobs_wrapper::encoders::audio::ObsAudioEncoder;
use libobs_wrapper::encoders::video::ObsVideoEncoder;
use libobs_wrapper::enums::ObsBoundsType;
use libobs_wrapper::graphics::Vec2;
use libobs_wrapper::scenes::{ObsTransformInfoBuilder, SceneItemTrait};
use libobs_wrapper::settings::SettingsSchema;
use libobs_wrapper::sources::{ObsSourceAudioExt, ObsSourceBuilder, ObsSourceRef, ObsSourceTrait};
use libobs_wrapper::utils::{ObsPath, OutputInfo, StartupInfo, StartupPaths};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RecordingSessionInfo {
    pub output_path: PathBuf,
    pub started_at_epoch_ms: i64,
    pub encoder_id: String,
    pub capture_source: String,
    pub is_livestream: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RecorderHealthStats {
    pub total_frames: u64,
    pub dropped_frames: u64,
    pub total_bytes: u64,
    pub is_active: bool,
    pub is_reconnecting: bool,
    pub is_replay: bool,
    pub is_livestream: bool,
}

pub struct RecorderEngine {
    context: ObsContext,
    active_scene: Option<libobs_wrapper::scenes::ObsSceneRef>,
    current_video_cfg: (u32, u32, u32),
    active_pipeline: Option<ObsOutputPipeline>,
    active_replay: Option<ObsReplayBufferOutputRef>,
    active_session: Option<RecordingSessionInfo>,
}

fn ensure_even_dimensions(w: u32, h: u32) -> (u32, u32) {
    let ew = (w.max(640) & !1).max(640);
    let eh = (h.max(360) & !1).max(360);
    (ew, eh)
}

impl RecorderEngine {
    pub fn new(settings: &AppSettings) -> Result<Self> {
        let (raw_w, raw_h) = settings.video.resolution.dimensions(1920, 1080);
        let (w, h) = ensure_even_dimensions(raw_w, raw_h);
        let fps = settings.video.fps.clamp(24, 240);
        let context = create_obs_context(w, h, fps)?;
        Ok(Self {
            context,
            active_scene: None,
            current_video_cfg: (w, h, fps),
            active_pipeline: None,
            active_replay: None,
            active_session: None,
        })
    }

    pub fn probe_capabilities(&self) -> Result<SystemCapabilities> {
        probe_capabilities(&self.context)
    }

    pub fn is_recording(&self) -> bool {
        let starting_rtmp = self
            .active_pipeline
            .is_some()
            && self.active_session.as_ref().is_some_and(|s| {
                s.is_livestream && (Utc::now().timestamp_millis() - s.started_at_epoch_ms) < 10_000
            });
        starting_rtmp
            || self
                .active_pipeline
                .as_ref()
                .map(|p| {
                    let active = p.is_active().unwrap_or(false);
                    let reconn = p
                        .output()
                        .status_snapshot()
                        .map(|s| s.reconnecting)
                        .unwrap_or(false);
                    active || reconn
                })
                .unwrap_or(false)
            || self.is_replay_active()
    }

    pub fn is_replay_active(&self) -> bool {
        self.active_replay
            .as_ref()
            .and_then(|r| r.is_active().ok())
            .unwrap_or(false)
    }

    pub fn replay_handle(&self) -> Option<ObsReplayBufferOutputRef> {
        self.active_replay.clone()
    }

    pub fn health_stats(&self) -> Option<RecorderHealthStats> {
        let is_livestream = self
            .active_session
            .as_ref()
            .is_some_and(|s| s.is_livestream);
        if let Some(p) = &self.active_pipeline
            && let Ok(snap) = p.output().status_snapshot()
        {
            return Some(RecorderHealthStats {
                total_frames: snap.total_output_frames,
                dropped_frames: snap.dropped_network_frames.value().copied().unwrap_or(0),
                total_bytes: snap.total_bytes.value().copied().unwrap_or(0),
                is_active: snap.active,
                is_reconnecting: snap.reconnecting,
                is_replay: false,
                is_livestream,
            });
        }
        if let Some(r) = &self.active_replay
            && let Ok(snap) = r.status_snapshot()
        {
            return Some(RecorderHealthStats {
                total_frames: snap.total_output_frames,
                dropped_frames: 0,
                total_bytes: snap.total_bytes.value().copied().unwrap_or(0),
                is_active: snap.active,
                is_reconnecting: false,
                is_replay: true,
                is_livestream: false,
            });
        }
        None
    }

    pub fn active_session(&self) -> Option<&RecordingSessionInfo> {
        self.active_session.as_ref()
    }

    fn setup_capture_scene_and_encoders(
        &mut self,
        settings: &AppSettings,
        prefer_valorant: bool,
        fallback_window: Option<&CapturableWindow>,
        force_display: bool,
    ) -> Result<(
        String,
        String,
        Arc<ObsVideoEncoder>,
        Vec<Arc<ObsAudioEncoder>>,
    )> {
        let session_tag = Utc::now().timestamp_millis();

        let target_window = if force_display {
            None
        } else if prefer_valorant {
            find_valorant_window().or_else(|| fallback_window.cloned())
        } else {
            fallback_window.cloned().or_else(find_valorant_window)
        };
        log::info!(
            "recorder[1/8]: target_window={:?}",
            target_window.as_ref().map(|w| (&w.exe_name, w.width, w.height))
        );

        let (base_w, base_h) = target_window
            .as_ref()
            .map(|w| (w.width.max(640), w.height.max(360)))
            .unwrap_or((1920, 1080));
        let (raw_out_w, raw_out_h) = settings.video.resolution.dimensions(base_w, base_h);
        let (out_w, out_h) = ensure_even_dimensions(raw_out_w, raw_out_h);
        let fps = settings.video.fps.clamp(24, 240);

        if let Some(scene) = &mut self.active_scene {
            let _ = scene.clear();
        }

        if self.current_video_cfg != (out_w, out_h, fps) {
            log::info!("recorder[2/8]: reset_video {}x{}@{}fps", out_w, out_h, fps);
            let ovi = ObsVideoInfoBuilder::new()
                .base_width(out_w)
                .base_height(out_h)
                .output_width(out_w)
                .output_height(out_h)
                .fps_num(fps)
                .fps_den(1)
                .build();
            self.context.reset_video(ovi)?;
            self.current_video_cfg = (out_w, out_h, fps);
        }

        let mut scene = match self.active_scene.clone() {
            Some(existing) => {
                existing.set_to_channel(0)?;
                existing
            }
            None => {
                let created = self.context.scene("upscale_main_scene", Some(0))?;
                self.active_scene = Some(created.clone());
                created
            }
        };

        let mix_combined = AudioMixIndex::new(0).map_err(|e| anyhow!("{e}"))?;
        let mix_game = AudioMixIndex::new(1).map_err(|e| anyhow!("{e}"))?;
        let mix_mic = AudioMixIndex::new(2).map_err(|e| anyhow!("{e}"))?;
        let mix_discord = AudioMixIndex::new(3).map_err(|e| anyhow!("{e}"))?;
        let mix_desktop = AudioMixIndex::new(4).map_err(|e| anyhow!("{e}"))?;

        let game_mix_mask = AudioMixMask::empty()
            .with_mix(mix_combined)
            .with_mix(mix_game);
        let discord_mix_mask = AudioMixMask::empty()
            .with_mix(mix_combined)
            .with_mix(mix_discord);
        let desktop_mix_mask = AudioMixMask::empty()
            .with_mix(mix_combined)
            .with_mix(mix_game)
            .with_mix(mix_desktop);
        let game_vol = (settings.audio.game_volume_pct.min(150) as f32) / 100.0;

        let capture_source_label: String;
        let bounds_type = if settings.video.auto_stretch_16_9 {
            ObsBoundsType::Stretch
        } else {
            ObsBoundsType::ScaleInner
        };

        let audio_mode = settings.audio.capture_mode;
        let capture_per_process = matches!(
            audio_mode,
            AudioCaptureMode::GameOnly | AudioCaptureMode::GameAndDiscord
        );

        if let Some(win) = &target_window {
            log::info!("recorder[3/8]: adding WGC window capture ({})", win.obs_id);
            let builder = self
                .context
                .source_builder::<WindowCaptureSourceBuilder, _>(format!(
                    "upscale_game_capture_{}",
                    session_tag
                ))?
                .set_window_raw(win.obs_id.as_str())
                .set_priority(ObsWindowPriority::Executable)
                .set_capture_method(ObsWindowCaptureMethod::MethodWgc)
                .set_client_area(true)
                .set_cursor(settings.video.capture_cursor);

            let scene_item = builder.add_to_scene(&mut scene)?;
            let transform = ObsTransformInfoBuilder::new()
                .set_pos(Vec2::new(0.0, 0.0))
                .set_bounds(Vec2::new(out_w as f32, out_h as f32))
                .set_bounds_type(bounds_type)
                .build_with_fallback(&scene_item)?;
            scene_item.set_transform_info(&transform)?;

            log::info!("recorder[4/8]: adding game/discord audio (mode={:?})", audio_mode);
            if capture_per_process {
                // Dedicated WASAPI Application Audio Capture (wasapi_process_output_capture)
                // is far more reliable for Valorant than window_capture's BETA capture_audio flag.
                let game_audio_ok = add_process_audio(
                    &self.context,
                    &mut scene,
                    "upscale_game_audio",
                    session_tag,
                    &win.obs_id,
                    game_mix_mask,
                    game_vol,
                )
                .unwrap_or(false);

                if !game_audio_ok {
                    log::warn!(
                        "wasapi_process_output_capture unavailable for {}; falling back to desktop audio",
                        win.exe_name
                    );
                    add_desktop_audio(
                        &self.context,
                        &mut scene,
                        session_tag,
                        game_mix_mask,
                        game_vol,
                    )?;
                } else if audio_mode == AudioCaptureMode::GameAndDiscord {
                    let _ = add_discord_audio(
                        &self.context,
                        &mut scene,
                        session_tag,
                        discord_mix_mask,
                        game_vol,
                    );
                }
            } else {
                add_desktop_audio(
                    &self.context,
                    &mut scene,
                    session_tag,
                    desktop_mix_mask,
                    game_vol,
                )?;
            }

            capture_source_label = format!("WGC Window ({})", win.exe_name);
        } else {
            let monitors = MonitorCaptureSourceBuilder::get_monitors()?;
            let monitor = settings
                .manual_capture_monitor_id
                .as_deref()
                .and_then(|wanted| monitors.iter().find(|m| m.name == wanted))
                .or_else(|| monitors.iter().find(|m| m.is_primary))
                .or_else(|| monitors.first())
                .cloned();
            log::info!(
                "recorder[3/8]: adding WGC monitor capture (monitor={:?})",
                monitor.as_ref().map(|m| (&m.name, m.width, m.height, m.is_primary))
            );
            let mut builder = self
                .context
                .source_builder::<MonitorCaptureSourceBuilder, _>(format!(
                    "upscale_monitor_capture_{}",
                    session_tag
                ))?
                .set_capture_method(ObsDisplayCaptureMethod::MethodWgc)
                .set_capture_cursor(settings.video.capture_cursor);
            if let Some(m) = monitor {
                builder = builder.set_monitor(&m);
            }
            let scene_item = builder.add_to_scene(&mut scene)?;
            let transform = ObsTransformInfoBuilder::new()
                .set_pos(Vec2::new(0.0, 0.0))
                .set_bounds(Vec2::new(out_w as f32, out_h as f32))
                .set_bounds_type(bounds_type)
                .build_with_fallback(&scene_item)?;
            scene_item.set_transform_info(&transform)?;

            log::info!("recorder[4/8]: adding desktop audio");
            add_desktop_audio(
                &self.context,
                &mut scene,
                session_tag,
                desktop_mix_mask,
                game_vol,
            )?;
            capture_source_label = "WGC Display".to_string();
        }

        log::info!(
            "recorder[5/8]: adding mic audio (enabled={} filter={:?})",
            settings.audio.record_microphone,
            settings.audio.mic_filter_mode
        );
        let _has_mic = if settings.audio.record_microphone {
            add_mic_audio(
                &mut self.context,
                &mut scene,
                session_tag,
                settings.audio.mic_device_id.as_deref(),
                AudioMixMask::empty().with_mix(mix_combined).with_mix(mix_mic),
                (settings.audio.mic_volume_pct.min(150) as f32) / 100.0,
                settings.audio.mic_filter_mode,
                settings.audio.mic_gate_threshold_db,
            )?
        } else {
            false
        };

        log::info!("recorder[6/8]: creating video encoder ({:?})", settings.video.codec);
        let (video_encoder, encoder_id) =
            create_configured_video_encoder(&self.context, &settings.video)?;

        log::info!("recorder[7/8]: creating 5 AAC encoders (video={})", encoder_id);
        let caps = self.context.capabilities()?;
        let aac_type = caps
            .select_audio_encoder()
            .codec("aac")
            .matches()
            .into_iter()
            .next()
            .cloned()
            .ok_or_else(|| anyhow!("Khong tim thay AAC audio encoder"))?;

        let audio_bitrate = settings.audio.audio_bitrate_kbps.clamp(96, 320) as i64;
        let enc_combined = create_aac_encoder(
            &self.context,
            &aac_type,
            &format!("upscale_aac_0_{}", session_tag),
            audio_bitrate,
            mix_combined,
        )?;
        let enc_game = create_aac_encoder(
            &self.context,
            &aac_type,
            &format!("upscale_aac_1_{}", session_tag),
            audio_bitrate,
            mix_game,
        )?;
        let enc_mic = create_aac_encoder(
            &self.context,
            &aac_type,
            &format!("upscale_aac_2_{}", session_tag),
            audio_bitrate,
            mix_mic,
        )?;
        let enc_discord = create_aac_encoder(
            &self.context,
            &aac_type,
            &format!("upscale_aac_3_{}", session_tag),
            audio_bitrate,
            mix_discord,
        )?;
        let enc_desktop = create_aac_encoder(
            &self.context,
            &aac_type,
            &format!("upscale_aac_4_{}", session_tag),
            audio_bitrate,
            mix_desktop,
        )?;

        let audio_encoders = vec![enc_combined, enc_game, enc_mic, enc_discord, enc_desktop];

        Ok((capture_source_label, encoder_id, video_encoder, audio_encoders))
    }

    pub fn start_screen_recording(
        &mut self,
        settings: &AppSettings,
        output_path: &Path,
    ) -> Result<RecordingSessionInfo> {
        self.start_recording_inner(settings, output_path, false, None, true)
    }

    pub fn start_recording(
        &mut self,
        settings: &AppSettings,
        output_path: &Path,
        prefer_valorant: bool,
        fallback_window: Option<&CapturableWindow>,
    ) -> Result<RecordingSessionInfo> {
        self.start_recording_inner(settings, output_path, prefer_valorant, fallback_window, false)
    }

    fn start_recording_inner(
        &mut self,
        settings: &AppSettings,
        output_path: &Path,
        prefer_valorant: bool,
        fallback_window: Option<&CapturableWindow>,
        force_display: bool,
    ) -> Result<RecordingSessionInfo> {
        if self.is_recording() {
            return Err(anyhow!("Phien quay dang hoat dong"));
        }

        if settings.youtube_stream.enabled {
            let stream_key = settings.youtube_stream.stream_key.trim();
            if stream_key.is_empty() {
                return Err(anyhow!(
                    "YouTube Stream Key is empty — Sign in with Google or paste a Stream Key in Settings -> YouTube Live"
                ));
            }
            let rtmp_url = {
                let u = settings.youtube_stream.rtmp_url.trim();
                if u.is_empty() {
                    "rtmp://a.rtmp.youtube.com/live2"
                } else {
                    u
                }
            };

            // Use Recording video settings when synced, or dedicated Stream Encoder settings when separated.
            let mut stream_settings = settings.clone();
            if !settings.youtube_stream.sync_encoder_with_recording {
                stream_settings.video.resolution = settings.youtube_stream.stream_resolution;
                stream_settings.video.fps = settings.youtube_stream.stream_fps.clamp(24, 120);
                stream_settings.video.codec = settings.youtube_stream.stream_codec;
                if !settings.youtube_stream.stream_nvenc_preset.is_empty() {
                    stream_settings.video.nvenc_preset =
                        settings.youtube_stream.stream_nvenc_preset.clone();
                }
            }
            stream_settings.video.rate_control = RateControlMode::Cbr;
            stream_settings.video.quality_preset = QualityPreset::Custom;
            stream_settings.video.custom_bitrate_kbps =
                settings.youtube_stream.bitrate_kbps.clamp(2_500, 25_000);

            let (capture_source_label, encoder_id, video_encoder, audio_encoders) =
                self.setup_capture_scene_and_encoders(
                    &stream_settings,
                    prefer_valorant,
                    fallback_window,
                    force_display,
                )?;

            log::info!("recorder[8/8]: building & starting YouTube RTMP stream ({})", rtmp_url);
            let service_type = self
                .context
                .service_type("rtmp_custom")?
                .ok_or_else(|| anyhow!("OBS rtmp_custom service unavailable (rtmp-services.dll missing)"))?;
            let mut svc_settings = service_type.default_settings_mut()?;
            svc_settings.set_string("server", rtmp_url)?;
            svc_settings.set_string("key", stream_key)?;
            let service = self.context.create_service(
                &service_type,
                format!("upscale_yt_svc_{}", Utc::now().timestamp_millis()),
                Some(svc_settings),
            )?;

            let caps = self.context.capabilities()?;
            let output_type = caps
                .outputs()
                .iter()
                .find(|o| o.id() == "rtmp_output")
                .cloned()
                .ok_or_else(|| anyhow!("OBS rtmp_output unavailable (obs-outputs.dll missing)"))?;
            let out_settings = output_type.default_settings_mut()?;

            let mut pipeline = self
                .context
                .output_pipeline(
                    &output_type,
                    format!("upscale_rtmp_{}", Utc::now().timestamp_millis()),
                    Some(out_settings),
                )
                .service(service)
                .video_encoder(video_encoder);

            // RTMP carries a single stereo audio track (mix 0 = combined Game + Discord + Mic).
            if let Some(combined_audio) = audio_encoders.into_iter().next() {
                pipeline = pipeline.audio_encoder_at_slot(
                    AudioEncoderSlot::new(0).map_err(|e| anyhow!("{e}"))?,
                    combined_audio,
                );
            }

            let built = pipeline.build()?;
            built.start()?;
            log::info!("recorder: YouTube RTMP stream started OK");

            let info = RecordingSessionInfo {
                output_path: PathBuf::new(),
                started_at_epoch_ms: Utc::now().timestamp_millis(),
                encoder_id,
                capture_source: format!("{} · YouTube Live", capture_source_label),
                is_livestream: true,
            };
            self.active_pipeline = Some(built);
            self.active_session = Some(info.clone());
            return Ok(info);
        }

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let (capture_source_label, encoder_id, video_encoder, audio_encoders) =
            self.setup_capture_scene_and_encoders(
                settings,
                prefer_valorant,
                fallback_window,
                force_display,
            )?;

        log::info!("recorder[8/8]: building & starting ffmpeg_muxer ({})", output_path.display());
        let caps = self.context.capabilities()?;
        let output_type = caps
            .outputs()
            .iter()
            .find(|o| o.id() == "ffmpeg_muxer")
            .cloned()
            .ok_or_else(|| anyhow!("Khong tim thay ffmpeg_muxer trong OBS"))?;

        let mut out_settings = output_type.default_settings_mut()?;
        out_settings.set_string("path", ObsPath::new(output_path.to_string_lossy().as_ref()).build())?;

        let mut pipeline = self
            .context
            .output_pipeline(&output_type, format!("upscale_out_{}", Utc::now().timestamp_millis()), Some(out_settings))
            .video_encoder(video_encoder);

        for (idx, enc) in audio_encoders.into_iter().enumerate() {
            pipeline = pipeline.audio_encoder_at_slot(AudioEncoderSlot::new(idx).map_err(|e| anyhow!("{e}"))?, enc);
        }

        let built = pipeline.build()?;
        built.start()?;
        log::info!("recorder: ffmpeg_muxer started OK");

        let info = RecordingSessionInfo {
            output_path: output_path.to_path_buf(),
            started_at_epoch_ms: Utc::now().timestamp_millis(),
            encoder_id,
            capture_source: capture_source_label,
            is_livestream: false,
        };
        self.active_pipeline = Some(built);
        self.active_session = Some(info.clone());
        Ok(info)
    }

    pub fn start_screen_replay_buffer(
        &mut self,
        settings: &AppSettings,
        output_dir: &Path,
    ) -> Result<RecordingSessionInfo> {
        self.start_replay_buffer_inner(settings, output_dir, false, None, true)
    }

    pub fn start_replay_buffer(
        &mut self,
        settings: &AppSettings,
        output_dir: &Path,
        prefer_valorant: bool,
        fallback_window: Option<&CapturableWindow>,
    ) -> Result<RecordingSessionInfo> {
        self.start_replay_buffer_inner(settings, output_dir, prefer_valorant, fallback_window, false)
    }

    fn start_replay_buffer_inner(
        &mut self,
        settings: &AppSettings,
        output_dir: &Path,
        prefer_valorant: bool,
        fallback_window: Option<&CapturableWindow>,
        force_display: bool,
    ) -> Result<RecordingSessionInfo> {
        if self.is_recording() {
            return Err(anyhow!("Phien quay dang hoat dong"));
        }
        std::fs::create_dir_all(output_dir)?;

        let (capture_source_label, encoder_id, video_encoder, audio_encoders) =
            self.setup_capture_scene_and_encoders(settings, prefer_valorant, fallback_window, force_display)?;

        let caps = self.context.capabilities()?;
        let replay_type = caps
            .outputs()
            .iter()
            .find(|o| o.id() == "replay_buffer")
            .cloned()
            .ok_or_else(|| anyhow!("Khong tim thay replay_buffer trong OBS"))?;

        let mut out_settings = replay_type.default_settings_mut()?;
        out_settings.set_string("directory", ObsPath::new(output_dir.to_string_lossy().as_ref()).build())?;
        out_settings.set_string("format", "Replay_%CCYY%MM%DD_%hh%mm%ss")?;
        out_settings.set_string("extension", "mkv")?;
        out_settings.set_int("max_time_sec", settings.storage.replay_buffer_sec.clamp(15, 300) as i64)?;
        out_settings.set_int("max_size_mb", 2048)?;

        let replay = self.context.replay_buffer(OutputInfo::new(
            "replay_buffer",
            format!("upscale_replay_{}", Utc::now().timestamp_millis()),
            Some(out_settings),
            None,
        ))?;

        replay.set_video_encoder(video_encoder)?;
        for (idx, enc) in audio_encoders.into_iter().enumerate() {
            replay.set_audio_encoder(enc, idx)?;
        }
        replay.start()?;

        let info = RecordingSessionInfo {
            output_path: output_dir.to_path_buf(),
            started_at_epoch_ms: Utc::now().timestamp_millis(),
            encoder_id,
            capture_source: format!("{} · Replay Buffer", capture_source_label),
            is_livestream: false,
        };
        self.active_replay = Some(replay);
        self.active_session = Some(info.clone());
        Ok(info)
    }

    pub fn stop_recording(&mut self) -> Result<Option<RecordingSessionInfo>> {
        if let Some(replay) = self.active_replay.take() {
            if replay.is_active().unwrap_or(false) {
                replay.stop_with_timeout(Duration::from_secs(15))?;
            }
            if let Some(scene) = &mut self.active_scene {
                let _ = scene.clear();
            }
            return Ok(self.active_session.take());
        }
        let Some(pipeline) = self.active_pipeline.take() else {
            return Ok(self.active_session.take());
        };
        if pipeline.is_active().unwrap_or(false) {
            pipeline.output().stop_with_timeout(Duration::from_secs(20))?;
        }
        if let Some(scene) = &mut self.active_scene {
            let _ = scene.clear();
        }
        Ok(self.active_session.take())
    }
}

fn create_obs_context(w: u32, h: u32, fps: u32) -> Result<ObsContext> {
    let exe_dir = std::env::current_exe()?
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let paths = StartupPaths::new(
        ObsPath::new(exe_dir.join("data/libobs").to_string_lossy().as_ref()),
        ObsPath::new(exe_dir.join("obs-plugins/64bit").to_string_lossy().as_ref()),
        ObsPath::new(
            exe_dir
                .join("data/obs-plugins/%module%")
                .to_string_lossy()
                .as_ref(),
        ),
    );

    let obs_cfg = app_data_dir().join("obs-config");
    std::fs::create_dir_all(&obs_cfg)?;

    let ovi = ObsVideoInfoBuilder::new()
        .base_width(w)
        .base_height(h)
        .output_width(w)
        .output_height(h)
        .fps_num(fps)
        .fps_den(1)
        .build();

    let ctx = StartupInfo::new()
        .set_startup_paths(paths)
        .set_module_config_path(ObsPath::new(obs_cfg.to_string_lossy().as_ref()))
        .set_video_info(ovi)
        .start()?;
    Ok(ctx)
}

fn create_aac_encoder(
    context: &ObsContext,
    aac_type: &libobs_wrapper::capabilities::EncoderTypeInfo,
    name: &str,
    bitrate_kbps: i64,
    mix: AudioMixIndex,
) -> Result<std::sync::Arc<libobs_wrapper::encoders::audio::ObsAudioEncoder>> {
    let mut settings = aac_type.default_settings_mut()?;
    settings.set_int("bitrate", bitrate_kbps)?;
    let enc = context.create_audio_encoder_for_mix(aac_type, name, Some(settings), mix)?;
    Ok(enc)
}

fn add_process_audio(
    context: &ObsContext,
    scene: &mut libobs_wrapper::scenes::ObsSceneRef,
    source_prefix: &str,
    session_tag: i64,
    window_obs_id: &str,
    mix_mask: AudioMixMask,
    volume: f32,
) -> Result<bool> {
    let Some(proc_type) = context.source_type("wasapi_process_output_capture")? else {
        return Ok(false);
    };
    let mut settings = proc_type.default_settings_mut()?;
    settings.set_string("window", window_obs_id)?;
    // 2 = WINDOW_PRIORITY_EXE: match by executable name (e.g. VALORANT-Win64-Shipping.exe / Discord.exe)
    settings.set_int("priority", 2)?;
    let source: ObsSourceRef = context.create_source(
        &proc_type,
        format!("{}_{}", source_prefix, session_tag),
        Some(settings),
    )?;
    let _ = source.set_audio_mixes(mix_mask);
    if let Ok(v) = LinearVolume::new(volume) {
        let _ = source.set_volume(v);
    }
    scene.add(source)?;
    Ok(true)
}

fn add_discord_audio(
    context: &ObsContext,
    scene: &mut libobs_wrapper::scenes::ObsSceneRef,
    session_tag: i64,
    mix_mask: AudioMixMask,
    volume: f32,
) -> Result<()> {
    let window_obs_id = find_discord_window()
        .map(|w| w.obs_id)
        .unwrap_or_else(|| "Discord:Chrome_WidgetWin_1:Discord.exe".to_string());
    let _ = add_process_audio(
        context,
        scene,
        "upscale_discord_audio",
        session_tag,
        &window_obs_id,
        mix_mask,
        volume,
    )?;
    Ok(())
}

fn add_desktop_audio(
    context: &ObsContext,
    scene: &mut libobs_wrapper::scenes::ObsSceneRef,
    session_tag: i64,
    mix_mask: AudioMixMask,
    volume: f32,
) -> Result<()> {
    let Some(audio_type) = context.source_type("wasapi_output_capture")? else {
        return Ok(());
    };
    let mut settings = audio_type.default_settings_mut()?;
    settings.set_string("device_id", "default")?;
    let source: ObsSourceRef = context.create_source(
        &audio_type,
        format!("upscale_desktop_audio_{}", session_tag),
        Some(settings),
    )?;
    let _ = source.set_audio_mixes(mix_mask);
    if let Ok(v) = LinearVolume::new(volume) {
        let _ = source.set_volume(v);
    }
    scene.add(source)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn add_mic_audio(
    context: &mut ObsContext,
    scene: &mut libobs_wrapper::scenes::ObsSceneRef,
    session_tag: i64,
    device_id: Option<&str>,
    mix_mask: AudioMixMask,
    volume: f32,
    filter_mode: MicFilterMode,
    gate_threshold_db: i32,
) -> Result<bool> {
    let Some(mic_type) = context.source_type("wasapi_input_capture")? else {
        return Ok(false);
    };
    let mut settings = mic_type.default_settings_mut()?;
    settings.set_string("device_id", device_id.unwrap_or("default"))?;
    let source: ObsSourceRef = context.create_source(
        &mic_type,
        format!("upscale_mic_audio_{}", session_tag),
        Some(settings),
    )?;
    let _ = source.set_audio_mixes(mix_mask);
    if let Ok(v) = LinearVolume::new(volume) {
        let _ = source.set_volume(v);
    }
    attach_mic_filters(context, &source, session_tag, filter_mode, gate_threshold_db);
    scene.add(source)?;
    Ok(true)
}

fn attach_mic_filters(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    session_tag: i64,
    mode: MicFilterMode,
    gate_threshold_db: i32,
) {
    if mode == MicFilterMode::Off {
        log::info!("Mic filter mode: Off (raw microphone)");
        return;
    }
    let Ok(caps) = context.capabilities() else {
        log::warn!("Failed to read OBS capabilities while attaching mic filters");
        return;
    };
    let filters = caps.filter_types();
    let threshold = gate_threshold_db.clamp(-60, -15) as f64;
    let mut attached: Vec<&'static str> = Vec::new();

    match mode {
        MicFilterMode::Off => {}
        MicFilterMode::CleanVoice => {
            attach_clean_voice_chain(context, source, filters, session_tag, threshold, &mut attached);
        }
        MicFilterMode::NoiseGate => {
            if attach_noise_gate(context, source, filters, session_tag, threshold) {
                attached.push("noise_gate");
            } else if attach_expander(context, source, filters, session_tag, threshold) {
                attached.push("expander");
            }
            if attach_compressor(context, source, filters, session_tag) {
                attached.push("compressor");
            }
            if attach_limiter(context, source, filters, session_tag) {
                attached.push("limiter");
            }
        }
        MicFilterMode::Rnnoise => {
            if attach_rnnoise(context, source, filters, session_tag) {
                attached.push("rnnoise");
            } else {
                log::warn!("OBS RNNoise filter unavailable (obs-filters.dll missing or outdated)");
            }
            if attach_noise_gate(context, source, filters, session_tag, threshold) {
                attached.push("noise_gate");
            } else if attach_expander(context, source, filters, session_tag, threshold) {
                attached.push("expander");
            }
            if attach_limiter(context, source, filters, session_tag) {
                attached.push("limiter");
            }
        }
        MicFilterMode::NvidiaBroadcast => {
            if attach_nvidia_broadcast(context, source, filters, session_tag) {
                attached.push("nvidia_rtx_ai");
            } else if attach_rnnoise(context, source, filters, session_tag) {
                log::warn!(
                    "NVIDIA Broadcast Audio Effects SDK not detected; falling back to OBS RNNoise AI"
                );
                attached.push("rnnoise");
            } else {
                log::warn!("Neither NVIDIA Broadcast nor RNNoise filter is available");
            }
            if attach_expander(context, source, filters, session_tag, threshold) {
                attached.push("expander");
            }
            if attach_limiter(context, source, filters, session_tag) {
                attached.push("limiter");
            }
        }
    }

    if attached.is_empty() {
        log::warn!(
            "No OBS mic filters were attached for mode {:?} — verify obs-plugins/64bit/obs-filters.dll and data/obs-plugins/obs-filters exist",
            mode
        );
    } else {
        log::info!(
            "Attached mic filter chain ({:?}, floor={} dB): {}",
            mode,
            threshold as i32,
            attached.join(" -> ")
        );
    }
}

fn attach_clean_voice_chain(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
    threshold_db: f64,
    attached: &mut Vec<&'static str>,
) {
    // Stage 1: Built-in OBS RNNoise AI removes fan/AC/static/keyboard noise cleanly without
    // loading external NVIDIA Broadcast SDK DLLs (which can crash on driver/SDK ABI mismatches).
    if attach_rnnoise(context, source, filters, session_tag) {
        attached.push("rnnoise");
    }
    // Stage 2: Smooth expander attenuates residual breath/bumps between sentences.
    if attach_expander(context, source, filters, session_tag, threshold_db) {
        attached.push("expander");
    } else if attach_noise_gate(context, source, filters, session_tag, threshold_db) {
        attached.push("noise_gate");
    }
    // Stage 3: Gentle compressor (0 dB makeup gain so noise floor is never boosted) + peak limiter.
    if attach_compressor(context, source, filters, session_tag) {
        attached.push("compressor");
    }
    if attach_limiter(context, source, filters, session_tag) {
        attached.push("limiter");
    }
}

fn find_filter<'a>(filters: &'a [SourceTypeInfo], id: &str) -> Option<&'a SourceTypeInfo> {
    filters.iter().find(|f| f.id() == id)
}

fn list_has_string_value(schema: &SettingsSchema, key: &str, needle: &str) -> Option<String> {
    let prop = schema.property(key)?;
    if let PropertyKind::List { items, .. } = &prop.kind {
        for item in items {
            if let ListValue::String(v) = &item.value
                && !item.disabled
                && v.eq_ignore_ascii_case(needle)
            {
                return Some(v.clone());
            }
        }
    }
    None
}

fn list_find_string_containing(
    schema: &SettingsSchema,
    key: &str,
    substrings: &[&str],
) -> Option<String> {
    let prop = schema.property(key)?;
    if let PropertyKind::List { items, .. } = &prop.kind {
        for item in items {
            if item.disabled {
                continue;
            }
            if let ListValue::String(v) = &item.value {
                let lower = v.to_ascii_lowercase();
                if substrings.iter().any(|s| lower.contains(s)) {
                    return Some(v.clone());
                }
            }
        }
    }
    None
}

fn attach_expander(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
    threshold_db: f64,
) -> bool {
    let Some(ft) = find_filter(filters, "expander_filter") else {
        return false;
    };
    let Ok(mut f_settings) = ft.default_settings_mut() else {
        return false;
    };
    // Set standard OBS expander_filter keys directly — never call settings_schema_for() on
    // obs-filters.dll types because obs_properties_apply_settings invokes plugin callbacks with NULL data.
    let _ = f_settings.set_string("presets", "expander");
    let _ = f_settings.set_double("ratio", 4.0);
    let _ = f_settings.set_double("threshold", threshold_db);
    let _ = f_settings.set_int("attack_time", 8);
    let _ = f_settings.set_int("release_time", 100);
    let _ = f_settings.set_double("output_gain", 0.0);
    let _ = f_settings.set_string("detector", "RMS");
    match context.create_filter(
        ft,
        format!("upscale_mic_expander_{}", session_tag),
        Some(f_settings),
    ) {
        Ok(filter) => source.apply_filter(&filter).is_ok(),
        Err(_) => false,
    }
}

fn attach_noise_gate(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
    open_threshold_db: f64,
) -> bool {
    let Some(ft) = find_filter(filters, "noise_gate_filter") else {
        return false;
    };
    let Ok(mut f_settings) = ft.default_settings_mut() else {
        return false;
    };
    let close_db = (open_threshold_db - 4.0).clamp(-90.0, -6.0);
    let open_db = open_threshold_db.clamp(-84.0, -2.0);
    let _ = f_settings.set_double("close_threshold", close_db);
    let _ = f_settings.set_double("open_threshold", open_db);
    let _ = f_settings.set_int("attack_time", 12);
    let _ = f_settings.set_int("hold_time", 180);
    let _ = f_settings.set_int("release_time", 150);
    match context.create_filter(
        ft,
        format!("upscale_mic_gate_{}", session_tag),
        Some(f_settings),
    ) {
        Ok(filter) => source.apply_filter(&filter).is_ok(),
        Err(_) => false,
    }
}

fn attach_compressor(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
) -> bool {
    let Some(ft) = find_filter(filters, "compressor_filter") else {
        return false;
    };
    let Ok(mut f_settings) = ft.default_settings_mut() else {
        return false;
    };
    let _ = f_settings.set_double("ratio", 2.5);
    let _ = f_settings.set_double("threshold", -16.0);
    let _ = f_settings.set_int("attack_time", 6);
    let _ = f_settings.set_int("release_time", 80);
    // Keep output_gain at 0 dB so background noise is never boosted back up.
    let _ = f_settings.set_double("output_gain", 0.0);
    match context.create_filter(
        ft,
        format!("upscale_mic_comp_{}", session_tag),
        Some(f_settings),
    ) {
        Ok(filter) => source.apply_filter(&filter).is_ok(),
        Err(_) => false,
    }
}

fn attach_limiter(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
) -> bool {
    let Some(ft) = find_filter(filters, "limiter_filter") else {
        return false;
    };
    let Ok(mut f_settings) = ft.default_settings_mut() else {
        return false;
    };
    let _ = f_settings.set_double("threshold", -2.0);
    let _ = f_settings.set_int("release_time", 60);
    match context.create_filter(
        ft,
        format!("upscale_mic_limiter_{}", session_tag),
        Some(f_settings),
    ) {
        Ok(filter) => source.apply_filter(&filter).is_ok(),
        Err(_) => false,
    }
}

fn attach_rnnoise(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
) -> bool {
    // Only use noise_suppress_filter_v2 with RNNoise; never fall back to Speex (sounds underwater).
    let Some(ft) = find_filter(filters, "noise_suppress_filter_v2") else {
        return false;
    };
    let Ok(schema) = ft.settings_schema() else {
        return false;
    };
    let Some(rnnoise_val) = list_has_string_value(&schema, "method", "rnnoise") else {
        return false;
    };
    let Ok(mut f_settings) = ft.default_settings_mut() else {
        return false;
    };
    let _ = f_settings.set_string("method", rnnoise_val.as_str());
    match context.create_filter(
        ft,
        format!("upscale_mic_rnnoise_{}", session_tag),
        Some(f_settings),
    ) {
        Ok(filter) => source.apply_filter(&filter).is_ok(),
        Err(_) => false,
    }
}

fn attach_nvidia_broadcast(
    context: &mut ObsContext,
    source: &ObsSourceRef,
    filters: &[SourceTypeInfo],
    session_tag: i64,
) -> bool {
    // OBS 30+ exposes NVIDIA Audio Effects as its own filter (`nvafx_filter` or `nvidia_audio_effects_filter`),
    // while older builds expose it under `noise_suppress_filter_v2` method `"nvafx"`.
    for candidate_id in [
        "nvafx_filter",
        "nvidia_audio_effects_filter",
        "noise_suppress_filter_v2",
    ] {
        let Some(ft) = find_filter(filters, candidate_id) else {
            continue;
        };
        let Ok(schema) = ft.settings_schema() else {
            continue;
        };
        let Some(method_val) = list_find_string_containing(&schema, "method", &["nvafx", "denoising"]) else {
            continue;
        };
        let Ok(mut f_settings) = ft.default_settings_mut() else {
            continue;
        };
        let _ = f_settings.set_string("method", method_val.as_str());
        let _ = f_settings.set_double("intensity", 0.90);
        if let Ok(filter) = context.create_filter(
            ft,
            format!("upscale_mic_nvafx_{}", session_tag),
            Some(f_settings),
        ) && source.apply_filter(&filter).is_ok()
        {
            return true;
        }
    }
    false
}
