use super::{BackgroundResult, Coordinator, UiCommand, format_ms};
use crate::ron_bridge::{
    self, RonBridgeStatus, clear_stale_state_file, install_or_update_bridge_blocking,
    read_live_state,
};
use crate::ui::toast_overlay::ToastKind;
use anyhow::Result;
use app_config::{CaptureMode, ClipRecord, HighlightEventRecord, HighlightKind, MatchRecord};
use chrono::Utc;
use media_manager::{
    ClipExportOptions, analyze_match_details_with_t0, build_merged_highlight_ranges,
    compile_highlight_reel_with_options, convert_to_compact_mp4, enforce_storage_quota,
};
use recorder_core::{
    RecorderEngine, RecordingSessionInfo, find_foreground_window, list_capturable_windows,
};
use riot_detector::{default_shooter_log_path, find_match_t0_from_rounds};
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl Coordinator {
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


    pub fn is_match_waiting_on_server(&self, match_db_id: i64) -> bool {
        self.server_in_progress_ids.contains(&match_db_id)
    }


    pub(super) fn start_screen_recording_now(&mut self) -> Result<bool> {
        let mon_label = self
            .settings
            .manual_capture_monitor_id
            .as_deref()
            .and_then(|id| {
                self.capabilities
                    .monitors
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| m.short_label.clone())
            })
            .unwrap_or_else(|| "Primary Screen".to_string());
        let screen_dir = self.settings.storage.recordings_dir.join("Screen");

        if !self.settings.youtube_stream.enabled
            && self.settings.capture_mode == CaptureMode::InstantReplay
        {
            let session = self
                .recorder
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("Recorder unavailable"))?
                .start_screen_replay_buffer(&self.settings, &screen_dir)?;
            self.active_match_db_id = None;
            self.recording_game_name = Some(mon_label.clone());
            self.sync_recording_hud_now();
            self.sync_discord_rpc_now();
            self.show_toast(
                ToastKind::RecordingStarted,
                format!("Replay Buffer · {}", mon_label),
                format!(
                    "{} · {}s · {} to save",
                    crate::theme::friendly_encoder_name(&session.encoder_id),
                    self.settings.storage.replay_buffer_sec,
                    self.settings.hotkeys.bookmark_key
                ),
            );
            return Ok(true);
        }

        let stamp = Utc::now().format("%Y%m%d_%H%M%S");
        let file_name = format!("screen_{}.mkv", stamp);
        let out_path = screen_dir.join(file_name);
        let bcast_title = format!(
            "Desktop Screen · {}",
            chrono::Local::now().format("%d/%m %H:%M")
        );
        let base = self.settings.clone();
        let eff_settings = self.prepare_stream_settings(&base, &bcast_title);
        let session = self
            .recorder
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Recorder unavailable"))?
            .start_screen_recording(&eff_settings, &out_path)?;
        let db_id = self.db.insert_match(&MatchRecord {
            id: 0,
            match_id: format!("screen-{}", stamp),
            game_id: "screen".to_string(),
            game_name: "Screen".to_string(),
            map_name: mon_label.clone(),
            game_mode: "Screen".to_string(),
            agent_name: "Desktop".to_string(),
            score_display: String::new(),
            won: None,
            kills: 0,
            deaths: 0,
            assists: 0,
            video_path: out_path.to_string_lossy().to_string(),
            started_at_ms: session.started_at_epoch_ms,
            duration_ms: 0,
            file_size_bytes: 0,
            starred: false,
            is_manual: true,
        })?;
        self.active_match_db_id = Some(db_id);
        self.recording_game_name = Some(mon_label.clone());
        self.refresh_library();
        self.sync_discord_rpc_now();
        self.show_toast(
            ToastKind::RecordingStarted,
            if session.is_livestream {
                "YouTube Live Started"
            } else {
                "Recording Screen"
            },
            format!(
                "Capturing {} · {}",
                mon_label, self.settings.hotkeys.manual_toggle_key
            ),
        );
        Ok(true)
    }

    pub fn toggle_manual_recording(&mut self) -> Result<bool> {
        if self.recorder.is_none() {
            return Ok(false);
        }
        if self.screen_countdown_until.is_some() {
            self.cancel_screen_countdown();
            return Ok(false);
        }
        if self.is_recording() {
            self.stop_active_recording(None)?;
            self.recording_game_name = None;
            Ok(false)
        } else if self.settings.manual_capture_screen {
            if self.settings.screen_record_countdown {
                self.screen_countdown_until = Some(Instant::now() + Duration::from_secs(3));
                self.screen_countdown_last_digit = Some(3);
                if let Some(toast) = &self.toast {
                    toast.set_countdown(Some(3), self.settings.toast_sound);
                }
                return Ok(false);
            }
            self.start_screen_recording_now()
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
            let bcast_title = format!(
                "{} · {}",
                game_name,
                chrono::Local::now().format("%d/%m %H:%M")
            );
            let base = self.settings.clone();
            let eff_settings = self.prepare_stream_settings(&base, &bcast_title);
            let session = self
                .recorder
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("Recorder unavailable"))?
                .start_recording(
                    &eff_settings,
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
        if let Ok(new_id) = self.db.add_highlight(&ev) {
            let mut stored = ev;
            stored.id = new_id;
            self.highlights_cache.entry(match_db_id).or_default().push(stored);
            self.banner_message = Some(format!("Bookmark added at {}", format_ms(offset)));
            self.show_toast(
                ToastKind::Bookmark,
                "Bookmark Pinned",
                format!("Marked highlight at {}", format_ms(offset)),
            );
        }
    }

    pub fn rename_highlight(&mut self, match_db_id: i64, highlight_id: i64, new_title: String) {
        let trimmed = new_title.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self.db.update_highlight_title(highlight_id, &trimmed).is_ok()
            && let Some(list) = self.highlights_cache.get_mut(&match_db_id)
            && let Some(ev) = list.iter_mut().find(|e| e.id == highlight_id)
        {
            ev.title = trimmed;
        }
    }

    pub(super) fn pin_live_highlight(&mut self, kind: HighlightKind, title: &str, detail: &str) {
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


    pub(super) fn poll_dota2_gsi_state(&mut self) {
        let state = match self.dota2_gsi_state.lock() {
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
        if self.dota2_last_match_id != Some(db_id) {
            self.dota2_last_match_id = Some(db_id);
            self.dota2_last_kills = st.kills;
            self.dota2_last_deaths = st.deaths;
            self.dota2_last_aegis = st.has_aegis;
            self.dota2_recent_kill_times.clear();
        }

        if let Some(mut m) = self.matches.iter().find(|m| m.id == db_id).cloned() {
            let score = format!("{}-{}", st.radiant_score, st.dire_score);
            let mut changed = false;
            if !st.hero_name.is_empty() && m.agent_name != st.hero_name {
                m.agent_name = st.hero_name.clone();
                changed = true;
            }
            if m.map_name == "Dota 2" && !st.hero_name.is_empty() {
                m.map_name = format!("Dota 2 · {}", st.hero_name);
                changed = true;
            }
            if m.score_display != score && (st.radiant_score > 0 || st.dire_score > 0) {
                m.score_display = score;
                changed = true;
            }
            if m.kills != st.kills || m.deaths != st.deaths || m.assists != st.assists {
                m.kills = st.kills;
                m.deaths = st.deaths;
                m.assists = st.assists;
                changed = true;
            }
            if (st.win_team == "radiant" || st.win_team == "dire")
                && !st.player_team.is_empty()
                && m.won.is_none()
            {
                m.won = Some(st.win_team == st.player_team);
                changed = true;
            }
            if changed {
                let _ = self.db.update_match_summary(&m);
                if let Some(slot) = self.matches.iter_mut().find(|x| x.id == db_id) {
                    *slot = m;
                }
            }
        }

        if st.kills > self.dota2_last_kills {
            let now = Instant::now();
            self.dota2_recent_kill_times
                .retain(|t| now.duration_since(*t) <= Duration::from_secs(18));
            let delta = (st.kills - self.dota2_last_kills).min(5);
            for _ in 0..delta {
                self.dota2_recent_kill_times.push(now);
            }
            self.dota2_last_kills = st.kills;
            let streak = self.dota2_recent_kill_times.len();
            let (kind, title) = match streak {
                5.. => (HighlightKind::Ace, "Rampage!"),
                4 => (HighlightKind::MultiKill4, "Ultra Kill"),
                3 => (HighlightKind::MultiKill3, "Triple Kill"),
                2 => (HighlightKind::MultiKill2, "Double Kill"),
                _ => (HighlightKind::Kill, "Kill"),
            };
            let detail = if st.hero_name.is_empty() {
                format!("Dota 2 · {}", title)
            } else {
                format!("{} · {}", st.hero_name, title)
            };
            self.pin_live_highlight(kind, title, &detail);
        }

        if st.has_aegis && !self.dota2_last_aegis {
            let detail = if st.hero_name.is_empty() {
                "Roshan defeated · Aegis of the Immortal".to_string()
            } else {
                format!("{} · Aegis of the Immortal", st.hero_name)
            };
            self.pin_live_highlight(HighlightKind::Clutch, "Aegis Secured", &detail);
        }
        self.dota2_last_aegis = st.has_aegis;

        if st.deaths > self.dota2_last_deaths {
            self.dota2_last_deaths = st.deaths;
            self.dota2_recent_kill_times.clear();
            self.pin_live_highlight(HighlightKind::Death, "Death", "Dota 2 · Hero slain");
        }
    }

    pub(super) fn poll_cs2_gsi_state(&mut self) {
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

    pub(super) fn poll_ron_mission_state(&mut self, cmd: &mut UiCommand) {
        let Some(state) = read_live_state() else {
            return;
        };
        self.ron_live_state = Some(state.clone());

        let ron_auto_enabled = self.settings.is_auto_record_enabled_for("ready_or_not")
            && self.settings.effective_for_game("ready_or_not").capture_mode != CaptureMode::Manual;

        let in_live_mission = state.phase == "mission" && !state.mission_ended;

        if in_live_mission {
            let was_ending = self.ron_mission_end_since.take().is_some();

            if ron_auto_enabled && !self.ron_recording_mission && !self.is_recording() {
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
                    let bcast_title = format!(
                        "Ready or Not · {} · {}",
                        map_label,
                        chrono::Local::now().format("%d/%m %H:%M")
                    );
                    let ron_settings = self.prepare_stream_settings(&ron_settings, &bcast_title);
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
                // Detect mission retry / restart so continuous YouTube Live sessions keep
                // tracking fresh kills/evidence/objectives and mark a "Retry" chapter.
                let counters_reset = state.suspects_neutralized < self.ron_last_neutralized
                    || state.suspects_arrested < self.ron_last_arrested
                    || state.evidence_collected < self.ron_last_evidence
                    || state.objectives_completed < self.ron_last_objectives;
                if was_ending || counters_reset {
                    self.ron_last_neutralized = state.suspects_neutralized;
                    self.ron_last_arrested = state.suspects_arrested;
                    self.ron_last_evidence = state.evidence_collected;
                    self.ron_last_objectives = state.objectives_completed;
                    self.ron_last_dead = state.player_dead;
                    let retry_map = if state.map_name.is_empty() {
                        "Ready or Not"
                    } else {
                        state.map_name.as_str()
                    };
                    self.pin_live_highlight(
                        HighlightKind::Bookmark,
                        "Retry",
                        &format!("{} · Mission restarted", retry_map),
                    );
                }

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
            // For YouTube RTMP livestreams, keep pushing for 12s after mission end/exit so
            // YouTube's ingest buffer receives the full ending before stopping RTMP.
            let is_live = self.active_session().is_some_and(|s| s.is_livestream);
            let should_stop = if is_live {
                let since = self.ron_mission_end_since.get_or_insert_with(Instant::now);
                since.elapsed() >= Duration::from_secs(12)
            } else if state.phase != "mission" {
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

    pub(super) fn poll_other_games(&mut self, cmd: &mut UiCommand) {
        let windows = list_capturable_windows();
        let found = self
            .settings
            .game_profiles
            .iter()
            .filter(|prof| prof.id != "valorant")
            .find_map(|prof| {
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

            let eff_settings = self.settings.effective_for_game(&profile.id);
            let should_auto = !handled_by_ron_bridge
                && self.settings.is_auto_record_enabled_for(&profile.id)
                && eff_settings.capture_mode != CaptureMode::Manual;

            if should_auto && !self.is_recording() && is_new_game {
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
                    let bcast_title = format!(
                        "{} · {}",
                        profile.name,
                        chrono::Local::now().format("%d/%m %H:%M")
                    );
                    let eff_settings = self.prepare_stream_settings(&eff_settings, &bcast_title);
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

    pub(super) fn stop_active_recording(&mut self, _match_id: Option<&str>) -> Result<()> {
        self.recording_game_name = None;
        self.ron_recording_mission = false;
        self.ron_mission_end_since = None;
        let stopped = if let Some(rec) = &mut self.recorder {
            rec.stop_recording()?
        } else {
            None
        };
        self.live_bitrate_mbps = None;
        self.live_drop_pct = 0.0;
        self.live_reconnecting = false;
        self.last_stream_health_sample = None;
        self.was_stream_reconnecting = false;

        let mut toast_summary: Option<(i64, String, bool, i64, PathBuf)> = None;
        let mut livestream_summary: Option<(String, i64)> = None;
        if let (Some(session), Some(db_id)) = (stopped, self.active_match_db_id.take()) {
            let duration_ms = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
            if session.is_livestream {
                let label = self
                    .db
                    .list_matches()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|m| m.id == db_id)
                    .map(|m| if m.map_name.is_empty() { m.game_name } else { m.map_name })
                    .unwrap_or_else(|| "YouTube Live".to_string());
                let chapter_events: Vec<(i64, String)> = self
                    .db
                    .list_highlights(db_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|h| (h.video_offset_ms, h.title))
                    .collect();
                let _ = self.db.delete_match(db_id);

                if let Some(bcast) = self.active_youtube_broadcast.take() {
                    let vod_url = format!("https://youtu.be/{}", bcast.broadcast_id);
                    self.last_youtube_vod = Some((bcast.title.clone(), vod_url.clone()));
                    self.settings.youtube_stream.recent_vods.insert(
                        0,
                        app_config::YouTubeVodEntry {
                            title: bcast.title.clone(),
                            url: vod_url,
                            created_at_ms: Utc::now().timestamp_millis(),
                            duration_ms,
                        },
                    );
                    self.settings.youtube_stream.recent_vods.truncate(25);
                    let _ = self.settings.save();
                    let yt_cfg = self.settings.youtube_stream.clone();
                    let tx = self.bg_tx.clone();
                    std::thread::spawn(move || {
                        let res = crate::youtube_live::finish_broadcast_with_chapters(
                            &yt_cfg,
                            &bcast.broadcast_id,
                            &bcast.title,
                            &chapter_events,
                        )
                        .map_err(|e| e.to_string());
                        let _ = tx.send(BackgroundResult::YouTubeChaptersUpdated(res));
                    });
                }
                livestream_summary = Some((label, duration_ms));
            } else if let Some(mut m) = self
                .db
                .list_matches()
                .unwrap_or_default()
                .into_iter()
                .find(|m| m.id == db_id)
            {
                m.duration_ms = duration_ms;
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
        }

        let mut auto_sync_id: Option<i64> = None;
        let mut manual_convert_target: Option<(i64, PathBuf)> = None;
        if let Some((label, duration_ms)) = livestream_summary {
            let subtitle = format!("{} · {} · 0 MB on disk", label, format_ms(duration_ms));
            self.banner_message = Some(format!("YouTube Live ended: {}", subtitle));
            self.show_toast(ToastKind::RecordingSaved, "YouTube Live Ended", subtitle);
        } else if let Some((db_id, map_name, is_manual, duration_ms, out_path)) = toast_summary {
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

    pub(super) fn apply_match_details(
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

    pub(super) fn apply_match_details_by_db_id(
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

}
