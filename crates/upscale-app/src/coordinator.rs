use crate::discord_rpc::{DiscordRpc, RpcActivity, RpcButton};
use crate::ron_bridge::{
    self, RonBridgeStatus, RonLiveState, clear_stale_state_file, detect_bridge_status,
    install_or_update_bridge_blocking, read_live_state,
};
use crate::ui::toast_overlay::{ToastKind, ToastOverlay};
use crate::ui::tracker_overlay::{TrackerOverlay, TrackerOverlayState};
use crate::updater::{
    PreparedUpdate, UpdateManifest, UpdateState, apply_prepared_update_and_relaunch,
    check_for_updates_blocking, download_and_prepare_update_blocking,
};
use anyhow::Result;
use app_config::{
    AppSettings, CaptureMode, ClipRecord, Database, HighlightEventRecord, HighlightKind, MatchRecord,
};
use chrono::Utc;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use media_manager::{
    ClipExportOptions, analyze_match_details_with_t0, build_merged_highlight_ranges,
    compile_highlight_reel_with_options, convert_to_compact_mp4, cut_clip_with_options,
    download_ffmpeg_blocking, enforce_storage_quota, find_ffmpeg_exe, repair_video_to_clean_mp4,
    total_recordings_bytes,
};
use recorder_core::{
    CapturableWindow, RecorderEngine, RecordingSessionInfo, SystemCapabilities,
    find_foreground_window, list_capturable_windows,
};
use riot_detector::{
    ActiveMatchContext, DetectorEvent, LiveMatchPhase, LiveTrackerSnapshot, MatchSyncStatus,
    SessionLoopState, WakerCallback, default_shooter_log_path, find_match_t0_from_rounds,
    probe_match_details_blocking, spawn_riot_watcher_with_waker,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone)]
pub enum BackgroundResult {
    ClipExported(Result<ClipRecord, String>),
    HighlightReelCompiled(Result<ClipRecord, String>),
    MatchProbeFinished {
        match_db_id: i64,
        status: Result<MatchSyncStatus, String>,
        manual: bool,
    },
    FfmpegDownloaded(Result<PathBuf, String>),
    UpdateChecked(Result<Option<UpdateManifest>, String>),
    UpdatePrepared(Result<PreparedUpdate, String>),
    AutoHighlightsProcessed {
        match_db_id: i64,
        clips: Vec<ClipRecord>,
        deleted_vod: Option<PathBuf>,
        remuxed_vod: Option<PathBuf>,
        finished_conversion: bool,
    },
    ReplaySaved(Result<(PathBuf, i64, String, String, String, String, String), String>),
    DiscordShared(Result<String, String>),
    RonBridgeInstalled(Result<PathBuf, String>),
    LolLiveState(Option<crate::lol_bridge::LolLiveState>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiCommand {
    None,
    HideForInGameStealth,
    ShowWindow,
}

pub struct Coordinator {
    pub settings: AppSettings,
    pub db: Database,
    pub recorder: Option<RecorderEngine>,
    pub capabilities: SystemCapabilities,
    pub riot_state: SessionLoopState,
    pub riot_status_text: String,
    pub active_match: Option<ActiveMatchContext>,
    pub active_match_db_id: Option<i64>,
    pub active_game: Option<(String, String, CapturableWindow)>,
    pub recording_game_name: Option<String>,
    pub ron_bridge_status: RonBridgeStatus,
    pub ron_live_state: Option<RonLiveState>,
    pub live_tracker: Option<LiveTrackerSnapshot>,
    pub tracker_overlay_visible: bool,
    pub matches: Vec<MatchRecord>,
    pub clips: Vec<ClipRecord>,
    pub highlights_cache: HashMap<i64, Vec<HighlightEventRecord>>,
    pub used_storage_bytes: u64,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffmpeg_downloading: bool,
    pub clip_busy: bool,
    pub update_state: UpdateState,
    pub pending_update: Option<PreparedUpdate>,
    pub banner_message: Option<String>,
    riot_rx: UnboundedReceiver<DetectorEvent>,
    bg_tx: Sender<BackgroundResult>,
    bg_rx: Receiver<BackgroundResult>,
    hotkey_manager: Option<GlobalHotKeyManager>,
    bookmark_hotkey: Option<HotKey>,
    manual_hotkey: Option<HotKey>,
    hud_hotkey: Option<HotKey>,
    tracker_hotkey: Option<HotKey>,
    toast: Option<ToastOverlay>,
    tracker_overlay: Option<TrackerOverlay>,
    discord_rpc: Option<DiscordRpc>,
    last_rpc_sync: Option<Instant>,
    last_game_scan: Option<Instant>,
    game_absent_ticks: u8,
    last_ron_poll: Option<Instant>,
    ron_mission_end_since: Option<Instant>,
    ron_last_neutralized: i32,
    ron_last_arrested: i32,
    ron_last_evidence: i32,
    ron_last_objectives: i32,
    ron_last_dead: bool,
    ron_recording_mission: bool,
    ron_pending_install_dir: Option<PathBuf>,
    cs2_gsi_state: std::sync::Arc<std::sync::Mutex<Option<crate::cs2_gsi::Cs2LiveState>>>,
    last_cs2_poll: Option<Instant>,
    cs2_last_round: i32,
    cs2_last_round_kills: i32,
    cs2_last_match_id: Option<i64>,
    last_lol_poll: Option<Instant>,
    lol_poll_in_flight: bool,
    lol_last_event_id: i64,
    lol_last_match_id: Option<i64>,
    syncing_match_ids: HashSet<i64>,
    server_in_progress_ids: HashSet<i64>,
    expired_unsynced_ids: HashSet<i64>,
    pub compiling_reel_match_ids: HashSet<i64>,
    pub converting_match_ids: HashSet<i64>,
    last_backfill_check: Option<Instant>,
    last_hud_update: Option<Instant>,
    last_health_sample: Option<(Instant, u64)>,
    current_obs_fps: Option<f64>,
    started_epoch_secs: i64,
    started_instant: Instant,
}

impl Coordinator {
    pub fn init(with_desktop_integrations: bool, waker: Option<WakerCallback>) -> Result<Self> {
        let settings = AppSettings::load();
        std::fs::create_dir_all(&settings.storage.recordings_dir)?;
        let cleaned = media_manager::cleanup_orphaned_converting_files(&settings.storage.recordings_dir);
        if cleaned > 0 {
            log::info!("Cleaned up {} orphaned temp converting file(s)", cleaned);
        }
        let db = Database::open_default()?;
        let recorder = RecorderEngine::new(&settings)?;
        let capabilities = recorder.probe_capabilities()?;
        let riot_rx = spawn_riot_watcher_with_waker(waker);
        let (bg_tx, bg_rx) = channel();

        let matches = db.list_matches().unwrap_or_default();
        let clips = db.list_clips().unwrap_or_default();
        let mut highlights_cache = HashMap::new();
        for m in &matches {
            highlights_cache.insert(m.id, db.list_highlights(m.id).unwrap_or_default());
        }
        let used_storage_bytes = total_recordings_bytes(&settings.storage.recordings_dir);
        let ffmpeg_path = find_ffmpeg_exe();
        let toast = if with_desktop_integrations {
            Some(ToastOverlay::spawn())
        } else {
            None
        };
        let tracker_overlay = if with_desktop_integrations {
            Some(TrackerOverlay::spawn())
        } else {
            None
        };
        let discord_rpc = if with_desktop_integrations {
            Some(DiscordRpc::spawn())
        } else {
            None
        };

        let ron_bridge_status = detect_bridge_status();
        let mut coord = Self {
            settings,
            db,
            recorder: Some(recorder),
            capabilities,
            riot_state: SessionLoopState::Offline,
            riot_status_text: "Ready".to_string(),
            active_match: None,
            active_match_db_id: None,
            active_game: None,
            recording_game_name: None,
            ron_bridge_status: ron_bridge_status.clone(),
            ron_live_state: None,
            live_tracker: None,
            tracker_overlay_visible: false,
            matches,
            clips,
            highlights_cache,
            used_storage_bytes,
            ffmpeg_path,
            ffmpeg_downloading: false,
            clip_busy: false,
            update_state: UpdateState::Idle,
            pending_update: None,
            banner_message: None,
            riot_rx,
            bg_tx,
            bg_rx,
            hotkey_manager: None,
            bookmark_hotkey: None,
            manual_hotkey: None,
            hud_hotkey: None,
            tracker_hotkey: None,
            toast,
            tracker_overlay,
            discord_rpc,
            last_rpc_sync: None,
            last_game_scan: None,
            game_absent_ticks: 0,
            last_ron_poll: None,
            ron_mission_end_since: None,
            ron_last_neutralized: 0,
            ron_last_arrested: 0,
            ron_last_evidence: 0,
            ron_last_objectives: 0,
            ron_last_dead: false,
            ron_recording_mission: false,
            ron_pending_install_dir: None,
            cs2_gsi_state: std::sync::Arc::new(std::sync::Mutex::new(None)),
            last_cs2_poll: None,
            cs2_last_round: -1,
            cs2_last_round_kills: 0,
            cs2_last_match_id: None,
            last_lol_poll: None,
            lol_poll_in_flight: false,
            lol_last_event_id: -1,
            lol_last_match_id: None,
            syncing_match_ids: HashSet::new(),
            server_in_progress_ids: HashSet::new(),
            expired_unsynced_ids: HashSet::new(),
            compiling_reel_match_ids: HashSet::new(),
            converting_match_ids: HashSet::new(),
            last_backfill_check: None,
            last_hud_update: None,
            last_health_sample: None,
            current_obs_fps: None,
            started_epoch_secs: Utc::now().timestamp(),
            started_instant: Instant::now(),
        };

        // Auto-install Ready or Not UE4SS + UpscaleBridge on startup if Ready or Not is installed
        // and not currently running (never writes into a live game's Mods folder).
        if with_desktop_integrations
            && let RonBridgeStatus::NotInstalled { win64_dir } = ron_bridge_status
        {
            let ron_running = list_capturable_windows().iter().any(|w| {
                w.exe_name.eq_ignore_ascii_case("ReadyOrNot-Win64-Shipping.exe")
                    || w.exe_name.eq_ignore_ascii_case("ReadyOrNotSteam-Win64-Shipping.exe")
                    || w.exe_name.eq_ignore_ascii_case("ReadyOrNot.exe")
            });
            if ron_running {
                log::info!("Ready or Not is currently running; deferring UpscaleBridge install until game closes");
                coord.ron_pending_install_dir = Some(win64_dir);
            } else {
                coord.install_ron_bridge_async(win64_dir);
            }
        }

        if with_desktop_integrations {
            let cs2_shared = std::sync::Arc::clone(&coord.cs2_gsi_state);
            crate::cs2_gsi::spawn_cs2_gsi_server(cs2_shared);
            std::thread::spawn(|| {
                let _ = crate::cs2_gsi::ensure_cs2_gsi_config_installed();
                crate::player_view::VideoPlayerView::prune_preview_cache(
                    1_500_000_000,
                    7 * 86_400,
                );
                crate::thumbnails::ThumbnailCache::prune(150_000_000, 14 * 86_400);
            });
            coord.reload_hotkeys();
            coord.check_for_updates_async();
            coord.sync_discord_rpc_now();
        }
        Ok(coord)
    }

    pub fn show_toast(
        &self,
        kind: ToastKind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
    ) {
        if let Some(t) = &self.toast {
            t.show_with_sound(kind, title, subtitle, self.settings.toast_sound);
        }
    }

    pub fn reload_hotkeys(&mut self) {
        if self.hotkey_manager.is_none() {
            self.hotkey_manager = GlobalHotKeyManager::new().ok();
        }
        let Some(mgr) = &self.hotkey_manager else {
            return;
        };
        if let Some(old) = self.bookmark_hotkey.take() {
            let _ = mgr.unregister(old);
        }
        if let Some(old) = self.manual_hotkey.take() {
            let _ = mgr.unregister(old);
        }
        if let Some(old) = self.hud_hotkey.take() {
            let _ = mgr.unregister(old);
        }
        if let Some(old) = self.tracker_hotkey.take() {
            let _ = mgr.unregister(old);
        }

        let bm = parse_hotkey_or(&self.settings.hotkeys.bookmark_key, None, Code::F9);
        if mgr.register(bm).is_ok() {
            self.bookmark_hotkey = Some(bm);
        }
        let mt = parse_hotkey_or(&self.settings.hotkeys.manual_toggle_key, None, Code::F10);
        if mgr.register(mt).is_ok() {
            self.manual_hotkey = Some(mt);
        }
        let hud_hk = parse_hotkey_or(
            &self.settings.hotkeys.toggle_hud_key,
            Some(Modifiers::ALT),
            Code::KeyX,
        );
        if mgr.register(hud_hk).is_ok() {
            self.hud_hotkey = Some(hud_hk);
        }
        let tracker_hk = parse_hotkey_or(
            &self.settings.hotkeys.toggle_tracker_key,
            Some(Modifiers::ALT),
            Code::KeyT,
        );
        if mgr.register(tracker_hk).is_ok() {
            self.tracker_hotkey = Some(tracker_hk);
        }
    }

    pub fn refresh_library(&mut self) {
        self.matches = self.db.list_matches().unwrap_or_default();
        self.clips = self.db.list_clips().unwrap_or_default();
        self.highlights_cache.clear();
        for m in &self.matches {
            self.highlights_cache
                .insert(m.id, self.db.list_highlights(m.id).unwrap_or_default());
        }
        self.used_storage_bytes = total_recordings_bytes(&self.settings.storage.recordings_dir);
    }

    pub fn delete_media_batch(
        &mut self,
        match_ids: &[i64],
        clip_ids: &[i64],
        move_to_recycle_bin: bool,
    ) {
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut deleted_count = 0usize;
        let mut freed_bytes = 0u64;

        for &id in match_ids {
            if self.converting_match_ids.contains(&id) || self.compiling_reel_match_ids.contains(&id) {
                continue;
            }
            if let Some(m) = self.matches.iter().find(|m| m.id == id) {
                let p = PathBuf::from(&m.video_path);
                freed_bytes = freed_bytes.saturating_add(
                    std::fs::metadata(&p).map(|md| md.len()).unwrap_or(m.file_size_bytes),
                );
                paths.push(p);
                if self.db.delete_match(id).is_ok() {
                    deleted_count += 1;
                }
            }
        }
        for &id in clip_ids {
            if let Some(c) = self.clips.iter().find(|c| c.id == id) {
                let p = PathBuf::from(&c.file_path);
                freed_bytes = freed_bytes.saturating_add(
                    std::fs::metadata(&p).map(|md| md.len()).unwrap_or(c.file_size_bytes),
                );
                paths.push(p);
                if self.db.delete_clip(id).is_ok() {
                    deleted_count += 1;
                }
            }
        }

        if !paths.is_empty() {
            std::thread::spawn(move || {
                for p in paths {
                    crate::player_view::VideoPlayerView::invalidate_cache_for(&p);
                    crate::thumbnails::ThumbnailCache::invalidate_for(&p);
                    for attempt in 0..6 {
                        if delete_file_with_mode(&p, move_to_recycle_bin) {
                            break;
                        }
                        if attempt < 5 {
                            std::thread::sleep(Duration::from_millis(75));
                        }
                    }
                }
            });
        }

        if deleted_count > 0 {
            let noun = if deleted_count == 1 { "video" } else { "videos" };
            let msg = if move_to_recycle_bin {
                format!("Moved {} {} to Recycle Bin", deleted_count, noun)
            } else {
                format!("Deleted {} {} permanently", deleted_count, noun)
            };
            self.banner_message = Some(msg.clone());
            self.show_toast(ToastKind::Bookmark, "Library Updated", msg);
        }
        self.refresh_library();
        self.used_storage_bytes = self.used_storage_bytes.saturating_sub(freed_bytes);
    }

    pub fn highlights_for(&self, match_db_id: i64) -> &[HighlightEventRecord] {
        self.highlights_cache
            .get(&match_db_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn refresh_capabilities(&mut self) {
        if let Some(rec) = &self.recorder
            && let Ok(caps) = rec.probe_capabilities()
        {
            self.capabilities = caps;
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recorder
            .as_ref()
            .is_some_and(RecorderEngine::is_recording)
    }

    pub fn active_session(&self) -> Option<&RecordingSessionInfo> {
        self.recorder.as_ref().and_then(RecorderEngine::active_session)
    }

    pub fn is_replay_active(&self) -> bool {
        self.recorder
            .as_ref()
            .is_some_and(RecorderEngine::is_replay_active)
    }

    pub fn sync_recording_hud_now(&mut self) {
        let Some(toast) = &self.toast else {
            return;
        };
        if self.is_recording() {
            if let Some(health) = self.recorder.as_ref().and_then(|r| r.health_stats()) {
                let now = Instant::now();
                if let Some((prev_t, prev_f)) = self.last_health_sample {
                    let dt = now.duration_since(prev_t).as_secs_f64();
                    if dt >= 0.4 {
                        let df = health.total_frames.saturating_sub(prev_f);
                        self.current_obs_fps = Some((df as f64) / dt);
                        self.last_health_sample = Some((now, health.total_frames));
                    }
                } else {
                    self.last_health_sample = Some((now, health.total_frames));
                }
            }
        } else {
            self.last_health_sample = None;
            self.current_obs_fps = None;
        }

        if self.settings.show_recording_hud
            && let Some(session) = self.active_session()
            && self.is_recording()
        {
            let elapsed_ms = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
            let pulse_on = ((elapsed_ms / 500) % 2) == 0;
            let prefix = if self.is_replay_active() { "BUF" } else { "REC" };
            let text = if let Some(fps) = self.current_obs_fps {
                let target = self.settings.video.fps as f64;
                if fps > 1.0 && fps < target * 0.85 {
                    format!("{} {} · {:.0}fps!", prefix, format_ms(elapsed_ms), fps)
                } else {
                    format!("{} {} · {:.0}fps", prefix, format_ms(elapsed_ms), fps)
                }
            } else {
                format!("{} {}", prefix, format_ms(elapsed_ms))
            };
            toast.set_recording_hud(Some((pulse_on, text)));
        } else {
            toast.set_recording_hud(None);
        }
    }

    pub fn sync_discord_rpc_now(&mut self) {
        if self.discord_rpc.is_none() {
            return;
        }
        let enabled = self.settings.discord_rpc_enabled;
        let client_id = self.settings.discord_rpc_client_id.clone();
        let (_, res_h) = self.settings.video.resolution.dimensions(1920, 1080);
        let spec_state = format!("{}p · {}fps", res_h, self.settings.video.fps);

        let (details, state, start_epoch_secs) = if self.is_recording() {
            let session = self.active_session();
            let start = session
                .map(|s| s.started_at_epoch_ms / 1000)
                .unwrap_or(self.started_epoch_secs);
            let prefix = if self.is_replay_active() {
                "Replay Buffer"
            } else {
                "Recording"
            };
            if let Some(m) = self.active_match.as_ref() {
                let d = if m.map_name.is_empty() {
                    format!("{} · Valorant", prefix)
                } else {
                    format!("{} · {}", prefix, m.map_name)
                };
                let s = if m.agent_name.is_empty() || m.agent_name == "Unknown" {
                    format!("{} · {}", m.queue_mode.display_name(), spec_state)
                } else {
                    format!("{} · {}", m.queue_mode.display_name(), m.agent_name)
                };
                (d, s, Some(start))
            } else if let Some(game_name) = self.recording_game_name.as_ref() {
                (format!("{} · {}", prefix, game_name), spec_state, Some(start))
            } else if let Some((_, game_name, _)) = self.active_game.as_ref() {
                (format!("{} · {}", prefix, game_name), spec_state, Some(start))
            } else {
                (format!("{} · Manual", prefix), spec_state, Some(start))
            }
        } else if let Some((_, game_name, _)) = self.active_game.as_ref() {
            (
                format!("Playing · {}", game_name),
                spec_state,
                Some(self.started_epoch_secs),
            )
        } else {
            match self.riot_state {
                SessionLoopState::InGame => {
                    if let Some(m) = self.active_match.as_ref() {
                        (
                            format!("In Match · {}", m.map_name),
                            m.queue_mode.display_name().to_string(),
                            Some(self.started_epoch_secs),
                        )
                    } else {
                        ("In Match".to_string(), spec_state, Some(self.started_epoch_secs))
                    }
                }
                SessionLoopState::Pregame => (
                    "Agent Select".to_string(),
                    "Valorant".to_string(),
                    Some(self.started_epoch_secs),
                ),
                SessionLoopState::Menus | SessionLoopState::ClientIdle => (
                    "In Menus".to_string(),
                    spec_state,
                    Some(self.started_epoch_secs),
                ),
                SessionLoopState::Offline => (
                    "Ready to Record".to_string(),
                    spec_state,
                    Some(self.started_epoch_secs),
                ),
            }
        };

        if let Some(rpc) = self.discord_rpc.as_mut() {
            rpc.update(
                enabled,
                &client_id,
                RpcActivity {
                    details,
                    state,
                    start_epoch_secs,
                    large_image: "upscale_logo".to_string(),
                    large_text: format!("Upscale v{}", env!("CARGO_PKG_VERSION")),
                    buttons: vec![
                        RpcButton {
                            label: "Get Upscale (GitHub)".to_string(),
                            url: "https://github.com/ynglav13/Upscale".to_string(),
                        },
                        RpcButton {
                            label: "Download Latest".to_string(),
                            url: "https://github.com/ynglav13/Upscale/releases/latest".to_string(),
                        },
                    ],
                },
            );
        }
    }

    pub fn toggle_recording_hud(&mut self) {
        self.settings.show_recording_hud = !self.settings.show_recording_hud;
        let _ = self.settings.save();
        self.sync_recording_hud_now();
        let (title, sub) = if self.settings.show_recording_hud {
            (
                "Recording HUD Enabled",
                format!("Press {} anytime to hide", self.settings.hotkeys.toggle_hud_key),
            )
        } else {
            (
                "Recording HUD Hidden",
                format!("Press {} to show again", self.settings.hotkeys.toggle_hud_key),
            )
        };
        self.banner_message = Some(format!("{}: {}", title, sub));
        self.show_toast(ToastKind::Bookmark, title, sub);
    }

    pub fn active_tracker_snapshot(&self) -> Option<LiveTrackerSnapshot> {
        self.live_tracker.clone()
    }

    pub fn sync_tracker_overlay_now(&self) {
        let Some(ov) = &self.tracker_overlay else {
            return;
        };
        ov.update(TrackerOverlayState {
            snapshot: self.active_tracker_snapshot(),
            enabled: self.settings.tracker_overlay_enabled,
            pinned_full: self.tracker_overlay_visible,
            hold_tab_enabled: self.settings.tracker_hold_tab,
            hotkey_label: self.settings.hotkeys.toggle_tracker_key.clone(),
        });
    }

    pub fn toggle_tracker_overlay(&mut self) {
        if !self.settings.tracker_overlay_enabled {
            self.settings.tracker_overlay_enabled = true;
            let _ = self.settings.save();
        }
        if self.live_tracker.is_none() {
            self.show_toast(
                ToastKind::Bookmark,
                "No Active Match",
                "Queue into Valorant to use Live Tracker",
            );
            return;
        }
        self.tracker_overlay_visible = !self.tracker_overlay_visible;
        self.sync_tracker_overlay_now();
    }

    pub fn is_match_waiting_on_server(&self, match_db_id: i64) -> bool {
        self.server_in_progress_ids.contains(&match_db_id)
    }

    fn sanitize_folder_name(name: &str) -> String {
        let cleaned: String = name
            .chars()
            .map(|c| match c {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => c,
            })
            .collect();
        let trimmed = cleaned.trim().trim_matches('.');
        if trimmed.is_empty() {
            "Other".to_string()
        } else {
            trimmed.to_string()
        }
    }

    fn game_recordings_dir(&self, game_name: &str) -> PathBuf {
        self.settings
            .storage
            .recordings_dir
            .join(Self::sanitize_folder_name(game_name))
    }

    fn game_clips_dir(&self, game_name: &str) -> PathBuf {
        self.game_recordings_dir(game_name).join("Clips")
    }

    pub fn toggle_manual_recording(&mut self) -> Result<bool> {
        let Some(rec) = &mut self.recorder else {
            return Ok(false);
        };
        if rec.is_recording() {
            self.stop_active_recording(None)?;
            self.recording_game_name = None;
            Ok(false)
        } else {
            // Smart target selection: detected game (e.g. Ready or Not) -> foreground game window -> Valorant/monitor
            let (game_id, game_name, prefer_val, target_win) =
                if let Some((gid, gname, win)) = self.active_game.clone() {
                    (gid, gname, false, Some(win))
                } else if let Some(fg) = find_foreground_window() {
                    if fg.exe_name.eq_ignore_ascii_case("VALORANT-Win64-Shipping.exe") {
                        ("valorant".to_string(), "Valorant".to_string(), true, Some(fg))
                    } else if let Some(prof) = self
                        .settings
                        .game_profiles
                        .iter()
                        .find(|p| p.matches_window(&fg.exe_name, &fg.title))
                    {
                        (prof.id.clone(), prof.name.clone(), false, Some(fg))
                    } else {
                        let clean_name = fg
                            .exe_name
                            .trim_end_matches(".exe")
                            .trim_end_matches(".EXE")
                            .to_string();
                        let display = if !fg.title.is_empty() && fg.title.len() <= 32 {
                            fg.title.clone()
                        } else {
                            clean_name.clone()
                        };
                        let id = clean_name
                            .to_ascii_lowercase()
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                            .collect::<String>();
                        (id, display, false, Some(fg))
                    }
                } else {
                    ("manual".to_string(), "Manual".to_string(), true, None)
                };

            let stamp = Utc::now().format("%Y%m%d_%H%M%S");
            let file_name = format!("{}_{}.mkv", game_id, stamp);
            let out_path = self
                .settings
                .storage
                .recordings_dir
                .join(Self::sanitize_folder_name(&game_name))
                .join(file_name);
            let session = rec.start_recording(
                &self.settings,
                &out_path,
                prefer_val,
                target_win.as_ref(),
            )?;
            let encoder_label = crate::theme::friendly_encoder_name(&session.encoder_id).to_string();
            let db_id = self.db.insert_match(&MatchRecord {
                id: 0,
                match_id: format!("{}_{}", game_id, session.started_at_epoch_ms),
                game_id: game_id.clone(),
                game_name: game_name.clone(),
                map_name: game_name.clone(),
                game_mode: "Manual".to_string(),
                agent_name: encoder_label.clone(),
                score_display: String::new(),
                won: None,
                kills: 0,
                deaths: 0,
                assists: 0,
                video_path: session.output_path.to_string_lossy().to_string(),
                started_at_ms: session.started_at_epoch_ms,
                duration_ms: 0,
                file_size_bytes: 0,
                starred: false,
                is_manual: true,
            })?;
            self.active_match_db_id = Some(db_id);
            self.recording_game_name = Some(game_name.clone());
            self.banner_message = Some(format!("Recording {} ({})", game_name, encoder_label));
            self.show_toast(
                ToastKind::RecordingStarted,
                format!("Recording {}", game_name),
                format!(
                    "{} · {} to stop",
                    encoder_label, self.settings.hotkeys.manual_toggle_key
                ),
            );
            self.refresh_library();
            self.sync_recording_hud_now();
            self.sync_discord_rpc_now();
            Ok(true)
        }
    }

    pub fn add_live_bookmark(&mut self) {
        if self.is_replay_active() {
            self.save_instant_replay();
            return;
        }
        let Some(session) = self
            .recorder
            .as_ref()
            .and_then(|r| r.active_session().cloned())
        else {
            return;
        };
        let Some(match_db_id) = self.active_match_db_id else {
            return;
        };
        let offset = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
        self.add_bookmark_at_ms(match_db_id, offset);
    }

    pub fn add_bookmark_at_ms(&mut self, match_db_id: i64, offset_ms: i64) {
        let offset = offset_ms.max(0);
        let ev = HighlightEventRecord {
            id: 0,
            match_db_id,
            kind: HighlightKind::Bookmark,
            round_num: 0,
            video_offset_ms: offset,
            title: "Bookmark".to_string(),
            detail: format!("Bookmark at {}", format_ms(offset)),
        };
        if self.db.add_highlight(&ev).is_ok() {
            self.highlights_cache.entry(match_db_id).or_default().push(ev);
            self.banner_message = Some(format!("Bookmark added at {}", format_ms(offset)));
            self.show_toast(
                ToastKind::Bookmark,
                "Bookmark Pinned",
                format!("Marked highlight at {}", format_ms(offset)),
            );
        }
    }

    fn pin_live_highlight(&mut self, kind: HighlightKind, title: &str, detail: &str) {
        let Some(session) = self
            .recorder
            .as_ref()
            .and_then(|r| r.active_session().cloned())
        else {
            return;
        };
        let Some(match_db_id) = self.active_match_db_id else {
            return;
        };
        let offset = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
        let ev = HighlightEventRecord {
            id: 0,
            match_db_id,
            kind,
            round_num: 0,
            video_offset_ms: offset,
            title: title.to_string(),
            detail: detail.to_string(),
        };
        if self.db.add_highlight(&ev).is_ok() {
            self.highlights_cache.entry(match_db_id).or_default().push(ev);
        }
    }

    pub fn install_ron_bridge_async(&mut self, win64_dir: PathBuf) {
        if matches!(self.ron_bridge_status, RonBridgeStatus::Installing) {
            return;
        }
        self.ron_bridge_status = RonBridgeStatus::Installing;
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = install_or_update_bridge_blocking(&win64_dir).map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::RonBridgeInstalled(res));
        });
    }

    pub fn uninstall_ron_bridge(&mut self) {
        if let RonBridgeStatus::Installed { win64_dir } = &self.ron_bridge_status {
            let dir = win64_dir.clone();
            if ron_bridge::uninstall_bridge(&dir).is_ok() {
                self.ron_bridge_status = RonBridgeStatus::NotInstalled { win64_dir: dir };
                self.ron_live_state = None;
                self.show_toast(
                    ToastKind::Bookmark,
                    "Ready or Not Bridge Removed",
                    "Switched back to standard session recording",
                );
            }
        }
    }

    pub fn start_ffmpeg_download(&mut self) {
        if self.ffmpeg_downloading {
            return;
        }
        self.ffmpeg_downloading = true;
        self.banner_message = Some("Downloading FFmpeg...".to_string());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = download_ffmpeg_blocking().map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::FfmpegDownloaded(res));
        });
    }

    pub fn check_for_updates_async(&mut self) {
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Downloading
        ) {
            return;
        }
        let url = crate::updater::default_update_manifest_url();
        self.update_state = UpdateState::Checking;
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = check_for_updates_blocking(&url).map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::UpdateChecked(res));
        });
    }

    pub fn download_update_async(&mut self) {
        let UpdateState::Available(manifest) = self.update_state.clone() else {
            return;
        };
        self.update_state = UpdateState::Downloading;
        self.banner_message = Some(format!("Downloading Upscale v{}...", manifest.version));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = download_and_prepare_update_blocking(&manifest).map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::UpdatePrepared(res));
        });
    }

    pub fn apply_pending_update(&mut self) {
        if self.is_recording() {
            self.banner_message =
                Some("Stop recording before restarting to install update".to_string());
            self.show_toast(
                ToastKind::Warning,
                "Recording Active",
                "Finish match recording before applying update",
            );
            return;
        }
        let Some(prepared) = self.pending_update.clone() else {
            return;
        };
        if let Err(err) = apply_prepared_update_and_relaunch(&prepared) {
            self.update_state = UpdateState::Error(err.to_string());
            self.banner_message = Some(format!("Update launch failed: {}", err));
        } else {
            crate::single_instance::release_active();
            self.shutdown();
            std::process::exit(0);
        }
    }

    pub fn save_instant_replay(&mut self) {
        let Some(replay) = self.recorder.as_ref().and_then(|r| r.replay_handle()) else {
            return;
        };
        let duration_ms = (self.settings.storage.replay_buffer_sec as i64) * 1000;
        let (game_id, game_name, map_name, game_mode, agent_name) =
            if let Some(m) = self.active_match.as_ref() {
                (
                    "valorant".to_string(),
                    "Valorant".to_string(),
                    m.map_name.clone(),
                    m.queue_mode.display_name().to_string(),
                    m.agent_name.clone(),
                )
            } else if let Some((gid, gname, _)) = self.active_game.as_ref() {
                (
                    gid.clone(),
                    gname.clone(),
                    gname.clone(),
                    "Replay".to_string(),
                    gname.clone(),
                )
            } else {
                (
                    "valorant".to_string(),
                    "Valorant".to_string(),
                    "Instant Replay".to_string(),
                    "Replay".to_string(),
                    "Replay".to_string(),
                )
            };
        let tx = self.bg_tx.clone();
        self.banner_message = Some("Saving Instant Replay...".to_string());
        self.show_toast(ToastKind::Bookmark, "Saving Replay...", "Writing buffer to disk");
        std::thread::spawn(move || {
            let res = replay
                .save_buffer()
                .map(|p| {
                    (
                        p.to_path_buf(),
                        duration_ms,
                        game_id,
                        game_name,
                        map_name,
                        game_mode,
                        agent_name,
                    )
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::ReplaySaved(res));
        });
    }

    pub fn share_clip_to_discord_async(&mut self, file_path: PathBuf, title: String) {
        let webhook = self.settings.storage.discord_webhook_url.clone();
        if webhook.trim().is_empty() {
            self.banner_message =
                Some("Set Discord Webhook URL in Settings -> Storage & Hotkeys".to_string());
            self.show_toast(
                ToastKind::Warning,
                "Webhook Not Set",
                "Configure Discord Webhook in Settings",
            );
            return;
        }
        let tx = self.bg_tx.clone();
        self.banner_message = Some(format!("Uploading {} to Discord...", title));
        std::thread::spawn(move || {
            let res = crate::share::upload_to_discord_webhook(&webhook, &file_path, &title)
                .map(|_| title)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::DiscordShared(res));
        });
    }

    pub fn repair_match_video_async(&mut self, match_db_id: i64) {
        if self.converting_match_ids.contains(&match_db_id) {
            return;
        }
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message = Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        let src_path = PathBuf::from(&m.video_path);
        if !src_path.is_file() {
            self.banner_message = Some("Video file not found on disk".to_string());
            return;
        }
        let target_mp4 = src_path.with_extension("mp4");
        let remove_old_src = src_path != target_mp4;
        self.converting_match_ids.insert(match_db_id);
        self.banner_message = Some(format!("Repairing video for {}...", m.map_name));
        self.show_toast(
            ToastKind::Bookmark,
            "Repairing Video...",
            format!("Re-encoding {} to clean CFR MP4", m.map_name),
        );
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let remuxed_vod = if repair_video_to_clean_mp4(&ffmpeg, &src_path, &target_mp4).is_ok() {
                if remove_old_src {
                    let _ = std::fs::remove_file(&src_path);
                }
                Some(target_mp4)
            } else {
                None
            };
            let _ = tx.send(BackgroundResult::AutoHighlightsProcessed {
                match_db_id,
                clips: Vec::new(),
                deleted_vod: None,
                remuxed_vod,
                finished_conversion: true,
            });
        });
    }

    pub fn export_clip_with_options_async(
        &mut self,
        match_db_id: Option<i64>,
        source_video: PathBuf,
        title: String,
        start_ms: i64,
        end_ms: i64,
        opts: ClipExportOptions,
    ) {
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message =
                Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let game_name = match_db_id
            .and_then(|id| self.matches.iter().find(|m| m.id == id))
            .map(|m| m.game_name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Valorant".to_string());
        let out_dir = self.game_clips_dir(&game_name);
        let safe_title: String = title
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let file_name = format!("{}_{}.mp4", safe_title, Utc::now().format("%Y%m%d_%H%M%S"));
        let out_path = out_dir.join(file_name);
        let tx = self.bg_tx.clone();
        self.clip_busy = true;
        self.banner_message = Some(format!("Cutting clip: {}...", title));
        self.show_toast(ToastKind::Bookmark, "Cutting Clip...", title.clone());

        std::thread::spawn(move || {
            let res = cut_clip_with_options(&ffmpeg, &source_video, &out_path, start_ms, end_ms, opts)
                .map(|_| {
                    let size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                    ClipRecord {
                        id: 0,
                        match_db_id,
                        title,
                        file_path: out_path.to_string_lossy().to_string(),
                        start_ms,
                        end_ms,
                        created_at_ms: Utc::now().timestamp_millis(),
                        file_size_bytes: size,
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::ClipExported(res));
        });
    }

    pub fn compile_match_reel_with_options_async(
        &mut self,
        match_db_id: i64,
        opts: ClipExportOptions,
    ) {
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message =
                Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        let highlights = self.db.list_highlights(match_db_id).unwrap_or_default();
        let ranges = build_merged_highlight_ranges(
            &highlights,
            self.settings.storage.highlight_lead_in_sec,
            self.settings.storage.highlight_lead_out_sec,
            self.settings.storage.merge_gap_sec,
            m.duration_ms,
        );
        if ranges.is_empty() {
            if !m.is_manual && m.score_display.is_empty() {
                self.sync_match_highlights_async(match_db_id, false);
                self.banner_message =
                    Some("Waiting for Riot server to finish match — Reel will auto-build".to_string());
                self.show_toast(
                    ToastKind::Bookmark,
                    "Waiting for Match Stats",
                    "Match still running on Riot server — Reel will auto-build when finished",
                );
            } else {
                self.banner_message =
                    Some("0 official kills in recording (Warmup doesn't count) — use Cut Clip or F9".to_string());
                self.show_toast(
                    ToastKind::Warning,
                    "No Kills or Bookmarks",
                    "0 official kills in recording (Warmup doesn't count) — use Cut Clip or F9",
                );
            }
            return;
        }

        let safe_map: String = m
            .map_name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let out_path = self.game_clips_dir(&m.game_name).join(format!(
            "Highlight_{}_{}.mp4",
            safe_map,
            Utc::now().format("%Y%m%d_%H%M%S")
        ));
        let title = format!("{} · Highlight Reel ({} clips)", m.map_name, ranges.len());
        let vod_path = PathBuf::from(&m.video_path);
        let tx = self.bg_tx.clone();

        self.clip_busy = true;
        self.compiling_reel_match_ids.insert(match_db_id);
        self.banner_message = Some(format!("Compiling {}...", title));
        self.show_toast(
            ToastKind::Bookmark,
            "Compiling Highlight Reel...",
            format!("{} · {} clips", m.map_name, ranges.len()),
        );

        std::thread::spawn(move || {
            let res = compile_highlight_reel_with_options(&ffmpeg, &vod_path, &out_path, &ranges, opts)
                .map(|compiled_ms| {
                    let size = std::fs::metadata(&out_path).map(|meta| meta.len()).unwrap_or(0);
                    ClipRecord {
                        id: 0,
                        match_db_id: Some(match_db_id),
                        title,
                        file_path: out_path.to_string_lossy().to_string(),
                        start_ms: 0,
                        end_ms: compiled_ms,
                        created_at_ms: Utc::now().timestamp_millis(),
                        file_size_bytes: size,
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::HighlightReelCompiled(res));
        });
    }

    pub fn sync_match_highlights_async(&mut self, match_db_id: i64, manual: bool) {
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        if m.is_manual {
            return;
        }
        if manual {
            self.expired_unsynced_ids.remove(&match_db_id);
        }
        if self.syncing_match_ids.contains(&match_db_id) {
            if manual {
                self.show_toast(
                    ToastKind::Bookmark,
                    "Syncing Highlights...",
                    format!("Checking Riot match {}", m.map_name),
                );
            }
            return;
        }
        self.syncing_match_ids.insert(match_db_id);
        if manual {
            self.banner_message = Some(format!("Syncing match details for {}...", m.map_name));
        }
        let match_id = m.match_id.clone();
        let started_at_ms = m.started_at_ms;
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let status = probe_match_details_blocking(&match_id, started_at_ms)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::MatchProbeFinished {
                match_db_id,
                status,
                manual,
            });
        });
    }

    pub fn tick(&mut self) -> UiCommand {
        let mut cmd = UiCommand::None;

        while let Ok(hk) = GlobalHotKeyEvent::receiver().try_recv() {
            if hk.state != HotKeyState::Pressed {
                continue;
            }
            if self.bookmark_hotkey.is_some_and(|b| b.id() == hk.id) {
                self.add_live_bookmark();
            } else if self.manual_hotkey.is_some_and(|m| m.id() == hk.id)
                && let Err(err) = self.toggle_manual_recording()
            {
                self.banner_message = Some(format!("Recording error: {}", err));
            } else if self.hud_hotkey.is_some_and(|h| h.id() == hk.id) {
                self.toggle_recording_hud();
            } else if self.tracker_hotkey.is_some_and(|t| t.id() == hk.id) {
                self.toggle_tracker_overlay();
            }
        }

        while let Ok(ev) = self.riot_rx.try_recv() {
            match ev {
                DetectorEvent::StatusChanged { state, detail } => {
                    let was_offline = self.riot_state == SessionLoopState::Offline;
                    self.riot_state = state.clone();
                    self.riot_status_text = detail;
                    if was_offline && state != SessionLoopState::Offline {
                        self.expired_unsynced_ids.clear();
                        self.last_backfill_check = None;
                    }
                }
                DetectorEvent::MatchStarted(ctx) => {
                    log::info!(
                        "MatchStarted: id={} map={} mode={:?} capture_mode={:?} mic_filter={:?}",
                        ctx.match_id,
                        ctx.map_name,
                        ctx.queue_mode,
                        self.settings.capture_mode,
                        self.settings.audio.mic_filter_mode
                    );
                    self.active_match = Some(ctx.clone());
                    let should_record = self.settings.capture_mode != CaptureMode::Manual
                        && ctx.queue_mode.is_enabled(&self.settings.modes);
                    if should_record && !self.is_recording() {
                        if self.settings.capture_mode == CaptureMode::InstantReplay {
                            let val_dir = self.game_recordings_dir("Valorant");
                            if let Some(rec) = &mut self.recorder {
                                match rec.start_replay_buffer(
                                    &self.settings,
                                    &val_dir,
                                    true,
                                    None,
                                ) {
                                    Ok(session) => {
                                        self.active_match_db_id = None;
                                        self.show_toast(
                                            ToastKind::RecordingStarted,
                                            "Replay Buffer Active",
                                            format!(
                                                "{} ({}s) · Press {} to save clip",
                                                crate::theme::friendly_encoder_name(&session.encoder_id),
                                                self.settings.storage.replay_buffer_sec,
                                                self.settings.hotkeys.bookmark_key
                                            ),
                                        );
                                        if self.settings.stealth_in_game {
                                            cmd = UiCommand::HideForInGameStealth;
                                        }
                                        self.sync_recording_hud_now();
                                    }
                                    Err(err) => {
                                        self.banner_message =
                                            Some(format!("Replay buffer failed: {}", err));
                                    }
                                }
                            }
                        } else {
                        let stamp = Utc::now().format("%Y%m%d_%H%M%S");
                        let file_name = format!(
                            "valorant_{}_{}.mkv",
                            ctx.map_name.replace(' ', "_"),
                            stamp
                        );
                        let out_path = self.game_recordings_dir("Valorant").join(file_name);
                        if let Some(rec) = &mut self.recorder {
                            match rec.start_recording(&self.settings, &out_path, true, None) {
                                Ok(session) => {
                                    log::info!(
                                        "MatchStarted: start_recording OK (encoder={} source={})",
                                        session.encoder_id,
                                        session.capture_source
                                    );
                                    let rec = MatchRecord {
                                        id: 0,
                                        match_id: ctx.match_id.clone(),
                                        game_id: "valorant".to_string(),
                                        game_name: "Valorant".to_string(),
                                        map_name: ctx.map_name.clone(),
                                        game_mode: ctx.queue_mode.display_name().to_string(),
                                        agent_name: ctx.agent_name.clone(),
                                        score_display: String::new(),
                                        won: None,
                                        kills: 0,
                                        deaths: 0,
                                        assists: 0,
                                        video_path: session.output_path.to_string_lossy().to_string(),
                                        started_at_ms: session.started_at_epoch_ms,
                                        duration_ms: 0,
                                        file_size_bytes: 0,
                                        starred: false,
                                        is_manual: false,
                                    };
                                    if let Ok(id) = self.db.insert_match(&rec) {
                                        self.active_match_db_id = Some(id);
                                    }
                                    self.show_toast(
                                        ToastKind::RecordingStarted,
                                        "Recording Started",
                                        format!(
                                            "{} · {} · {}",
                                            ctx.map_name,
                                            ctx.queue_mode.display_name(),
                                            crate::theme::friendly_encoder_name(&session.encoder_id)
                                        ),
                                    );
                                    if self.settings.stealth_in_game {
                                        cmd = UiCommand::HideForInGameStealth;
                                    }
                                    self.refresh_library();
                                    self.sync_recording_hud_now();
                                    log::info!("MatchStarted: post-record UI sync complete (stealth={})", self.settings.stealth_in_game);
                                }
                                Err(err) => {
                                    log::error!("MatchStarted: start_recording FAILED: {}", err);
                                    self.banner_message =
                                        Some(format!("Auto-record failed: {}", err));
                                    self.show_toast(
                                        ToastKind::Warning,
                                        "Auto-Record Failed",
                                        err.to_string(),
                                    );
                                }
                            }
                        }
                        }
                    } else if !should_record && self.settings.capture_mode != CaptureMode::Manual {
                        self.show_toast(
                            ToastKind::Warning,
                            "Match Detected (Not Recording)",
                            format!("{} is disabled in Settings", ctx.queue_mode.display_name()),
                        );
                    }
                }
                DetectorEvent::MatchMetadataUpdated(ctx) => {
                    self.active_match = Some(ctx.clone());
                    if let Some(db_id) = self.active_match_db_id
                        && let Some(mut m) = self
                            .db
                            .list_matches()
                            .unwrap_or_default()
                            .into_iter()
                            .find(|m| m.id == db_id)
                    {
                        m.match_id = ctx.match_id.clone();
                        if !ctx.map_name.is_empty() && ctx.map_name != "Unknown Map" {
                            m.map_name = ctx.map_name.clone();
                        }
                        m.game_mode = ctx.queue_mode.display_name().to_string();
                        if !ctx.agent_name.is_empty() && ctx.agent_name != "Unknown" {
                            m.agent_name = ctx.agent_name.clone();
                        }
                        let _ = self.db.update_match_summary(&m);
                        self.refresh_library();
        self.sync_recording_hud_now();
                    }
                }
                DetectorEvent::MatchEnded { match_id } => {
                    self.active_match = None;
                    if self.is_recording() {
                        let _ = self.stop_active_recording(Some(&match_id));
                        if self.settings.stealth_in_game {
                            cmd = UiCommand::ShowWindow;
                        }
                    }
                }
                DetectorEvent::MatchDetailsFetched {
                    match_id,
                    resolved_match_id,
                    player_puuid,
                    details,
                    clock_skew_ms,
                } => {
                    self.apply_match_details(
                        &match_id,
                        &resolved_match_id,
                        &player_puuid,
                        &details,
                        clock_skew_ms,
                    );
                }
                DetectorEvent::LiveTrackerUpdated(opt_snap) => match opt_snap {
                    Some(snap) => {
                        let is_new_match_or_phase = self.live_tracker.as_ref().is_none_or(|prev| {
                            prev.match_id != snap.match_id || prev.phase != snap.phase
                        });
                        let phase = snap.phase;
                        self.live_tracker = Some(snap);
                        if is_new_match_or_phase && self.settings.tracker_overlay_enabled {
                            match phase {
                                LiveMatchPhase::Pregame => {
                                    if self.settings.tracker_auto_show {
                                        self.tracker_overlay_visible = true;
                                    }
                                }
                                LiveMatchPhase::InGame => {
                                    if self.settings.tracker_hold_tab {
                                        self.tracker_overlay_visible = false;
                                    } else if self.settings.tracker_auto_show {
                                        self.tracker_overlay_visible = true;
                                    }
                                }
                            }
                        }
                        self.sync_tracker_overlay_now();
                    }
                    None => {
                        self.live_tracker = None;
                        self.tracker_overlay_visible = false;
                        self.sync_tracker_overlay_now();
                    }
                },
            }
        }

        while let Ok(bg) = self.bg_rx.try_recv() {
            match bg {
                BackgroundResult::ClipExported(Ok(clip)) => {
                    self.clip_busy = false;
                    let _ = self.db.insert_clip(&clip);
                    self.banner_message = Some(format!("Saved clip: {}", clip.title));
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "Clip Saved",
                        clip.title.clone(),
                    );
                    self.refresh_library();
        self.sync_recording_hud_now();
                }
                BackgroundResult::ClipExported(Err(err)) => {
                    self.clip_busy = false;
                    self.banner_message = Some(format!("Clip export failed: {}", err));
                    self.show_toast(ToastKind::Warning, "Clip Export Failed", err);
                }
                BackgroundResult::HighlightReelCompiled(Ok(clip)) => {
                    self.clip_busy = false;
                    if let Some(mid) = clip.match_db_id {
                        self.compiling_reel_match_ids.remove(&mid);
                    }
                    let _ = self.db.insert_clip(&clip);
                    self.banner_message = Some(format!("Highlight reel ready: {}", clip.title));
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "Highlight Reel Ready",
                        clip.title.clone(),
                    );
                    self.refresh_library();
        self.sync_recording_hud_now();
                }
                BackgroundResult::HighlightReelCompiled(Err(err)) => {
                    self.clip_busy = false;
                    self.compiling_reel_match_ids.clear();
                    self.banner_message = Some(format!("Highlight reel failed: {}", err));
                    self.show_toast(ToastKind::Warning, "Highlight Reel Failed", err);
                }
                BackgroundResult::MatchProbeFinished {
                    match_db_id,
                    status,
                    manual,
                } => {
                    self.syncing_match_ids.remove(&match_db_id);
                    match status {
                        Ok(MatchSyncStatus::Completed {
                            resolved_match_id,
                            player_puuid,
                            details,
                            clock_skew_ms,
                        }) => {
                            self.server_in_progress_ids.remove(&match_db_id);
                            self.expired_unsynced_ids.remove(&match_db_id);
                            self.apply_match_details_by_db_id(
                                match_db_id,
                                &resolved_match_id,
                                &player_puuid,
                                &details,
                                clock_skew_ms,
                            );
                        }
                        Ok(MatchSyncStatus::StillInProgressOnServer {
                            resolved_match_id,
                            map_name,
                            agent_name,
                            queue_mode,
                        }) => {
                            self.server_in_progress_ids.insert(match_db_id);
                            if let Some(mut m) = self
                                .db
                                .list_matches()
                                .unwrap_or_default()
                                .into_iter()
                                .find(|m| m.id == match_db_id)
                            {
                                if !resolved_match_id.starts_with("local_") {
                                    m.match_id = resolved_match_id;
                                }
                                if let Some(map) = map_name {
                                    m.map_name = map;
                                }
                                if let Some(agent) = agent_name {
                                    m.agent_name = agent;
                                }
                                if let Some(mode) = queue_mode {
                                    m.game_mode = mode.display_name().to_string();
                                }
                                let _ = self.db.update_match_summary(&m);
                                self.refresh_library();
        self.sync_recording_hud_now();
                            }
                            if manual {
                                self.banner_message = Some(
                                    "Waiting for Riot server to finish match — K/D/A & Highlight Reel will sync automatically".to_string(),
                                );
                                self.show_toast(
                                    ToastKind::Bookmark,
                                    "Match Still Running on Server",
                                    "Left early — K/D/A & Highlight Reel will auto-create once match ends",
                                );
                            }
                        }
                        Ok(MatchSyncStatus::NotReadyYet) => {
                            let age_ms = self
                                .matches
                                .iter()
                                .find(|m| m.id == match_db_id)
                                .map(|m| {
                                    Utc::now().timestamp_millis()
                                        - (m.started_at_ms + m.duration_ms)
                                })
                                .unwrap_or(0);
                            if age_ms < 18 * 60 * 1000 {
                                self.server_in_progress_ids.insert(match_db_id);
                                if manual {
                                    self.banner_message = Some(
                                        "Riot server is finalizing match data — auto-syncing shortly".to_string(),
                                    );
                                    self.show_toast(
                                        ToastKind::Bookmark,
                                        "Waiting for Riot Match Stats",
                                        "Riot server is finalizing match data — auto-syncing shortly",
                                    );
                                }
                            } else {
                                self.server_in_progress_ids.remove(&match_db_id);
                                self.expired_unsynced_ids.insert(match_db_id);
                                if manual {
                                    self.banner_message = Some(
                                        "Riot server has no post-match stats for this session".to_string(),
                                    );
                                    self.show_toast(
                                        ToastKind::Warning,
                                        "Match Stats Unavailable",
                                        "Riot server has no post-match stats for this session",
                                    );
                                }
                            }
                        }
                        Err(err) => {
                            self.server_in_progress_ids.remove(&match_db_id);
                            if manual {
                                self.banner_message = Some(format!("Sync paused: {}", err));
                                self.show_toast(
                                    ToastKind::Warning,
                                    "Riot Client Not Running",
                                    err,
                                );
                            }
                        }
                    }
                }
                BackgroundResult::FfmpegDownloaded(Ok(path)) => {
                    self.ffmpeg_downloading = false;
                    self.ffmpeg_path = Some(path);
                    self.banner_message = Some("FFmpeg installed".to_string());
                }
                BackgroundResult::FfmpegDownloaded(Err(err)) => {
                    self.ffmpeg_downloading = false;
                    self.banner_message = Some(format!("FFmpeg download failed: {}", err));
                }
                BackgroundResult::UpdateChecked(Ok(Some(manifest))) => {
                    self.banner_message =
                        Some(format!("Downloading update v{}...", manifest.version));
                    self.update_state = UpdateState::Available(manifest);
                    self.download_update_async();
                }
                BackgroundResult::UpdateChecked(Ok(None)) => {
                    self.update_state = UpdateState::UpToDate;
                }
                BackgroundResult::UpdateChecked(Err(err)) => {
                    self.update_state = UpdateState::Error(err);
                }
                BackgroundResult::UpdatePrepared(Ok(prepared)) => {
                    self.pending_update = Some(prepared);
                    self.update_state = UpdateState::Downloading;
                    self.banner_message = Some("Installing update...".to_string());
                    self.apply_pending_update();
                }
                BackgroundResult::UpdatePrepared(Err(err)) => {
                    self.update_state = UpdateState::Error(err.clone());
                    self.banner_message = Some(format!("Update failed: {}", err));
                }
                BackgroundResult::AutoHighlightsProcessed {
                    match_db_id,
                    clips,
                    deleted_vod,
                    remuxed_vod,
                    finished_conversion,
                } => {
                    self.clip_busy = false;
                    self.compiling_reel_match_ids.remove(&match_db_id);
                    if finished_conversion {
                        self.converting_match_ids.remove(&match_db_id);
                    }
                    for c in &clips {
                        let _ = self.db.insert_clip(c);
                        self.show_toast(
                            ToastKind::RecordingSaved,
                            "Highlight Reel Ready",
                            c.title.clone(),
                        );
                    }
                    if let Some(vod) = deleted_vod {
                        let _ = std::fs::remove_file(&vod);
                        let _ = self.db.delete_match(match_db_id);
                    } else if let Some(mp4) = remuxed_vod
                        && let Some(mut m) = self
                            .db
                            .list_matches()
                            .unwrap_or_default()
                            .into_iter()
                            .find(|m| m.id == match_db_id)
                    {
                        m.file_size_bytes =
                            std::fs::metadata(&mp4).map(|meta| meta.len()).unwrap_or(m.file_size_bytes);
                        m.video_path = mp4.to_string_lossy().to_string();
                        let _ = self.db.update_match_summary(&m);
                    }
                    self.refresh_library();
                    self.sync_recording_hud_now();
                }
                BackgroundResult::ReplaySaved(Ok((
                    vod_path,
                    duration_ms,
                    game_id,
                    game_name,
                    map_name,
                    game_mode,
                    agent_name,
                ))) => {
                    let size = std::fs::metadata(&vod_path).map(|m| m.len()).unwrap_or(0);
                    let now_ms = Utc::now().timestamp_millis();
                    let rec = MatchRecord {
                        id: 0,
                        match_id: format!("replay_{}", now_ms),
                        game_id,
                        game_name,
                        map_name: map_name.clone(),
                        game_mode,
                        agent_name,
                        score_display: "Replay".to_string(),
                        won: None,
                        kills: 0,
                        deaths: 0,
                        assists: 0,
                        video_path: vod_path.to_string_lossy().to_string(),
                        started_at_ms: now_ms,
                        duration_ms,
                        file_size_bytes: size,
                        starred: false,
                        is_manual: true,
                    };
                    if let Ok(db_id) = self.db.insert_match(&rec)
                        && vod_path.extension().and_then(|e| e.to_str()) == Some("mkv")
                        && !self.converting_match_ids.contains(&db_id)
                        && let Some(ffmpeg) = self.ffmpeg_path.clone()
                    {
                        self.converting_match_ids.insert(db_id);
                        let tx = self.bg_tx.clone();
                        std::thread::spawn(move || {
                            let mp4_path = vod_path.with_extension("mp4");
                            let remuxed_vod = if convert_to_compact_mp4(&ffmpeg, &vod_path, &mp4_path).is_ok() {
                                let _ = std::fs::remove_file(&vod_path);
                                Some(mp4_path)
                            } else {
                                None
                            };
                            let _ = tx.send(BackgroundResult::AutoHighlightsProcessed {
                                match_db_id: db_id,
                                clips: Vec::new(),
                                deleted_vod: None,
                                remuxed_vod,
                                finished_conversion: true,
                            });
                        });
                    }
                    self.banner_message = Some(format!("Instant Replay saved ({})", map_name));
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "Replay Saved",
                        format!("{} · {}s", map_name, duration_ms / 1000),
                    );
                    self.refresh_library();
                }
                BackgroundResult::ReplaySaved(Err(err)) => {
                    self.banner_message = Some(format!("Replay save failed: {}", err));
                    self.show_toast(ToastKind::Warning, "Replay Failed", err);
                }
                BackgroundResult::DiscordShared(Ok(title)) => {
                    self.banner_message = Some(format!("Shared to Discord: {}", title));
                    self.show_toast(ToastKind::RecordingSaved, "Shared to Discord", title);
                }
                BackgroundResult::DiscordShared(Err(err)) => {
                    self.banner_message = Some(format!("Discord share failed: {}", err));
                    self.show_toast(ToastKind::Warning, "Discord Share Failed", err);
                }
                BackgroundResult::RonBridgeInstalled(Ok(win64_dir)) => {
                    self.ron_bridge_status = RonBridgeStatus::Installed { win64_dir };
                    self.ron_pending_install_dir = None;
                    self.banner_message = Some("Ready or Not Auto Per-Mission Bridge installed".to_string());
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "Ready or Not Bridge Ready",
                        "Auto per-mission recording & live highlights enabled",
                    );
                }
                BackgroundResult::RonBridgeInstalled(Err(err)) => {
                    log::error!("Ready or Not bridge install failed: {}", err);
                    self.ron_bridge_status = RonBridgeStatus::Error(err.clone());
                    self.banner_message = Some(format!("Ready or Not bridge install failed: {}", err));
                }
                BackgroundResult::LolLiveState(opt_state) => {
                    self.lol_poll_in_flight = false;
                    if let Some(st) = opt_state
                        && let Some(db_id) = self.active_match_db_id
                        && self
                            .active_game
                            .as_ref()
                            .is_some_and(|(gid, _, _)| gid == "league_of_legends")
                    {
                        if self.lol_last_match_id != Some(db_id) {
                            self.lol_last_match_id = Some(db_id);
                            self.lol_last_event_id = -1;
                        }
                        if let Some(mut m) = self.matches.iter().find(|m| m.id == db_id).cloned() {
                            let mut changed = false;
                            if !st.champion_name.is_empty() && m.agent_name != st.champion_name {
                                m.agent_name = st.champion_name.clone();
                                changed = true;
                            }
                            if !st.game_mode.is_empty() && m.map_name != st.game_mode {
                                m.map_name = st.game_mode.clone();
                                m.game_mode = st.game_mode.clone();
                                changed = true;
                            }
                            if m.kills != st.kills || m.deaths != st.deaths || m.assists != st.assists {
                                m.kills = st.kills;
                                m.deaths = st.deaths;
                                m.assists = st.assists;
                                changed = true;
                            }
                            if changed {
                                let _ = self.db.update_match_summary(&m);
                                if let Some(slot) = self.matches.iter_mut().find(|x| x.id == db_id) {
                                    *slot = m;
                                }
                            }
                        }
                        for ev in st.events {
                            if ev.event_id > self.lol_last_event_id {
                                self.lol_last_event_id = ev.event_id;
                                let detail = if st.champion_name.is_empty() {
                                    st.game_mode.clone()
                                } else {
                                    format!("{} · {}", st.champion_name, st.game_mode)
                                };
                                self.pin_live_highlight(ev.kind, &ev.label, &detail);
                            }
                        }
                    }
                }
            }
        }

        if self.started_instant.elapsed() >= Duration::from_secs(3)
            && self
                .last_backfill_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
        {
            self.last_backfill_check = Some(Instant::now());
            if !self.is_recording() {
                let candidates: Vec<i64> = self
                    .matches
                    .iter()
                    .filter(|m| {
                        !m.is_manual
                            && m.game_id == "valorant"
                            && m.duration_ms > 0
                            && m.score_display.is_empty()
                            && !self.syncing_match_ids.contains(&m.id)
                            && !self.converting_match_ids.contains(&m.id)
                            && !self.expired_unsynced_ids.contains(&m.id)
                            && Path::new(&m.video_path).exists()
                    })
                    .take(2)
                    .map(|m| m.id)
                    .collect();
                for id in candidates {
                    self.sync_match_highlights_async(id, false);
                }
            }
        }

        // Lightweight 2.5s scan for non-Valorant games (Ready or Not, CS2, LoL, custom games, etc.)
        if self.active_match.is_none()
            && self
                .last_game_scan
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(2500))
        {
            self.last_game_scan = Some(Instant::now());
            self.poll_other_games(&mut cmd);
        }

        // 1.0s Ready or Not per-mission telemetry watcher (when bridge is installed and RoN is running)
        if self
            .active_game
            .as_ref()
            .is_some_and(|(gid, _, _)| gid == "ready_or_not")
            && matches!(self.ron_bridge_status, RonBridgeStatus::Installed { .. })
            && self
                .last_ron_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1000))
        {
            self.last_ron_poll = Some(Instant::now());
            self.poll_ron_mission_state(&mut cmd);
        }

        // 1.5s League of Legends Live Client Data API (:2999) async poll (0% CPU when not playing LoL)
        if self
            .active_game
            .as_ref()
            .is_some_and(|(gid, _, _)| gid == "league_of_legends")
            && self.is_recording()
            && !self.lol_poll_in_flight
            && self
                .last_lol_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1500))
        {
            self.last_lol_poll = Some(Instant::now());
            self.lol_poll_in_flight = true;
            let tx = self.bg_tx.clone();
            std::thread::spawn(move || {
                let st = crate::lol_bridge::fetch_live_state();
                let _ = tx.send(BackgroundResult::LolLiveState(st));
            });
        }

        // 1.0s CS2 Valve GSI live telemetry poll (0% CPU when not playing CS2)
        if self
            .active_game
            .as_ref()
            .is_some_and(|(gid, _, _)| gid == "cs2")
            && self.is_recording()
            && self
                .last_cs2_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1000))
        {
            self.last_cs2_poll = Some(Instant::now());
            self.poll_cs2_gsi_state();
        }

        if self.is_recording() {
            if self
                .last_hud_update
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(450))
            {
                self.last_hud_update = Some(Instant::now());
                self.sync_recording_hud_now();
            }
        } else if self.last_hud_update.take().is_some() {
            self.sync_recording_hud_now();
        }

        if self
            .last_rpc_sync
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
        {
            self.last_rpc_sync = Some(Instant::now());
            self.sync_discord_rpc_now();
        }

        cmd
    }

    fn poll_cs2_gsi_state(&mut self) {
        let state = match self.cs2_gsi_state.lock() {
            Ok(g) => g.clone(),
            Err(_) => None,
        };
        let Some(st) = state else {
            return;
        };
        if st.updated_at.elapsed() > Duration::from_secs(20) {
            return;
        }
        let Some(db_id) = self.active_match_db_id else {
            return;
        };
        if self.cs2_last_match_id != Some(db_id) {
            self.cs2_last_match_id = Some(db_id);
            self.cs2_last_round = st.round;
            self.cs2_last_round_kills = st.round_kills;
        }

        if let Some(mut m) = self.matches.iter().find(|m| m.id == db_id).cloned() {
            let score = format!("{}-{}", st.score_ct, st.score_t);
            let mut changed = false;
            if !st.map_name.is_empty() && m.map_name != st.map_name {
                m.map_name = st.map_name.clone();
                changed = true;
            }
            if !st.mode.is_empty() && m.game_mode != st.mode {
                m.game_mode = st.mode.clone();
                changed = true;
            }
            if m.score_display != score {
                m.score_display = score;
                changed = true;
            }
            if m.kills != st.kills || m.deaths != st.deaths || m.assists != st.assists {
                m.kills = st.kills;
                m.deaths = st.deaths;
                m.assists = st.assists;
                changed = true;
            }
            if changed {
                let _ = self.db.update_match_summary(&m);
                if let Some(slot) = self.matches.iter_mut().find(|x| x.id == db_id) {
                    *slot = m;
                }
            }
        }

        if st.phase == "live" && st.round > self.cs2_last_round {
            self.cs2_last_round = st.round;
            self.cs2_last_round_kills = 0;
            self.pin_live_highlight(
                HighlightKind::RoundStart,
                &format!("Round {}", st.round + 1),
                &format!("{} · {}-{}", st.map_name, st.score_ct, st.score_t),
            );
        }

        if st.round_kills > self.cs2_last_round_kills {
            let rk = st.round_kills;
            self.cs2_last_round_kills = rk;
            let (kind, label) = match rk {
                5.. => (HighlightKind::Ace, "ACE (5K)"),
                4 => (HighlightKind::MultiKill4, "4K"),
                3 => (HighlightKind::MultiKill3, "3K"),
                2 => (HighlightKind::MultiKill2, "2K"),
                _ => (
                    HighlightKind::Kill,
                    if st.round_killhs > 0 {
                        "Headshot Kill"
                    } else {
                        "Kill"
                    },
                ),
            };
            self.pin_live_highlight(
                kind,
                label,
                &format!("{} · Round {}", st.map_name, st.round + 1),
            );
        }
    }

    fn poll_ron_mission_state(&mut self, cmd: &mut UiCommand) {
        let Some(state) = read_live_state() else {
            return;
        };
        self.ron_live_state = Some(state.clone());

        let ron_auto_enabled = self.settings.auto_record_other_games
            && self.settings.capture_mode != CaptureMode::Manual
            && self
                .settings
                .game_profiles
                .iter()
                .find(|p| p.id == "ready_or_not")
                .is_some_and(|p| p.auto_record);

        let in_live_mission = state.phase == "mission" && !state.mission_ended;

        if in_live_mission {
            self.ron_mission_end_since = None;

            if ron_auto_enabled && !self.is_recording() {
                let win = self.active_game.as_ref().map(|(_, _, w)| w.clone());
                let map_label = if state.map_name.is_empty() {
                    "Ready or Not".to_string()
                } else {
                    state.map_name.clone()
                };
                let ron_settings = self.settings.effective_for_game("ready_or_not");
                if ron_settings.capture_mode == CaptureMode::InstantReplay {
                    let ron_dir = self.game_recordings_dir("Ready or Not");
                    if let Some(rec) = &mut self.recorder {
                        match rec.start_replay_buffer(
                            &ron_settings,
                            &ron_dir,
                            false,
                            win.as_ref(),
                        ) {
                            Ok(session) => {
                                self.active_match_db_id = None;
                                self.recording_game_name = Some(map_label.clone());
                                self.ron_recording_mission = true;
                                self.show_toast(
                                    ToastKind::RecordingStarted,
                                    format!("Replay Buffer · {}", map_label),
                                    format!(
                                        "Ready or Not · {} ({}s)",
                                        crate::theme::friendly_encoder_name(&session.encoder_id),
                                        self.settings.storage.replay_buffer_sec
                                    ),
                                );
                                if self.settings.stealth_in_game {
                                    *cmd = UiCommand::HideForInGameStealth;
                                }
                                self.sync_recording_hud_now();
                                self.sync_discord_rpc_now();
                            }
                            Err(err) => {
                                log::error!("RoN mission replay buffer failed: {}", err);
                            }
                        }
                    }
                } else {
                    let safe_map: String = map_label
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    let stamp = Utc::now().format("%Y%m%d_%H%M%S");
                    let file_name = format!("ready_or_not_{}_{}.mkv", safe_map, stamp);
                    let out_path = self.game_recordings_dir("Ready or Not").join(file_name);
                    if let Some(rec) = &mut self.recorder {
                        match rec.start_recording(&ron_settings, &out_path, false, win.as_ref()) {
                            Ok(session) => {
                                let encoder_label =
                                    crate::theme::friendly_encoder_name(&session.encoder_id)
                                        .to_string();
                                log::info!(
                                    "Ready or Not mission recording started: {} (encoder={})",
                                    map_label,
                                    session.encoder_id
                                );
                                let rec_row = MatchRecord {
                                    id: 0,
                                    match_id: format!(
                                        "ron_{}_{}",
                                        safe_map, session.started_at_epoch_ms
                                    ),
                                    game_id: "ready_or_not".to_string(),
                                    game_name: "Ready or Not".to_string(),
                                    map_name: map_label.clone(),
                                    game_mode: "Mission".to_string(),
                                    agent_name: encoder_label.clone(),
                                    score_display: String::new(),
                                    won: None,
                                    kills: 0,
                                    deaths: 0,
                                    assists: 0,
                                    video_path: session.output_path.to_string_lossy().to_string(),
                                    started_at_ms: session.started_at_epoch_ms,
                                    duration_ms: 0,
                                    file_size_bytes: 0,
                                    starred: false,
                                    is_manual: true,
                                };
                                if let Ok(id) = self.db.insert_match(&rec_row) {
                                    self.active_match_db_id = Some(id);
                                }
                                self.recording_game_name = Some(map_label.clone());
                                self.ron_recording_mission = true;
                                self.ron_last_neutralized = state.suspects_neutralized;
                                self.ron_last_arrested = state.suspects_arrested;
                                self.ron_last_evidence = state.evidence_collected;
                                self.ron_last_objectives = state.objectives_completed;
                                self.ron_last_dead = state.player_dead;
                                self.show_toast(
                                    ToastKind::RecordingStarted,
                                    format!("Mission · {}", map_label),
                                    format!(
                                        "Ready or Not · {} · {} bookmark",
                                        encoder_label, self.settings.hotkeys.bookmark_key
                                    ),
                                );
                                if self.settings.stealth_in_game {
                                    *cmd = UiCommand::HideForInGameStealth;
                                }
                                self.refresh_library();
                                self.sync_recording_hud_now();
                                self.sync_discord_rpc_now();
                            }
                            Err(err) => {
                                log::error!("RoN mission recording failed: {}", err);
                                self.show_toast(
                                    ToastKind::Warning,
                                    "Mission Record Failed",
                                    err.to_string(),
                                );
                            }
                        }
                    }
                }
            } else if self.ron_recording_mission && self.is_recording() {
                // Live highlight pinning during an active Ready or Not mission (self-attributed)
                if state.suspects_neutralized > self.ron_last_neutralized {
                    let delta = (state.suspects_neutralized - self.ron_last_neutralized).min(5);
                    for _ in 0..delta {
                        self.pin_live_highlight(
                            HighlightKind::Kill,
                            "Suspect Down",
                            &format!("{} · Neutralized by you", state.map_name),
                        );
                    }
                    self.ron_last_neutralized = state.suspects_neutralized;
                }
                if state.suspects_arrested > self.ron_last_arrested {
                    let delta = (state.suspects_arrested - self.ron_last_arrested).min(5);
                    for _ in 0..delta {
                        self.pin_live_highlight(
                            HighlightKind::Bookmark,
                            "Arrested",
                            &format!("{} · Cuffed by you", state.map_name),
                        );
                    }
                    self.ron_last_arrested = state.suspects_arrested;
                }
                if state.evidence_collected > self.ron_last_evidence {
                    let delta = (state.evidence_collected - self.ron_last_evidence).min(5);
                    for _ in 0..delta {
                        self.pin_live_highlight(
                            HighlightKind::Bookmark,
                            "Evidence",
                            &format!("{} · Evidence bagged by you", state.map_name),
                        );
                    }
                    self.ron_last_evidence = state.evidence_collected;
                }
                if state.objectives_completed > self.ron_last_objectives {
                    let delta = (state.objectives_completed - self.ron_last_objectives).min(3);
                    let obj_detail = if state.last_objective_name.is_empty() {
                        format!("{} · Objective completed", state.map_name)
                    } else {
                        format!("{} · {}", state.map_name, state.last_objective_name)
                    };
                    for _ in 0..delta {
                        self.pin_live_highlight(
                            HighlightKind::Clutch,
                            "Objective",
                            &obj_detail,
                        );
                    }
                    self.ron_last_objectives = state.objectives_completed;
                }
                if state.player_dead && !self.ron_last_dead {
                    self.pin_live_highlight(
                        HighlightKind::Death,
                        "Officer Down",
                        &format!("{} · Incapacitated", state.map_name),
                    );
                    self.ron_last_dead = true;
                } else if !state.player_dead {
                    self.ron_last_dead = false;
                }
            }
        } else if self.ron_recording_mission && self.is_recording() {
            // Stop immediately upon returning to HQ/Menu, or after a 4s grace window on mission scoreboard
            let should_stop = if state.phase != "mission" {
                true
            } else {
                let since = self.ron_mission_end_since.get_or_insert_with(Instant::now);
                since.elapsed() >= Duration::from_secs(4)
            };
            if should_stop {
                self.ron_recording_mission = false;
                self.ron_mission_end_since = None;
                let _ = self.stop_active_recording(None);
                if self.settings.stealth_in_game {
                    *cmd = UiCommand::ShowWindow;
                }
                self.sync_discord_rpc_now();
            }
        }
    }

    fn poll_other_games(&mut self, cmd: &mut UiCommand) {
        let windows = list_capturable_windows();
        let found = self.settings.game_profiles.iter().find_map(|prof| {
            windows
                .iter()
                .find(|w| prof.matches_window(&w.exe_name, &w.title))
                .map(|w| (prof.clone(), w.clone()))
        });

        if let Some((profile, win)) = found {
            self.game_absent_ticks = 0;
            let is_new_game = self
                .active_game
                .as_ref()
                .is_none_or(|(gid, _, _)| gid != &profile.id);
            self.active_game = Some((profile.id.clone(), profile.name.clone(), win.clone()));

            if is_new_game {
                log::info!(
                    "Detected game: {} ({}) window={}x{}",
                    profile.name,
                    win.exe_name,
                    win.width,
                    win.height
                );
                self.sync_discord_rpc_now();
            }

            // When Ready or Not has UpscaleBridge installed, mission start/stop is driven
            // by poll_ron_mission_state() instead of recording the whole HQ/lobby session.
            let handled_by_ron_bridge = profile.id == "ready_or_not"
                && matches!(self.ron_bridge_status, RonBridgeStatus::Installed { .. });

            let should_auto = !handled_by_ron_bridge
                && self.settings.auto_record_other_games
                && profile.auto_record
                && self.settings.capture_mode != CaptureMode::Manual;

            if should_auto && !self.is_recording() && is_new_game {
                let eff_settings = self.settings.effective_for_game(&profile.id);
                if eff_settings.capture_mode == CaptureMode::InstantReplay {
                    let game_dir = self.game_recordings_dir(&profile.name);
                    if let Some(rec) = &mut self.recorder {
                        match rec.start_replay_buffer(
                            &eff_settings,
                            &game_dir,
                            false,
                            Some(&win),
                        ) {
                            Ok(session) => {
                                self.active_match_db_id = None;
                                self.recording_game_name = Some(profile.name.clone());
                                self.show_toast(
                                    ToastKind::RecordingStarted,
                                    format!("Replay Buffer · {}", profile.name),
                                    format!(
                                        "{} ({}s) · {} to save",
                                        crate::theme::friendly_encoder_name(&session.encoder_id),
                                        self.settings.storage.replay_buffer_sec,
                                        self.settings.hotkeys.bookmark_key
                                    ),
                                );
                                if self.settings.stealth_in_game {
                                    *cmd = UiCommand::HideForInGameStealth;
                                }
                                self.sync_recording_hud_now();
                                self.sync_discord_rpc_now();
                            }
                            Err(err) => {
                                log::error!("Replay buffer for {} failed: {}", profile.name, err);
                                self.banner_message =
                                    Some(format!("Replay buffer failed: {}", err));
                            }
                        }
                    }
                } else {
                    let stamp = Utc::now().format("%Y%m%d_%H%M%S");
                    let file_name = format!("{}_{}.mkv", profile.id, stamp);
                    let out_path = self.game_recordings_dir(&profile.name).join(file_name);
                    if let Some(rec) = &mut self.recorder {
                        match rec.start_recording(&eff_settings, &out_path, false, Some(&win)) {
                            Ok(session) => {
                                let encoder_label =
                                    crate::theme::friendly_encoder_name(&session.encoder_id)
                                        .to_string();
                                log::info!(
                                    "Auto-recording {} started (encoder={} source={})",
                                    profile.name,
                                    session.encoder_id,
                                    session.capture_source
                                );
                                let rec_row = MatchRecord {
                                    id: 0,
                                    match_id: format!(
                                        "{}_{}",
                                        profile.id, session.started_at_epoch_ms
                                    ),
                                    game_id: profile.id.clone(),
                                    game_name: profile.name.clone(),
                                    map_name: profile.name.clone(),
                                    game_mode: "Session".to_string(),
                                    agent_name: encoder_label.clone(),
                                    score_display: String::new(),
                                    won: None,
                                    kills: 0,
                                    deaths: 0,
                                    assists: 0,
                                    video_path: session.output_path.to_string_lossy().to_string(),
                                    started_at_ms: session.started_at_epoch_ms,
                                    duration_ms: 0,
                                    file_size_bytes: 0,
                                    starred: false,
                                    is_manual: true,
                                };
                                if let Ok(id) = self.db.insert_match(&rec_row) {
                                    self.active_match_db_id = Some(id);
                                }
                                self.recording_game_name = Some(profile.name.clone());
                                self.show_toast(
                                    ToastKind::RecordingStarted,
                                    format!("Recording {}", profile.name),
                                    format!(
                                        "{} · {} bookmark · {} stop",
                                        encoder_label,
                                        self.settings.hotkeys.bookmark_key,
                                        self.settings.hotkeys.manual_toggle_key
                                    ),
                                );
                                if self.settings.stealth_in_game {
                                    *cmd = UiCommand::HideForInGameStealth;
                                }
                                self.refresh_library();
                                self.sync_recording_hud_now();
                                self.sync_discord_rpc_now();
                            }
                            Err(err) => {
                                log::error!(
                                    "Auto-record {} failed: {}",
                                    profile.name,
                                    err
                                );
                                self.banner_message =
                                    Some(format!("Auto-record {} failed: {}", profile.name, err));
                                self.show_toast(
                                    ToastKind::Warning,
                                    format!("{} Record Failed", profile.name),
                                    err.to_string(),
                                );
                            }
                        }
                    }
                }
            }
        } else if self.active_game.is_some() {
            self.game_absent_ticks = self.game_absent_ticks.saturating_add(1);
            // Wait 2 consecutive scans (~5s) so alt-tabs / loading screens never cut a session short
            if self.game_absent_ticks >= 2 {
                let ended = self.active_game.take();
                let ended_id = ended.as_ref().map(|(id, _, _)| id.clone()).unwrap_or_default();
                let ended_name = ended.map(|(_, name, _)| name).unwrap_or_default();
                self.game_absent_ticks = 0;
                log::info!("Game closed: {}", ended_name);
                if ended_id == "ready_or_not" {
                    self.ron_live_state = None;
                    self.ron_mission_end_since = None;
                    clear_stale_state_file();
                    if let Some(pending_dir) = self.ron_pending_install_dir.take() {
                        self.install_ron_bridge_async(pending_dir);
                    }
                }
                if self.is_recording() && (self.recording_game_name.is_some() || self.ron_recording_mission) {
                    let _ = self.stop_active_recording(None);
                    if self.settings.stealth_in_game {
                        *cmd = UiCommand::ShowWindow;
                    }
                }
                self.sync_discord_rpc_now();
            }
        }
    }

    fn stop_active_recording(&mut self, _match_id: Option<&str>) -> Result<()> {
        self.recording_game_name = None;
        self.ron_recording_mission = false;
        self.ron_mission_end_since = None;
        let stopped = if let Some(rec) = &mut self.recorder {
            rec.stop_recording()?
        } else {
            None
        };
        let mut toast_summary: Option<(i64, String, bool, i64, PathBuf)> = None;
        if let (Some(session), Some(db_id)) = (stopped, self.active_match_db_id.take())
            && let Some(mut m) = self
                .db
                .list_matches()
                .unwrap_or_default()
                .into_iter()
                .find(|m| m.id == db_id)
        {
            m.duration_ms = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
            m.file_size_bytes = std::fs::metadata(&session.output_path)
                .map(|meta| meta.len())
                .unwrap_or(0);
            self.db.update_match_summary(&m)?;
            toast_summary = Some((
                m.id,
                m.map_name.clone(),
                m.is_manual,
                m.duration_ms,
                session.output_path,
            ));
        }

        let mut auto_sync_id: Option<i64> = None;
        let mut manual_convert_target: Option<(i64, PathBuf)> = None;
        if let Some((db_id, map_name, is_manual, duration_ms, out_path)) = toast_summary {
            let subtitle = if is_manual {
                manual_convert_target = Some((db_id, out_path));
                let label = if map_name.is_empty() {
                    "Recording".to_string()
                } else {
                    map_name
                };
                format!("{} · {}", label, format_ms(duration_ms))
            } else {
                auto_sync_id = Some(db_id);
                format!(
                    "{} · {} · Syncing highlights...",
                    map_name,
                    format_ms(duration_ms)
                )
            };
            self.banner_message = Some(format!("Recording saved: {}", subtitle));
            self.show_toast(ToastKind::RecordingSaved, "Recording Saved", subtitle);
        }

        if self.settings.storage.auto_cleanup
            && let Ok(removed) =
                enforce_storage_quota(&self.db, self.settings.storage.max_storage_gb)
        {
            for p in removed {
                crate::player_view::VideoPlayerView::invalidate_cache_for(&p);
                crate::thumbnails::ThumbnailCache::invalidate_for(&p);
            }
        }
        self.refresh_library();
        self.sync_recording_hud_now();
        if let Some(id) = auto_sync_id {
            self.server_in_progress_ids.insert(id);
            self.sync_match_highlights_async(id, false);
        } else if let Some((db_id, vod_path)) = manual_convert_target
            && vod_path.extension().and_then(|e| e.to_str()) == Some("mkv")
            && !self.converting_match_ids.contains(&db_id)
            && let Some(ffmpeg) = self.ffmpeg_path.clone()
        {
            self.converting_match_ids.insert(db_id);
            let tx = self.bg_tx.clone();
            std::thread::spawn(move || {
                let mp4_path = vod_path.with_extension("mp4");
                let remuxed_vod = if convert_to_compact_mp4(&ffmpeg, &vod_path, &mp4_path).is_ok() {
                    let _ = std::fs::remove_file(&vod_path);
                    Some(mp4_path)
                } else {
                    None
                };
                let _ = tx.send(BackgroundResult::AutoHighlightsProcessed {
                    match_db_id: db_id,
                    clips: Vec::new(),
                    deleted_vod: None,
                    remuxed_vod,
                    finished_conversion: true,
                });
            });
        }
        Ok(())
    }

    fn apply_match_details(
        &mut self,
        match_id: &str,
        resolved_match_id: &str,
        player_puuid: &str,
        details: &riot_detector::MatchDetailsResponse,
        clock_skew_ms: i64,
    ) {
        let Ok(all_matches) = self.db.list_matches() else {
            return;
        };
        let Some(mut target) = all_matches
            .into_iter()
            .find(|m| m.match_id == match_id || m.match_id == resolved_match_id)
        else {
            return;
        };
        self.apply_match_details_for_record(
            &mut target,
            resolved_match_id,
            player_puuid,
            details,
            clock_skew_ms,
        );
    }

    fn apply_match_details_by_db_id(
        &mut self,
        match_db_id: i64,
        resolved_match_id: &str,
        player_puuid: &str,
        details: &riot_detector::MatchDetailsResponse,
        clock_skew_ms: i64,
    ) {
        let Ok(all_matches) = self.db.list_matches() else {
            return;
        };
        let Some(mut target) = all_matches.into_iter().find(|m| m.id == match_db_id) else {
            return;
        };
        self.apply_match_details_for_record(
            &mut target,
            resolved_match_id,
            player_puuid,
            details,
            clock_skew_ms,
        );
    }

    fn apply_match_details_for_record(
        &mut self,
        target: &mut MatchRecord,
        resolved_match_id: &str,
        player_puuid: &str,
        details: &riot_detector::MatchDetailsResponse,
        clock_skew_ms: i64,
    ) {
        self.syncing_match_ids.remove(&target.id);
        self.server_in_progress_ids.remove(&target.id);
        self.expired_unsynced_ids.remove(&target.id);

        let q_lower = details.match_info.queue_id.trim().to_ascii_lowercase();
        let is_respawn_mode = q_lower == "deathmatch"
            || q_lower == "hurm"
            || q_lower == "teamdeathmatch"
            || details.teams.len() > 2
            || details.round_results.len() <= 1;
        let round_barriers: Vec<Option<i64>> = details
            .round_results
            .iter()
            .map(|rr| {
                let mut kills = if !rr.kills.is_empty() {
                    rr.kills.clone()
                } else {
                    rr.player_stats
                        .iter()
                        .flat_map(|ps| ps.kills.iter().cloned())
                        .collect()
                };
                kills.sort_by_key(|k| k.game_time);
                kills.first().map(|k| k.game_time - k.round_time)
            })
            .collect();
        let buy_phase0_ms = if q_lower == "swiftplay" || q_lower == "spikerush" {
            30_000
        } else {
            45_000
        };
        let mut death_gts: Vec<i64> = details
            .round_results
            .iter()
            .flat_map(|rr| {
                if !rr.kills.is_empty() {
                    rr.kills.clone()
                } else {
                    rr.player_stats
                        .iter()
                        .flat_map(|ps| ps.kills.iter().cloned())
                        .collect()
                }
            })
            .chain(details.kills.iter().cloned())
            .filter(|k| k.victim == player_puuid)
            .map(|k| k.game_time)
            .collect();
        death_gts.sort_unstable();
        death_gts.dedup();
        let exact_t0 = find_match_t0_from_rounds(
            &default_shooter_log_path(),
            resolved_match_id,
            &round_barriers,
            buy_phase0_ms,
            is_respawn_mode,
            &death_gts,
        );

        let analyzed = analyze_match_details_with_t0(
            details,
            player_puuid,
            target.started_at_ms,
            clock_skew_ms,
            target.duration_ms,
            exact_t0,
        );

        target.match_id = resolved_match_id.to_string();
        target.map_name = analyzed.map_name.clone();
        target.game_mode = analyzed.game_mode.clone();
        target.agent_name = analyzed.agent_name.clone();
        target.score_display = analyzed.score_display.clone();
        target.won = analyzed.won;
        target.kills = analyzed.kills;
        target.deaths = analyzed.deaths;
        target.assists = analyzed.assists;
        let _ = self.db.update_match_summary(target);

        let mut existing = self.db.list_highlights(target.id).unwrap_or_default();
        let bookmarks: Vec<HighlightEventRecord> = existing
            .drain(..)
            .filter(|e| e.kind == HighlightKind::Bookmark)
            .collect();
        let mut combined = analyzed.events;
        combined.extend(bookmarks);
        combined.sort_by_key(|e| e.video_offset_ms);
        let _ = self.db.replace_highlights(target.id, &combined);

        let ffmpeg = self.ffmpeg_path.clone();
        let capture_mode = self.settings.capture_mode;
        let convert_mp4 = true;
        let lead_in = self.settings.storage.highlight_lead_in_sec;
        let lead_out = self.settings.storage.highlight_lead_out_sec;
        let merge_gap = self.settings.storage.merge_gap_sec;
        let clips_dir = self.game_clips_dir(&target.game_name);

        let ranges = build_merged_highlight_ranges(
            &combined,
            lead_in,
            lead_out,
            merge_gap,
            target.duration_ms,
        );
        let ranges_empty = ranges.is_empty();
        let already_has_reel = self
            .clips
            .iter()
            .any(|c| c.match_db_id == Some(target.id) && c.title.contains("Highlight Reel"))
            || self.compiling_reel_match_ids.contains(&target.id);
        let should_compile_reel = false;
        let _ = (already_has_reel, capture_mode);

        let crossfade = self.settings.storage.reel_crossfade;
        let vod_path = PathBuf::from(&target.video_path);
        let should_run_reel = !ranges_empty && should_compile_reel;
        let should_convert_mp4 = convert_mp4
            && vod_path.extension().and_then(|e| e.to_str()) == Some("mkv")
            && !self.converting_match_ids.contains(&target.id)
            && (capture_mode != CaptureMode::HighlightsOnly || ranges_empty || !should_compile_reel);

        if let Some(ffmpeg) = ffmpeg
            && (should_run_reel || should_convert_mp4)
        {
            let match_db_id = target.id;
            let map_name = target.map_name.clone();
            let kills = target.kills;
            let tx = self.bg_tx.clone();
            if should_run_reel {
                self.clip_busy = true;
                self.compiling_reel_match_ids.insert(match_db_id);
            }
            if should_convert_mp4 {
                self.converting_match_ids.insert(match_db_id);
            }

            std::thread::spawn(move || {
                let mut created = Vec::new();
                let mut deleted_vod = None;
                let mut remuxed_vod = None;

                if should_run_reel {
                    let safe_map: String = map_name
                        .chars()
                        .map(|c| {
                            if c.is_alphanumeric() || c == '-' || c == '_' {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    let reel_mp4 = clips_dir.join(format!(
                        "Highlight_{}_{}.mp4",
                        safe_map,
                        Utc::now().format("%Y%m%d_%H%M%S")
                    ));
                    let opts = ClipExportOptions {
                        crossfade,
                        ..ClipExportOptions::default()
                    };
                    if let Ok(compiled_ms) =
                        compile_highlight_reel_with_options(&ffmpeg, &vod_path, &reel_mp4, &ranges, opts)
                    {
                        let size = std::fs::metadata(&reel_mp4).map(|m| m.len()).unwrap_or(0);
                        let title = if kills > 0 {
                            format!("{} · Highlight Reel ({}K)", map_name, kills)
                        } else {
                            format!("{} · Highlight Reel ({} clips)", map_name, ranges.len())
                        };
                        created.push(ClipRecord {
                            id: 0,
                            match_db_id: Some(match_db_id),
                            title,
                            file_path: reel_mp4.to_string_lossy().to_string(),
                            start_ms: 0,
                            end_ms: compiled_ms,
                            created_at_ms: Utc::now().timestamp_millis(),
                            file_size_bytes: size,
                        });
                        if capture_mode == CaptureMode::HighlightsOnly {
                            deleted_vod = Some(vod_path.clone());
                        }
                    }
                }

                if deleted_vod.is_none() && should_convert_mp4 {
                    let mp4_path = vod_path.with_extension("mp4");
                    if convert_to_compact_mp4(&ffmpeg, &vod_path, &mp4_path).is_ok() {
                        let _ = std::fs::remove_file(&vod_path);
                        remuxed_vod = Some(mp4_path);
                    }
                }

                let _ = tx.send(BackgroundResult::AutoHighlightsProcessed {
                    match_db_id,
                    clips: created,
                    deleted_vod,
                    remuxed_vod,
                    finished_conversion: should_convert_mp4,
                });
            });
        }

        if !ranges_empty && should_compile_reel {
            self.banner_message = Some(format!(
                "Highlights synced: {} ({}) · {}/{}/{}",
                target.map_name, target.score_display, target.kills, target.deaths, target.assists
            ));
            self.show_toast(
                ToastKind::RecordingSaved,
                "Highlights Ready",
                format!(
                    "{} ({}) · K/D/A {}/{}/{}",
                    target.map_name,
                    target.score_display,
                    target.kills,
                    target.deaths,
                    target.assists
                ),
            );
        } else if ranges_empty {
            self.banner_message = Some(format!(
                "Match synced: {} ({}) · {}/{}/{} — No post-warmup kills to auto-clip",
                target.map_name, target.score_display, target.kills, target.deaths, target.assists
            ));
            self.show_toast(
                ToastKind::Bookmark,
                "Match Synced (0 Kills)",
                format!(
                    "{} ({}) · K/D/A {}/{}/{} — No post-warmup kills to auto-clip",
                    target.map_name,
                    target.score_display,
                    target.kills,
                    target.deaths,
                    target.assists
                ),
            );
        }
        self.refresh_library();
        self.sync_recording_hud_now();
    }

    pub fn shutdown(&mut self) {
        if self.is_recording() {
            let _ = self.stop_active_recording(None);
        }
        if let Some(t) = self.toast.take() {
            t.shutdown();
        }
        if let Some(ov) = self.tracker_overlay.take() {
            ov.shutdown();
        }
    }

    #[cfg(test)]
    pub fn test_stub() -> Self {
        let (_r_tx, riot_rx) = tokio::sync::mpsc::unbounded_channel();
        let (bg_tx, bg_rx) = channel();
        Self {
            settings: AppSettings::default(),
            db: Database::open_in_memory().expect("in-memory db"),
            recorder: None,
            capabilities: SystemCapabilities::default(),
            riot_state: SessionLoopState::Menus,
            riot_status_text: "In Lobby".to_string(),
            active_match: None,
            active_match_db_id: None,
            active_game: None,
            recording_game_name: None,
            ron_bridge_status: RonBridgeStatus::NotFound,
            ron_live_state: None,
            live_tracker: None,
            tracker_overlay_visible: false,
            matches: Vec::new(),
            clips: Vec::new(),
            highlights_cache: HashMap::new(),
            used_storage_bytes: 4_800_000_000,
            ffmpeg_path: None,
            ffmpeg_downloading: false,
            clip_busy: false,
            update_state: UpdateState::Idle,
            pending_update: None,
            banner_message: None,
            riot_rx,
            bg_tx,
            bg_rx,
            hotkey_manager: None,
            bookmark_hotkey: None,
            manual_hotkey: None,
            hud_hotkey: None,
            tracker_hotkey: None,
            toast: None,
            tracker_overlay: None,
            discord_rpc: None,
            last_rpc_sync: None,
            last_game_scan: None,
            game_absent_ticks: 0,
            last_ron_poll: None,
            ron_mission_end_since: None,
            ron_last_neutralized: 0,
            ron_last_arrested: 0,
            ron_last_evidence: 0,
            ron_last_objectives: 0,
            ron_last_dead: false,
            ron_recording_mission: false,
            ron_pending_install_dir: None,
            cs2_gsi_state: std::sync::Arc::new(std::sync::Mutex::new(None)),
            last_cs2_poll: None,
            cs2_last_round: -1,
            cs2_last_round_kills: 0,
            cs2_last_match_id: None,
            last_lol_poll: None,
            lol_poll_in_flight: false,
            lol_last_event_id: -1,
            lol_last_match_id: None,
            syncing_match_ids: HashSet::new(),
            server_in_progress_ids: HashSet::new(),
            expired_unsynced_ids: HashSet::new(),
            compiling_reel_match_ids: HashSet::new(),
            converting_match_ids: HashSet::new(),
            last_backfill_check: None,
            last_hud_update: None,
            last_health_sample: None,
            current_obs_fps: None,
            started_epoch_secs: 0,
            started_instant: Instant::now(),
        }
    }
}

pub fn format_ms(ms: i64) -> String {
    let total_sec = (ms.max(0)) / 1000;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    format!("{:02}:{:02}", mins, secs)
}

pub fn open_in_explorer(path: &Path) {
    let _ = if path.is_dir() {
        std::process::Command::new("explorer").arg(path).spawn()
    } else {
        std::process::Command::new("explorer")
            .args(["/select,", path.to_string_lossy().as_ref()])
            .spawn()
    };
}

/// Deletes a file either by moving it to the Windows Recycle Bin (`move_to_recycle_bin = true`)
/// or removing it permanently from disk (`move_to_recycle_bin = false`).
pub fn delete_file_with_mode(path: &Path, move_to_recycle_bin: bool) -> bool {
    if !path.exists() {
        return true;
    }
    if move_to_recycle_bin {
        return move_to_windows_recycle_bin(path);
    }
    std::fs::remove_file(path).is_ok()
}

fn move_to_windows_recycle_bin(path: &Path) -> bool {
    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: *mut core::ffi::c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut core::ffi::c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 0x0003;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain([0u16, 0u16])
        .collect();

    let mut op = ShFileOpStructW {
        hwnd: std::ptr::null_mut(),
        w_func: FO_DELETE,
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO | FOF_NOERRORUI,
        f_any_operations_aborted: 0,
        h_name_mappings: std::ptr::null_mut(),
        lpsz_progress_title: std::ptr::null(),
    };

    let rc = unsafe { SHFileOperationW(&mut op) };
    rc == 0 && op.f_any_operations_aborted == 0 && !path.exists()
}

fn parse_hotkey_or(spec: &str, fallback_mods: Option<Modifiers>, fallback: Code) -> HotKey {
    spec.trim()
        .parse::<HotKey>()
        .unwrap_or_else(|_| HotKey::new(fallback_mods, fallback))
}
