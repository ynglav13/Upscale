use super::{BackgroundResult, Coordinator, format_ms};
use crate::discord_rpc::{RpcActivity, RpcButton};
use crate::ui::toast_overlay::ToastKind;
use crate::ui::tracker_overlay::TrackerOverlayState;
use crate::updater::{
    UpdateState, apply_prepared_update_and_relaunch, check_for_updates_blocking,
    download_and_prepare_update_blocking,
};
use chrono::Utc;
use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use riot_detector::{LiveTrackerSnapshot, SessionLoopState};
use std::time::Instant;

impl Coordinator {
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


    pub fn sync_recording_hud_now(&mut self) {
        let mut drop_toast: Option<(f64, f64)> = None;
        let mut reconn_toast: Option<bool> = None;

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

                if health.is_livestream {
                    self.live_reconnecting = health.is_reconnecting;
                    if health.is_reconnecting && !self.was_stream_reconnecting {
                        self.was_stream_reconnecting = true;
                        reconn_toast = Some(true);
                    } else if !health.is_reconnecting && self.was_stream_reconnecting && health.is_active {
                        self.was_stream_reconnecting = false;
                        reconn_toast = Some(false);
                    }

                    if let Some((prev_t, prev_b, prev_f, prev_d)) = self.last_stream_health_sample {
                        let dt = now.duration_since(prev_t).as_secs_f64();
                        if dt >= 1.8 {
                            let db = health.total_bytes.saturating_sub(prev_b);
                            let mbps = ((db as f64) * 8.0) / (dt * 1_000_000.0);
                            self.live_bitrate_mbps = Some(mbps);

                            let df = health.total_frames.saturating_sub(prev_f);
                            let dd = health.dropped_frames.saturating_sub(prev_d);
                            let drop_pct = if df > 0 {
                                ((dd as f64) / (df as f64) * 100.0).min(100.0)
                            } else {
                                0.0
                            };
                            self.live_drop_pct = drop_pct;
                            self.last_stream_health_sample = Some((
                                now,
                                health.total_bytes,
                                health.total_frames,
                                health.dropped_frames,
                            ));

                            let cooldown_ok = self
                                .last_drop_toast_at
                                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(20));
                            if drop_pct >= 5.0 && dd >= 15 && cooldown_ok {
                                self.last_drop_toast_at = Some(now);
                                drop_toast = Some((drop_pct, mbps));
                            }
                        }
                    } else {
                        self.last_stream_health_sample = Some((
                            now,
                            health.total_bytes,
                            health.total_frames,
                            health.dropped_frames,
                        ));
                    }
                }
            }
        } else {
            self.last_health_sample = None;
            self.last_stream_health_sample = None;
            self.current_obs_fps = None;
            self.live_bitrate_mbps = None;
            self.live_drop_pct = 0.0;
            self.live_reconnecting = false;
            self.was_stream_reconnecting = false;
        }

        if let Some(disconnected) = reconn_toast {
            if disconnected {
                self.banner_message = Some("Stream disconnected — reconnecting to YouTube...".to_string());
                self.show_toast(
                    ToastKind::Warning,
                    "Stream Disconnected",
                    "Connection lost — reconnecting to YouTube...",
                );
            } else {
                self.banner_message = Some("Stream reconnected to YouTube".to_string());
                self.show_toast(
                    ToastKind::RecordingStarted,
                    "Stream Reconnected",
                    "Back live on YouTube",
                );
            }
        }
        if let Some((drop_pct, mbps)) = drop_toast {
            let msg = format!("{:.0}% dropped ({:.1} Mbps) — network congestion", drop_pct, mbps);
            self.banner_message = Some(format!("Dropped frames: {}", msg));
            self.show_toast(ToastKind::Warning, "Dropped Frames", msg);
        }

        let Some(toast) = &self.toast else {
            return;
        };

        if self.settings.show_recording_hud
            && let Some(session) = self.active_session()
            && self.is_recording()
        {
            let elapsed_ms = (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
            let pulse_on = ((elapsed_ms / 500) % 2) == 0;
            let text = if session.is_livestream {
                if self.live_reconnecting {
                    format!("LIVE RECONN · {}", format_ms(elapsed_ms))
                } else if let Some(mbps) = self.live_bitrate_mbps {
                    if self.live_drop_pct >= 5.0 {
                        format!("LIVE {} · {:.0}% drop!", format_ms(elapsed_ms), self.live_drop_pct)
                    } else {
                        format!("LIVE {} · {:.1}M", format_ms(elapsed_ms), mbps)
                    }
                } else {
                    format!("LIVE {}", format_ms(elapsed_ms))
                }
            } else {
                let prefix = if self.is_replay_active() { "BUF" } else { "REC" };
                if let Some(fps) = self.current_obs_fps {
                    let target = self.settings.video.fps as f64;
                    if fps > 1.0 && fps < target * 0.85 {
                        format!("{} {} · {:.0}fps!", prefix, format_ms(elapsed_ms), fps)
                    } else {
                        format!("{} {} · {:.0}fps", prefix, format_ms(elapsed_ms), fps)
                    }
                } else {
                    format!("{} {}", prefix, format_ms(elapsed_ms))
                }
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
                    format!("{} Valorant · {}", prefix, m.map_name)
                };
                let s = if m.agent_name.is_empty() || m.agent_name == "Unknown" {
                    format!("{} · {}", m.queue_mode.display_name(), spec_state)
                } else {
                    format!("{} · {}", m.queue_mode.display_name(), m.agent_name)
                };
                (d, s, Some(start))
            } else if self
                .active_game
                .as_ref()
                .is_some_and(|(gid, _, _)| gid == "ready_or_not")
                || self.ron_recording_mission
            {
                let d = format!("{} · Ready or Not", prefix);
                let s = if let Some(ref ron) = self.ron_live_state {
                    if ron.phase == "mission" && !ron.map_name.is_empty() {
                        format!("Mission · {}", ron.map_name)
                    } else if ron.phase == "lobby" {
                        "Police Station (HQ)".to_string()
                    } else {
                        spec_state
                    }
                } else {
                    spec_state
                };
                (d, s, Some(start))
            } else if let Some(game_name) = self.recording_game_name.as_ref() {
                (format!("{} · {}", prefix, game_name), spec_state, Some(start))
            } else if let Some((_, game_name, _)) = self.active_game.as_ref() {
                (format!("{} · {}", prefix, game_name), spec_state, Some(start))
            } else {
                (format!("{} · Screen", prefix), spec_state, Some(start))
            }
        } else if let Some((gid, game_name, _)) = self.active_game.as_ref() {
            if gid == "ready_or_not" {
                let s = if let Some(ref ron) = self.ron_live_state {
                    if ron.phase == "mission" && !ron.map_name.is_empty() {
                        format!("Mission · {}", ron.map_name)
                    } else if ron.phase == "lobby" {
                        "Police Station (HQ)".to_string()
                    } else {
                        spec_state
                    }
                } else {
                    spec_state
                };
                (
                    "Playing Ready or Not".to_string(),
                    s,
                    Some(self.started_epoch_secs),
                )
            } else {
                (
                    format!("Playing {}", game_name),
                    spec_state,
                    Some(self.started_epoch_secs),
                )
            }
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
            snapshot: if self.settings.valorant_tracker_enabled {
                self.active_tracker_snapshot()
            } else {
                None
            },
            enabled: self.settings.valorant_tracker_enabled && self.settings.tracker_overlay_enabled,
            pinned_full: self.settings.valorant_tracker_enabled && self.tracker_overlay_visible,
            hold_tab_enabled: self.settings.valorant_tracker_enabled && self.settings.tracker_hold_tab,
            hotkey_label: self.settings.hotkeys.toggle_tracker_key.clone(),
        });
    }

    pub fn toggle_tracker_overlay(&mut self) {
        if !self.settings.valorant_tracker_enabled {
            return;
        }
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

}

fn parse_hotkey_or(spec: &str, fallback_mods: Option<Modifiers>, fallback: Code) -> HotKey {
    spec.trim()
        .parse::<HotKey>()
        .unwrap_or_else(|_| HotKey::new(fallback_mods, fallback))
}
