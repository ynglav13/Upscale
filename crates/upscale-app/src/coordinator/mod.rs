mod bridges;
mod integrations;
mod media_ops;

pub use media_ops::{format_ms, open_in_explorer, pick_folder_dialog};

use crate::discord_rpc::DiscordRpc;
use crate::ron_bridge::{RonBridgeStatus, RonLiveState, detect_bridge_status};
use crate::ui::toast_overlay::{ToastKind, ToastOverlay};
use crate::ui::tracker_overlay::TrackerOverlay;
use crate::updater::{PreparedUpdate, UpdateManifest, UpdateState};
use anyhow::Result;
use app_config::{
    AppSettings, CaptureMode, ClipRecord, Database, HighlightEventRecord, MatchRecord,
};
use chrono::Utc;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use media_manager::{convert_to_compact_mp4, find_ffmpeg_exe, total_recordings_bytes};
use recorder_core::{
    CapturableWindow, RecorderEngine, SystemCapabilities, list_capturable_windows,
};
use riot_detector::{
    ActiveMatchContext, DetectorEvent, LiveMatchPhase, LiveTrackerSnapshot, MatchSyncStatus,
    SessionLoopState, WakerCallback, spawn_riot_watcher_with_waker,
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
    YouTubeOAuthFinished(Result<crate::youtube_live::OAuthSignInResult, String>),
    YouTubeChaptersUpdated(Result<String, String>),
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
    pub youtube_auth_busy: bool,
    pub active_youtube_broadcast: Option<crate::youtube_live::ActiveBroadcast>,
    pub last_youtube_vod: Option<(String, String)>,
    pub live_bitrate_mbps: Option<f64>,
    pub live_drop_pct: f64,
    pub live_reconnecting: bool,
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
    dota2_gsi_state: std::sync::Arc<std::sync::Mutex<Option<crate::dota2_gsi::Dota2LiveState>>>,
    last_dota2_poll: Option<Instant>,
    dota2_last_match_id: Option<i64>,
    dota2_last_kills: i32,
    dota2_last_deaths: i32,
    dota2_last_aegis: bool,
    dota2_recent_kill_times: Vec<Instant>,
    last_disk_check: Option<Instant>,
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
    last_stream_health_sample: Option<(Instant, u64, u64, u64)>,
    last_drop_toast_at: Option<Instant>,
    was_stream_reconnecting: bool,
    current_obs_fps: Option<f64>,
    pub screen_countdown_until: Option<Instant>,
    screen_countdown_last_digit: Option<u8>,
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
            youtube_auth_busy: false,
            active_youtube_broadcast: None,
            last_youtube_vod: None,
            live_bitrate_mbps: None,
            live_drop_pct: 0.0,
            live_reconnecting: false,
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
            dota2_gsi_state: std::sync::Arc::new(std::sync::Mutex::new(None)),
            last_dota2_poll: None,
            dota2_last_match_id: None,
            dota2_last_kills: 0,
            dota2_last_deaths: 0,
            dota2_last_aegis: false,
            dota2_recent_kill_times: Vec::new(),
            last_disk_check: None,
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
            last_stream_health_sample: None,
            last_drop_toast_at: None,
            was_stream_reconnecting: false,
            current_obs_fps: None,
            screen_countdown_until: None,
            screen_countdown_last_digit: None,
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
            let dota2_shared = std::sync::Arc::clone(&coord.dota2_gsi_state);
            crate::dota2_gsi::spawn_dota2_gsi_server(dota2_shared);
            std::thread::spawn(|| {
                let _ = crate::cs2_gsi::ensure_cs2_gsi_config_installed();
                let _ = crate::dota2_gsi::ensure_dota2_gsi_config_installed();
                crate::player_view::VideoPlayerView::prune_preview_cache(
                    1_500_000_000,
                    7 * 86_400,
                );
                crate::thumbnails::ThumbnailCache::prune(150_000_000, 14 * 86_400);
            });
            coord.reload_hotkeys();
            coord.check_for_updates_async();
            coord.sync_discord_rpc_now();
            if coord.ffmpeg_path.is_none() {
                coord.start_ffmpeg_download();
            }
        }
        Ok(coord)
    }


    pub fn screen_countdown_secs_left(&self) -> Option<u8> {
        let deadline = self.screen_countdown_until?;
        let rem_ms = deadline.saturating_duration_since(Instant::now()).as_millis();
        if rem_ms == 0 {
            None
        } else {
            Some(((rem_ms + 999) / 1000).clamp(1, 3) as u8)
        }
    }

    pub fn cancel_screen_countdown(&mut self) {
        self.screen_countdown_until = None;
        self.screen_countdown_last_digit = None;
        if let Some(toast) = &self.toast {
            toast.set_countdown(None, false);
        }
    }

    pub fn tick(&mut self) -> UiCommand {
        let mut cmd = UiCommand::None;

        if let Some(deadline) = self.screen_countdown_until {
            let now = Instant::now();
            if now >= deadline {
                self.screen_countdown_until = None;
                self.screen_countdown_last_digit = None;
                if let Some(toast) = &self.toast {
                    toast.set_countdown(None, false);
                }
                if let Err(err) = self.start_screen_recording_now() {
                    self.banner_message = Some(format!("Record error: {}", err));
                }
            } else {
                let rem_ms = deadline.saturating_duration_since(now).as_millis();
                if rem_ms <= 120 {
                    // Hide 120ms before capture begins so the "1" overlay is never captured in frame 1
                    if self.screen_countdown_last_digit.take().is_some()
                        && let Some(toast) = &self.toast
                    {
                        toast.set_countdown(None, false);
                    }
                } else {
                    let digit = ((rem_ms + 999) / 1000).clamp(1, 3) as u8;
                    if self.screen_countdown_last_digit != Some(digit) {
                        self.screen_countdown_last_digit = Some(digit);
                        if let Some(toast) = &self.toast {
                            toast.set_countdown(Some(digit), self.settings.toast_sound);
                        }
                    }
                }
            }
        }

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
                    let val_settings = self.settings.effective_for_game("valorant");
                    let should_record = self.settings.is_auto_record_enabled_for("valorant")
                        && val_settings.capture_mode != CaptureMode::Manual
                        && ctx.queue_mode.is_enabled(&val_settings.modes);
                    if should_record && !self.is_recording() {
                        if val_settings.capture_mode == CaptureMode::InstantReplay {
                            let val_dir = self.game_recordings_dir("Valorant");
                            if let Some(rec) = &mut self.recorder {
                                match rec.start_replay_buffer(
                                    &val_settings,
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
                                                val_settings.storage.replay_buffer_sec,
                                                val_settings.hotkeys.bookmark_key
                                            ),
                                        );
                                        if val_settings.stealth_in_game {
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
                        let bcast_title = format!(
                            "VALORANT · {} ({}) · {}",
                            ctx.map_name,
                            ctx.queue_mode.display_name(),
                            chrono::Local::now().format("%d/%m %H:%M")
                        );
                        let val_settings = self.prepare_stream_settings(&val_settings, &bcast_title);
                        if let Some(rec) = &mut self.recorder {
                            match rec.start_recording(&val_settings, &out_path, true, None) {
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
                DetectorEvent::LiveTrackerUpdated(opt_snap) => {
                    if !self.settings.valorant_tracker_enabled {
                        self.live_tracker = None;
                        self.tracker_overlay_visible = false;
                        self.sync_tracker_overlay_now();
                        continue;
                    }
                    match opt_snap {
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
                    }
                }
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
                BackgroundResult::YouTubeOAuthFinished(Ok(res)) => {
                    self.youtube_auth_busy = false;
                    self.settings.youtube_stream.oauth_access_token = res.access_token;
                    if !res.refresh_token.is_empty() {
                        self.settings.youtube_stream.oauth_refresh_token = res.refresh_token;
                    }
                    self.settings.youtube_stream.oauth_expires_at_epoch = res.expires_at_epoch;
                    self.settings.youtube_stream.oauth_channel_title = res.channel_title.clone();
                    let _ = self.settings.save();
                    self.banner_message = Some(format!("Connected YouTube: {}", res.channel_title));
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "YouTube Connected",
                        format!("{} · Auto-Broadcast & Chapters ready", res.channel_title),
                    );
                }
                BackgroundResult::YouTubeOAuthFinished(Err(err)) => {
                    self.youtube_auth_busy = false;
                    self.banner_message = Some(format!("YouTube sign-in failed: {}", err));
                    self.show_toast(ToastKind::Warning, "YouTube Sign-In Failed", err);
                }
                BackgroundResult::YouTubeChaptersUpdated(Ok(watch_url)) => {
                    self.banner_message = Some(format!("YouTube VOD & Chapters saved: {}", watch_url));
                    self.show_toast(
                        ToastKind::RecordingSaved,
                        "YouTube Chapters Saved",
                        watch_url,
                    );
                }
                BackgroundResult::YouTubeChaptersUpdated(Err(err)) => {
                    log::warn!("YouTube chapters update failed: {}", err);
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

        // Lightweight scan for non-Valorant games (2.5s when idle, 5.0s while tracking an active game)
        let should_scan_other_games = self.active_match.is_none()
            && (!self.is_recording() || self.active_game.is_some());
        let game_scan_interval = if self.is_recording() {
            Duration::from_millis(5000)
        } else {
            Duration::from_millis(2500)
        };
        if should_scan_other_games
            && self
                .last_game_scan
                .is_none_or(|t| t.elapsed() >= game_scan_interval)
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

        // 1.0s Dota 2 Valve GSI live telemetry poll (0% CPU when not playing Dota 2)
        if self
            .active_game
            .as_ref()
            .is_some_and(|(gid, _, _)| gid == "dota2")
            && self.is_recording()
            && self
                .last_dota2_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1000))
        {
            self.last_dota2_poll = Some(Instant::now());
            self.poll_dota2_gsi_state();
        }

        // Disk Space Guard: check every 15s while recording and cleanly stop if < 2 GB free
        if self.is_recording()
            && self
                .last_disk_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(15))
        {
            self.last_disk_check = Some(Instant::now());
            if let Some(free_bytes) = free_disk_space_bytes(&self.settings.storage.recordings_dir)
                && free_bytes < 2 * 1024 * 1024 * 1024
            {
                let free_mb = free_bytes / (1024 * 1024);
                log::warn!(
                    "Disk Space Guard triggered: only {} MB free — stopping recording safely",
                    free_mb
                );
                let _ = self.stop_active_recording(None);
                self.banner_message = Some(format!(
                    "Recording stopped safely: drive has only {} MB free (< 2 GB)",
                    free_mb
                ));
                self.show_toast(
                    ToastKind::Warning,
                    "Low Disk Space",
                    format!("Stopped recording safely ({} MB free) to prevent file corruption", free_mb),
                );
            }
        }

        if self.is_recording() {
            if self
                .last_hud_update
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(1000))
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

    pub fn start_youtube_oauth_sign_in(&mut self) {
        if self.youtube_auth_busy {
            return;
        }
        let Some((client_id, client_secret)) =
            crate::youtube_live::resolve_oauth_client(&self.settings.youtube_stream)
        else {
            self.banner_message = Some(
                "No Google OAuth Client ID configured — expand Advanced below to paste your Desktop OAuth Client ID"
                    .to_string(),
            );
            return;
        };
        self.youtube_auth_busy = true;
        self.banner_message = Some("Opening Google Sign-In in your browser...".to_string());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = crate::youtube_live::sign_in_with_google(&client_id, &client_secret)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::YouTubeOAuthFinished(res));
        });
    }

    pub fn sign_out_youtube(&mut self) {
        self.settings.youtube_stream.oauth_access_token.clear();
        self.settings.youtube_stream.oauth_refresh_token.clear();
        self.settings.youtube_stream.oauth_expires_at_epoch = 0;
        self.settings.youtube_stream.oauth_channel_title.clear();
        let _ = self.settings.save();
        self.banner_message = Some("Signed out of YouTube".to_string());
    }

    /// When YouTube Live is enabled and signed in via Google OAuth, creates a dedicated
    /// YouTube Live Broadcast with `session_title`, binds a reusable RTMP stream, and
    /// returns cloned settings populated with the broadcast's ingest URL & Stream Key.
    pub(super) fn prepare_stream_settings(
        &mut self,
        base: &AppSettings,
        session_title: &str,
    ) -> AppSettings {
        self.active_youtube_broadcast = None;
        if !base.youtube_stream.enabled || !base.youtube_stream.is_oauth_connected() {
            return base.clone();
        }
        match crate::youtube_live::create_session_broadcast(
            &base.youtube_stream,
            session_title,
            "Live gaming session streamed with Upscale",
        ) {
            Ok(bcast) => {
                log::info!(
                    "YouTube Broadcast created: id={} title=\"{}\" url={}",
                    bcast.broadcast_id,
                    bcast.title,
                    bcast.watch_url
                );
                if bcast.access_token != self.settings.youtube_stream.oauth_access_token {
                    self.settings.youtube_stream.oauth_access_token = bcast.access_token.clone();
                    self.settings.youtube_stream.oauth_expires_at_epoch = bcast.expires_at_epoch;
                    let _ = self.settings.save();
                }
                let mut eff = base.clone();
                eff.youtube_stream.rtmp_url = bcast.rtmp_url.clone();
                eff.youtube_stream.stream_key = bcast.stream_key.clone();
                self.active_youtube_broadcast = Some(bcast);
                eff
            }
            Err(err) => {
                log::error!("YouTube Auto-Broadcast creation failed: {}", err);
                self.show_toast(
                    ToastKind::Warning,
                    "YouTube Broadcast Failed",
                    err.to_string(),
                );
                base.clone()
            }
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
            youtube_auth_busy: false,
            active_youtube_broadcast: None,
            last_youtube_vod: None,
            live_bitrate_mbps: None,
            live_drop_pct: 0.0,
            live_reconnecting: false,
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
            dota2_gsi_state: std::sync::Arc::new(std::sync::Mutex::new(None)),
            last_dota2_poll: None,
            dota2_last_match_id: None,
            dota2_last_kills: 0,
            dota2_last_deaths: 0,
            dota2_last_aegis: false,
            dota2_recent_kill_times: Vec::new(),
            last_disk_check: None,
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
            last_stream_health_sample: None,
            last_drop_toast_at: None,
            was_stream_reconnecting: false,
            current_obs_fps: None,
            screen_countdown_until: None,
            screen_countdown_last_digit: None,
            started_epoch_secs: 0,
            started_instant: Instant::now(),
        }
    }
}

/// Returns available free bytes on the volume containing `dir` (Windows `GetDiskFreeSpaceExW`).
#[cfg(windows)]
pub fn free_disk_space_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpdirectoryname: *const u16,
            lpfreebytesavailabletocaller: *mut u64,
            lptotalnumberofbytes: *mut u64,
            lptotalnumberoffreebytes: *mut u64,
        ) -> i32;
    }
    let check_path = if dir.exists() {
        dir
    } else {
        dir.parent().unwrap_or(dir)
    };
    let wide: Vec<u16> = check_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 { Some(free_avail) } else { None }
}

#[cfg(not(windows))]
pub fn free_disk_space_bytes(_dir: &Path) -> Option<u64> {
    None
}

/// Copies a local video file onto the Windows clipboard as `CF_HDROP` so the user can
/// press `Ctrl+V` directly into Discord, Messenger, Zalo, or Explorer.
#[cfg(windows)]
pub fn copy_file_to_clipboard(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    const CF_HDROP: u32 = 15;

    #[repr(C)]
    struct DropFiles {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }

    if !path.is_file() {
        anyhow::bail!("Video file does not exist on disk");
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .chain(std::iter::once(0)) // double-null terminator for DROPFILES
        .collect();
    let header_size = std::mem::size_of::<DropFiles>();
    let total_bytes = header_size + wide.len() * 2;

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, total_bytes)?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            anyhow::bail!("GlobalLock failed");
        }
        let header = DropFiles {
            p_files: header_size as u32,
            pt_x: 0,
            pt_y: 0,
            f_nc: 0,
            f_wide: 1,
        };
        std::ptr::copy_nonoverlapping(&header as *const DropFiles as *const u8, ptr, header_size);
        std::ptr::copy_nonoverlapping(
            wide.as_ptr() as *const u8,
            ptr.add(header_size),
            wide.len() * 2,
        );
        let _ = GlobalUnlock(hmem);

        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(hmem));
            anyhow::bail!("Could not open Windows clipboard");
        }
        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_HDROP, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if res.is_err() {
            let _ = GlobalFree(Some(hmem));
            anyhow::bail!("SetClipboardData(CF_HDROP) failed");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_file_to_clipboard(_path: &Path) -> Result<()> {
    anyhow::bail!("Clipboard file copy is only supported on Windows")
}


