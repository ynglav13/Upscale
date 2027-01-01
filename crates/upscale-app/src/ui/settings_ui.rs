use crate::coordinator::{Coordinator, open_in_explorer, pick_folder_dialog};
use crate::i18n::tr;
use crate::mic_test::MicTester;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, BG_CARD, BG_HOVER, BG_PAGE, BG_RAISED, BG_SIDEBAR,
    HAIRLINE, PIN_GOLD, RADIUS_CARD, RADIUS_CONTROL, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY, font_semibold,
};
use crate::ui::game_emblems::{detected_installed_games, paint_game_emblem, try_cache_exe_icon};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    icon_square_button, keycap, primary_button, secondary_button, setting_row, setting_toggle_row,
    toggle_switch,
};
use app_config::{
    AppLanguage, AudioCaptureMode, AudioSettings, CaptureMode, GameProfile, MicFilterMode,
    QualityPreset, RateControlMode, ResolutionOption, VideoCodec, VideoSettings,
};
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};
use recorder_core::{SystemCapabilities, list_capturable_windows};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    AutoCapture,
    Games,
    VideoQuality,
    Audio,
    YouTubeLive,
    StorageAndKeys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSubTab {
    Capture,
    Video,
    Audio,
}

pub struct SettingsUiState {
    pub tab: SettingsTab,
    pub show_advanced_encoder: bool,
    pub custom_game_name: String,
    pub custom_game_exe: String,
    pub scanned_windows: Vec<(String, String)>,
    pub expanded_game_id: Option<String>,
    pub profile_sub_tab: ProfileSubTab,
    pub mic_tester: MicTester,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            tab: SettingsTab::AutoCapture,
            show_advanced_encoder: false,
            custom_game_name: String::new(),
            custom_game_exe: String::new(),
            scanned_windows: Vec::new(),
            expanded_game_id: None,
            profile_sub_tab: ProfileSubTab::Video,
            mic_tester: MicTester::new(),
        }
    }
}

pub fn draw_settings_panel(
    ui: &mut Ui,
    coord: &mut Coordinator,
    state: &mut SettingsUiState,
) {
    let mut changed = false;
    let mut hotkeys_changed = false;

    // Stop live mic loopback automatically if user navigates away from Audio settings
    let on_audio_view = state.tab == SettingsTab::Audio
        || (state.tab == SettingsTab::Games
            && state.expanded_game_id.is_some()
            && state.profile_sub_tab == ProfileSubTab::Audio);
    if !on_audio_view && state.mic_tester.is_running() {
        state.mic_tester.stop();
    }

    egui::Panel::left("settings_nav_rail")
        .exact_size(216.0)
        .resizable(false)
        .frame(
            egui::Frame::NONE
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0, HAIRLINE))
                .inner_margin(16.0),
        )
        .show(ui, |ui| {
            let lang = coord.settings.language;
            ui.label(
                RichText::new(tr(lang, "Settings", "Cài đặt"))
                    .font(font_semibold(16.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(12.0);

            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::AutoCapture,
                Icon::Crosshair,
                tr(lang, "Auto Capture", "Tự động quay"),
            );
            ui.add_space(4.0);
            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::Games,
                Icon::Library,
                tr(lang, "Games", "Danh sách game"),
            );
            ui.add_space(4.0);
            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::VideoQuality,
                Icon::Monitor,
                "Video & NVENC",
            );
            ui.add_space(4.0);
            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::Audio,
                Icon::Mic,
                tr(lang, "Audio Tracks", "Âm thanh & Mic"),
            );
            ui.add_space(4.0);
            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::YouTubeLive,
                Icon::Radar,
                "YouTube Live",
            );
            ui.add_space(4.0);
            settings_nav_item(
                ui,
                &mut state.tab,
                SettingsTab::StorageAndKeys,
                Icon::HardDrive,
                tr(lang, "Storage & Hotkeys", "Lưu trữ & Phím tắt"),
            );
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_PAGE).inner_margin(24.0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(720.0);
                    match state.tab {
                        SettingsTab::AutoCapture => {
                            draw_auto_capture_tab(ui, coord, &mut changed);
                        }
                        SettingsTab::Games => {
                            draw_games_tab(ui, coord, state, &mut changed);
                        }
                        SettingsTab::VideoQuality => {
                            draw_video_quality_tab(ui, coord, state, &mut changed);
                        }
                        SettingsTab::Audio => {
                            draw_audio_tab(ui, coord, &state.mic_tester, &mut changed);
                        }
                        SettingsTab::YouTubeLive => {
                            draw_youtube_live_tab(ui, coord, &mut changed);
                        }
                        SettingsTab::StorageAndKeys => {
                            draw_storage_and_keys_tab(
                                ui,
                                coord,
                                &mut changed,
                                &mut hotkeys_changed,
                            );
                        }
                    }
                });
        });

    if hotkeys_changed {
        coord.reload_hotkeys();
    }
    if changed {
        let _ = coord.settings.save();
    }
}

fn draw_auto_capture_tab(ui: &mut Ui, coord: &mut Coordinator, changed: &mut bool) {
    page_heading(
        ui,
        "Auto Capture",
        "Choose how Upscale records your matches and manual screen sessions",
    );

    draw_capture_mode_section(ui, &mut coord.settings.capture_mode, &mut coord.settings.storage.replay_buffer_sec, changed);

    section_card(ui, "Recording Behavior", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Manual Mode: Record Full Screen",
            "When clicking Record or pressing F10, capture your entire desktop display instead of the active game window",
            &mut coord.settings.manual_capture_screen,
        );
        divider(ui);
        let mon_probed_id = egui::Id::unique("settings_monitors_probed_once");
        let probed = ui.ctx().data(|d| d.get_temp::<bool>(mon_probed_id)).unwrap_or(false);
        if !probed && coord.capabilities.monitors.is_empty() {
            coord.capabilities.monitors = recorder_core::list_monitors();
            ui.ctx().data_mut(|d| d.insert_temp(mon_probed_id, true));
        }
        setting_row(
            ui,
            "Screen Capture Display",
            "Choose which monitor to capture when recording or streaming Full Screen",
            |ui| {
                if secondary_button(ui, None, "Refresh")
                    .on_hover_text("Re-scan connected displays")
                    .clicked()
                {
                    coord.capabilities.monitors = recorder_core::list_monitors();
                }
                ui.add_space(6.0);
                let current_label = coord
                    .settings
                    .manual_capture_monitor_id
                    .as_deref()
                    .and_then(|id| {
                        coord
                            .capabilities
                            .monitors
                            .iter()
                            .find(|m| m.id == id)
                            .map(|m| m.label.clone())
                    })
                    .unwrap_or_else(|| "Primary Display (Auto)".to_string());
                egui::ComboBox::from_id_salt("screen_monitor_combo")
                    .width(240.0)
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                coord.settings.manual_capture_monitor_id.is_none(),
                                "Primary Display (Auto)",
                            )
                            .clicked()
                        {
                            coord.settings.manual_capture_monitor_id = None;
                            *changed = true;
                        }
                        for mon in &coord.capabilities.monitors {
                            let is_sel = coord.settings.manual_capture_monitor_id.as_deref()
                                == Some(mon.id.as_str());
                            if ui.selectable_label(is_sel, &mon.label).clicked() {
                                coord.settings.manual_capture_monitor_id = Some(mon.id.clone());
                                *changed = true;
                            }
                        }
                    });
            },
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "In-Game Stealth Mode",
            "Hide window and unload the video player from RAM and VRAM during live matches",
            &mut coord.settings.stealth_in_game,
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "In-Game Recording HUD (MM:SS)",
            "Shows a compact click-through REC timer pill in the top-left corner while recording",
            &mut coord.settings.show_recording_hud,
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Toast Notification Sounds",
            "Plays a subtle audio chime when recording starts, stops, or pins a bookmark",
            &mut coord.settings.toast_sound,
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Minimize to System Tray",
            "Closing the window keeps Upscale running quietly in the Windows tray",
            &mut coord.settings.minimize_to_tray_on_close,
        );
    });

    let lang = coord.settings.language;
    section_card(ui, tr(lang, "System & Diagnostics", "Hệ thống & Chẩn đoán"), |ui| {
        setting_row(
            ui,
            tr(lang, "Language", "Ngôn ngữ"),
            tr(
                lang,
                "Switch display language across Upscale",
                "Chuyển đổi ngôn ngữ hiển thị toàn bộ ứng dụng",
            ),
            |ui| {
                for l in [AppLanguage::En, AppLanguage::Vi] {
                    if ui
                        .selectable_value(&mut coord.settings.language, l, l.label())
                        .changed()
                    {
                        *changed = true;
                    }
                }
            },
        );
        divider(ui);
        let startup_cache_id = egui::Id::unique("settings_win_startup_cached");
        let mut startup_on = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(startup_cache_id))
            .unwrap_or_else(|| {
                let v = crate::is_windows_startup_enabled();
                ui.ctx().data_mut(|d| d.insert_temp(startup_cache_id, v));
                v
            });
        if setting_toggle_row(
            ui,
            "Start with Windows (Minimized to Tray)",
            "Launch Upscale quietly in the system tray when Windows starts",
            &mut startup_on,
        ) {
            match crate::set_windows_startup(startup_on) {
                Ok(()) => {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(startup_cache_id, startup_on));
                }
                Err(err) => {
                    coord.banner_message = Some(format!("Startup setting failed: {}", err));
                }
            }
        }
        divider(ui);
        let update_status = match &coord.update_state {
            crate::updater::UpdateState::Checking => "Checking for updates…".to_string(),
            crate::updater::UpdateState::Available(m) => {
                format!("v{} available", m.version)
            }
            crate::updater::UpdateState::Downloading => "Downloading update…".to_string(),
            crate::updater::UpdateState::Error(e) => format!("Update check failed: {}", e),
            _ => format!("Up to date · v{}", crate::updater::APP_VERSION),
        };
        setting_row(ui, "App Updates", &update_status, |ui| {
            let busy = matches!(
                coord.update_state,
                crate::updater::UpdateState::Checking | crate::updater::UpdateState::Downloading
            );
            ui.add_enabled_ui(!busy, |ui| {
                if secondary_button(ui, None, "Check for Updates").clicked() {
                    coord.check_for_updates_async();
                }
            });
        });
        divider(ui);
        setting_row(
            ui,
            "Logs & Quick Setup",
            "Open the runtime logs folder (upscale.log / upscale.prev.log) or re-run initial Quick Setup",
            |ui| {
                if secondary_button(ui, None, "Re-open Quick Setup").clicked() {
                    coord.settings.onboarding_completed = false;
                    let _ = coord.settings.save();
                }
                ui.add_space(6.0);
                if secondary_button(ui, None, "Open Logs Folder").clicked() {
                    let dir = app_config::app_data_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(windows)]
                    {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                }
            },
        );
    });
}

fn draw_youtube_live_tab(ui: &mut Ui, coord: &mut Coordinator, changed: &mut bool) {
    page_heading(
        ui,
        "YouTube Live",
        "Stream matches straight to YouTube (0 GB local disk) with auto-created broadcasts, chapters, and live health alerts",
    );

    let stacked_row = |ui: &mut Ui, title: &str, desc: &str, body: &mut dyn FnMut(&mut Ui)| {
        ui.label(
            RichText::new(title)
                .font(font_semibold(13.5))
                .color(TEXT_PRIMARY),
        );
        if !desc.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(desc).size(12.0).color(TEXT_MUTED));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            body(ui);
        });
    };

    section_card(ui, "Broadcast & Account", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Stream Live to YouTube (0 GB Disk)",
            "Push matches and captures straight to YouTube RTMP instead of saving local MP4 files",
            &mut coord.settings.youtube_stream.enabled,
        );
        divider(ui);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("YouTube Account")
                        .font(font_semibold(13.5))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new("Auto-creates a titled broadcast per match/map and writes highlight timestamps as YouTube Chapters")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if coord.settings.youtube_stream.is_oauth_connected() {
                    if secondary_button(ui, None, "Sign Out").clicked() {
                        coord.sign_out_youtube();
                    }
                    ui.add_space(10.0);
                    let ch = if coord.settings.youtube_stream.oauth_channel_title.is_empty() {
                        "Connected"
                    } else {
                        coord.settings.youtube_stream.oauth_channel_title.as_str()
                    };
                    ui.label(
                        RichText::new(format!("●  {}", ch))
                            .font(font_semibold(12.5))
                            .color(SEMANTIC_POS),
                    );
                } else if coord.youtube_auth_busy {
                    ui.label(
                        RichText::new("Waiting for browser...")
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add(egui::Spinner::new().size(14.0).color(ACCENT_CRIMSON));
                } else if primary_button(ui, None, "Sign in with Google").clicked() {
                    coord.start_youtube_oauth_sign_in();
                }
            });
        });

        if coord.settings.youtube_stream.is_oauth_connected() {
            divider(ui);
            stacked_row(
                ui,
                "Broadcast Privacy",
                "Default visibility for each auto-created YouTube Live session",
                &mut |ui| {
                    for p in [
                        app_config::YouTubePrivacy::Unlisted,
                        app_config::YouTubePrivacy::Private,
                        app_config::YouTubePrivacy::Public,
                    ] {
                        if ui
                            .selectable_value(
                                &mut coord.settings.youtube_stream.privacy,
                                p,
                                p.label(),
                            )
                            .changed()
                        {
                            *changed = true;
                        }
                    }
                },
            );
        }
    });

    section_card(ui, "Stream Encoder", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Match Recording Settings",
            "Mirror Resolution, FPS, Codec, and NVENC preset from Video & NVENC — turn off to configure separately",
            &mut coord.settings.youtube_stream.sync_encoder_with_recording,
        );

        if !coord.settings.youtube_stream.sync_encoder_with_recording {
            divider(ui);
            stacked_row(
                ui,
                "Stream Resolution",
                "Output canvas resolution sent to YouTube",
                &mut |ui| {
                    for (res, label) in [
                        (ResolutionOption::Native, "Native"),
                        (ResolutionOption::P1440, "1440p"),
                        (ResolutionOption::P1080, "1080p"),
                        (ResolutionOption::P720, "720p"),
                    ] {
                        if ui
                            .selectable_value(
                                &mut coord.settings.youtube_stream.stream_resolution,
                                res,
                                label,
                            )
                            .changed()
                        {
                            *changed = true;
                        }
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "Stream Frame Rate",
                "Higher FPS requires more upload bandwidth",
                &mut |ui| {
                    for fps in [60u32, 30] {
                        if ui
                            .selectable_value(
                                &mut coord.settings.youtube_stream.stream_fps,
                                fps,
                                format!("{} FPS", fps),
                            )
                            .changed()
                        {
                            *changed = true;
                        }
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "Stream Video Codec",
                "H.264 works everywhere · HEVC and AV1 use YouTube Enhanced RTMP",
                &mut |ui| {
                    for (codec, label) in [
                        (VideoCodec::NvencH264, "NVENC H.264"),
                        (VideoCodec::NvencHevc, "NVENC HEVC"),
                        (VideoCodec::NvencAv1, "NVENC AV1"),
                        (VideoCodec::X264, "x264"),
                    ] {
                        if ui
                            .selectable_value(
                                &mut coord.settings.youtube_stream.stream_codec,
                                codec,
                                label,
                            )
                            .changed()
                        {
                            *changed = true;
                        }
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "NVENC Preset",
                "p3 (fastest) to p6 (higher quality)",
                &mut |ui| {
                    for p in ["p3", "p4", "p5", "p6"] {
                        if ui
                            .selectable_value(
                                &mut coord.settings.youtube_stream.stream_nvenc_preset,
                                p.to_string(),
                                p,
                            )
                            .changed()
                        {
                            *changed = true;
                        }
                    }
                },
            );
        }

        divider(ui);
        stacked_row(
            ui,
            "Stream Bitrate (CBR)",
            "Recommended: 6 Mbps for 1080p60 · 9–12 Mbps for 1440p60",
            &mut |ui| {
                for (kbps, label) in [
                    (4500u32, "4.5 Mbps"),
                    (6000, "6 Mbps"),
                    (9000, "9 Mbps"),
                    (12000, "12 Mbps"),
                    (18000, "18 Mbps"),
                ] {
                    if ui
                        .selectable_value(
                            &mut coord.settings.youtube_stream.bitrate_kbps,
                            kbps,
                            label,
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                }
            },
        );
    });

    section_card(ui, "Manual RTMP & Advanced OAuth", |ui| {
        egui::CollapsingHeader::new(
            RichText::new("Manual Stream Key & Custom OAuth Client")
                .font(font_semibold(12.5))
                .color(TEXT_SECONDARY),
        )
        .default_open(
            !coord.settings.youtube_stream.is_oauth_connected()
                && !crate::youtube_live::has_builtin_oauth_client(),
        )
        .show(ui, |ui| {
            ui.add_space(8.0);
            let show_key_id = egui::Id::unique("yt_show_stream_key");
            let mut show_key = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(show_key_id))
                .unwrap_or(false);
            stacked_row(
                ui,
                "Manual Stream Key",
                "Fallback when not signed in with Google (YouTube Studio -> Go Live)",
                &mut |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut coord.settings.youtube_stream.stream_key)
                            .password(!show_key)
                            .desired_width(280.0)
                            .hint_text("xxxx-xxxx-xxxx-xxxx-xxxx"),
                    );
                    if resp.changed() {
                        *changed = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(if show_key { "Hide" } else { "Show" })
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_RAISED),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        show_key = !show_key;
                        ui.ctx().data_mut(|d| d.insert_temp(show_key_id, show_key));
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "RTMP Ingest URL",
                "Default YouTube Primary Ingest server",
                &mut |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut coord.settings.youtube_stream.rtmp_url)
                                .desired_width(340.0)
                                .hint_text("rtmp://a.rtmp.youtube.com/live2"),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "Custom Google OAuth Client ID",
                "Optional: override built-in Google Desktop OAuth Client ID",
                &mut |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(
                                &mut coord.settings.youtube_stream.custom_oauth_client_id,
                            )
                            .desired_width(340.0)
                            .hint_text("xxxx.apps.googleusercontent.com"),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                },
            );
            divider(ui);
            stacked_row(
                ui,
                "Custom Google OAuth Client Secret",
                "Optional Desktop Client Secret paired with the Client ID above",
                &mut |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(
                                &mut coord.settings.youtube_stream.custom_oauth_client_secret,
                            )
                            .password(true)
                            .desired_width(340.0)
                            .hint_text("GOCSPX-..."),
                        )
                        .changed()
                    {
                        *changed = true;
                    }
                },
            );
        });
    });

    if !coord.settings.youtube_stream.recent_vods.is_empty() {
        let vods = coord.settings.youtube_stream.recent_vods.clone();
        let mut clear_history = false;
        section_card(ui, "Recent YouTube VODs", |ui| {
            for (idx, vod) in vods.iter().enumerate() {
                if idx > 0 {
                    divider(ui);
                }
                let dur = crate::coordinator::format_ms(vod.duration_ms);
                let sub = format!("{} · {}", dur, vod.url);
                setting_row(ui, &vod.title, &sub, |ui| {
                    if secondary_button(ui, None, "Open").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&vod.url));
                    }
                    ui.add_space(6.0);
                    if secondary_button(ui, None, "Copy Link").clicked() {
                        ui.ctx().copy_text(vod.url.clone());
                        coord.banner_message = Some(format!("Copied YouTube link: {}", vod.url));
                    }
                });
            }
            divider(ui);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, None, "Clear History").clicked() {
                        clear_history = true;
                    }
                });
            });
        });
        if clear_history {
            coord.settings.youtube_stream.recent_vods.clear();
            *changed = true;
        }
    }
}

fn draw_games_tab(
    ui: &mut Ui,
    coord: &mut Coordinator,
    state: &mut SettingsUiState,
    changed: &mut bool,
) {
    if let Some(active_id) = state.expanded_game_id.clone() {
        draw_game_profile_editor(ui, coord, state, &active_id, changed);
        return;
    }

    page_heading(
        ui,
        "Games",
        "Auto-detect and configure full Capture, Video, and Audio profiles for every PC game",
    );

    section_card(ui, "Multi-Game Auto-Capture", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Auto-Record Detected Games",
            "Automatically start recording (or Instant Replay) when any enabled game below launches",
            &mut coord.settings.auto_record_other_games,
        );
        divider(ui);
        ui.label(
            RichText::new(format!(
                "Tip: You can also press {} in any game or app to record its focused window and audio immediately.",
                coord.settings.hotkeys.manual_toggle_key
            ))
            .size(12.0)
            .color(TEXT_MUTED),
        );
    });

    section_card(ui, "Ready or Not · Auto Per-Mission Bridge (UE4SS)", |ui| {
        ui.label(
            RichText::new(
                "Automatically installs a lightweight read-only UE4SS Lua bridge into Ready or Not so Upscale records only live missions (skipping HQ/lobby), names videos by map, and pins Suspect Down / Arrested / Officer Down onto the APM timeline.",
            )
            .size(12.0)
            .color(TEXT_SECONDARY),
        );
        ui.add_space(10.0);
        let status = coord.ron_bridge_status.clone();
        ui.horizontal(|ui| match status {
            crate::ron_bridge::RonBridgeStatus::Installed { win64_dir } => {
                ui.label(
                    RichText::new("●  Installed & Active")
                        .font(font_semibold(12.5))
                        .color(SEMANTIC_POS),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, Some(Icon::Trash), "Uninstall").clicked() {
                        coord.uninstall_ron_bridge();
                    }
                    ui.add_space(6.0);
                    if secondary_button(ui, Some(Icon::Refresh), "Reinstall").clicked() {
                        coord.install_ron_bridge_async(win64_dir);
                    }
                });
            }
            crate::ron_bridge::RonBridgeStatus::Installing => {
                ui.add(egui::Spinner::new().size(14.0).color(PIN_GOLD));
                ui.label(
                    RichText::new("Installing UE4SS & UpscaleBridge into Ready or Not…")
                        .size(12.5)
                        .color(PIN_GOLD),
                );
            }
            crate::ron_bridge::RonBridgeStatus::NotInstalled { win64_dir } => {
                ui.label(
                    RichText::new("Ready or Not detected · Bridge not installed yet")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, None, "Install Bridge").clicked() {
                        coord.install_ron_bridge_async(win64_dir);
                    }
                });
            }
            crate::ron_bridge::RonBridgeStatus::NotFound => {
                ui.label(
                    RichText::new("Ready or Not installation not found in Steam libraries")
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            }
            crate::ron_bridge::RonBridgeStatus::Error(err) => {
                ui.label(
                    RichText::new(format!("Install error: {}", err))
                        .size(12.0)
                        .color(SIGNAL_REC),
                );
                if let Some(dir) = crate::ron_bridge::find_ron_win64_dir() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, None, "Retry Install").clicked() {
                            coord.install_ron_bridge_async(dir);
                        }
                    });
                }
            }
        });
    });

    section_card(ui, "Game Profiles", |ui| {
        let global_capture = coord.settings.capture_mode;
        let global_video = coord.settings.video.clone();
        let global_audio = coord.settings.audio.clone();
        let installed = detected_installed_games();

        // Only show installed & custom games
        let mut ordered_indices: Vec<usize> = (0..coord.settings.game_profiles.len())
            .filter(|&i| {
                let p = &coord.settings.game_profiles[i];
                p.is_custom || installed.contains(&p.id)
            })
            .collect();
        ordered_indices.sort_by_key(|&i| {
            let p = &coord.settings.game_profiles[i];
            if p.is_custom {
                0u8
            } else if installed.contains(&p.id) {
                1u8
            } else {
                2u8
            }
        });

        let lang = coord.settings.language;
        if ordered_indices.is_empty() {
            ui.label(
                RichText::new(tr(
                    lang,
                    "No installed games detected yet. Add a custom game below.",
                    "Chưa phát hiện game nào đã cài. Bạn có thể thêm game thủ công bên dưới.",
                ))
                .size(12.5)
                .color(TEXT_MUTED),
            );
        }

        let mut remove_idx: Option<usize> = None;
        for (render_idx, idx) in ordered_indices.into_iter().enumerate() {
            if render_idx > 0 {
                divider(ui);
            }
            let profile = &mut coord.settings.game_profiles[idx];

            // Live effective summary (always reflects current Global settings immediately when use_global_settings=true)
            let eff_capture = if profile.use_global_settings {
                global_capture
            } else {
                profile.capture_mode_override.unwrap_or(global_capture)
            };
            let eff_video = if profile.use_global_settings {
                &global_video
            } else {
                profile.video_override.as_ref().unwrap_or(&global_video)
            };
            let eff_audio = if profile.use_global_settings {
                &global_audio
            } else {
                profile.audio_override.as_ref().unwrap_or(&global_audio)
            };
            let res_short = match eff_video.resolution {
                ResolutionOption::Native => "Native",
                ResolutionOption::P1440 => "1440p",
                ResolutionOption::P1080 => "1080p",
                ResolutionOption::P720 => "720p",
            };
            let codec_short = match eff_video.codec {
                VideoCodec::NvencAv1 => "AV1",
                VideoCodec::NvencHevc => "HEVC",
                VideoCodec::NvencH264 => "H.264",
                VideoCodec::X264 => "x264",
            };
            let audio_short = match eff_audio.capture_mode {
                AudioCaptureMode::GameOnly => "Game",
                AudioCaptureMode::GameAndDiscord => "Game+Discord",
                AudioCaptureMode::AllDesktop => "Desktop",
            };
            let mode_short = match eff_capture {
                CaptureMode::FullMatch => "Full Match",
                CaptureMode::HighlightsOnly => "Highlights",
                CaptureMode::InstantReplay => "Replay",
                CaptureMode::Manual => "Manual",
            };
            let summary_line = format!(
                "{} · {} {}fps · {} · {}",
                mode_short, res_short, eff_video.fps, codec_short, audio_short
            );

            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 44.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (emblem_r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    paint_game_emblem(ui.ctx(), ui.painter(), emblem_r, &profile.id, &profile.name);

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(
                                RichText::new(&profile.name)
                                    .font(font_semibold(13.5))
                                    .color(TEXT_PRIMARY),
                            );
                            if profile.has_custom_profile() {
                                ui.label(
                                    RichText::new(tr(lang, "Custom", "Tùy chỉnh"))
                                        .size(11.0)
                                        .color(PIN_GOLD),
                                );
                            } else {
                                ui.label(
                                    RichText::new(tr(lang, "Global", "Mặc định"))
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                        ui.label(
                            RichText::new(summary_line)
                                .monospace()
                                .size(11.0)
                                .color(TEXT_SECONDARY),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle_switch(ui, &mut profile.auto_record).changed() {
                            *changed = true;
                        }
                        ui.add_space(10.0);
                        if secondary_button(
                            ui,
                            Some(Icon::Sliders),
                            tr(lang, "Configure", "Thiết lập"),
                        )
                        .clicked()
                        {
                            state.expanded_game_id = Some(profile.id.clone());
                            state.profile_sub_tab = ProfileSubTab::Video;
                        }
                        if profile.is_custom {
                            ui.add_space(8.0);
                            if icon_square_button(
                                ui,
                                Icon::Trash,
                                SIGNAL_REC,
                                tr(lang, "Remove custom game", "Xóa game tùy chỉnh"),
                            )
                            .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        }
                    });
                },
            );
        }
        if let Some(idx) = remove_idx {
            coord.settings.game_profiles.remove(idx);
            *changed = true;
        }
    });

    section_card(ui, "Add Custom Game", |ui| {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.custom_game_name)
                    .hint_text("Game name (e.g. Escape from Tarkov)")
                    .desired_width(240.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut state.custom_game_exe)
                    .hint_text("Executable or full .exe path")
                    .desired_width(240.0),
            );
            if primary_button(ui, None, "Add").clicked() {
                let name = state.custom_game_name.trim().to_string();
                let raw_exe = state.custom_game_exe.trim().to_string();
                if !name.is_empty() && !raw_exe.is_empty() {
                    let exe_path = std::path::Path::new(&raw_exe);
                    let exe_name = exe_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&raw_exe)
                        .to_string();
                    let id = name
                        .to_ascii_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect::<String>();
                    if !coord.settings.game_profiles.iter().any(|p| p.id == id) {
                        if exe_path.is_file() {
                            let _ = try_cache_exe_icon(&id, exe_path);
                        }
                        coord.settings.game_profiles.insert(
                            0,
                            GameProfile {
                                id,
                                name,
                                exe_names: vec![exe_name],
                                title_keywords: Vec::new(),
                                auto_record: true,
                                is_custom: true,
                                use_global_settings: true,
                                capture_mode_override: None,
                                video_override: None,
                                audio_override: None,
                                resolution_override: None,
                                fps_override: None,
                                auto_stretch_16_9_override: None,
                            },
                        );
                        state.custom_game_name.clear();
                        state.custom_game_exe.clear();
                        *changed = true;
                    }
                }
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if secondary_button(ui, Some(Icon::Refresh), "+ Add Running Game").clicked() {
                const IGNORED_EXES: &[&str] = &[
                    "upscale.exe",
                    "explorer.exe",
                    "chrome.exe",
                    "msedge.exe",
                    "firefox.exe",
                    "brave.exe",
                    "opera.exe",
                    "discord.exe",
                    "code.exe",
                    "windowsterminal.exe",
                    "powershell.exe",
                    "cmd.exe",
                    "taskmgr.exe",
                    "applicationframehost.exe",
                ];
                let existing: Vec<String> = coord
                    .settings
                    .game_profiles
                    .iter()
                    .flat_map(|p| p.exe_names.iter().map(|s| s.to_ascii_lowercase()))
                    .collect();
                state.scanned_windows = list_capturable_windows()
                    .into_iter()
                    .filter(|w| {
                        let lo = w.exe_name.to_ascii_lowercase();
                        !IGNORED_EXES.contains(&lo.as_str()) && !existing.contains(&lo)
                    })
                    .map(|w| (w.title, w.exe_name))
                    .collect();
            }
            ui.label(
                RichText::new("Scan running games and click any window below to create a profile in 1 click")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        });

        if !state.scanned_windows.is_empty() {
            ui.add_space(8.0);
            let mut picked: Option<(String, String)> = None;
            for (title, exe) in &state.scanned_windows {
                ui.horizontal(|ui| {
                    let label = format!("+  {} ({})", title, exe);
                    if secondary_button(ui, None, &label).clicked() {
                        picked = Some((title.clone(), exe.clone()));
                    }
                });
                ui.add_space(4.0);
            }
            if let Some((title, exe)) = picked {
                let id_slug: String = title
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                    .collect();
                let id = format!("custom_{}", id_slug.trim_matches('_'));
                if !coord.settings.game_profiles.iter().any(|p| p.id == id) {
                    coord.settings.game_profiles.insert(
                        0,
                        GameProfile {
                            id,
                            name: title.clone(),
                            exe_names: vec![exe.clone()],
                            title_keywords: Vec::new(),
                            auto_record: true,
                            is_custom: true,
                            use_global_settings: true,
                            capture_mode_override: None,
                            video_override: None,
                            audio_override: None,
                            resolution_override: None,
                            fps_override: None,
                            auto_stretch_16_9_override: None,
                        },
                    );
                    state.scanned_windows.retain(|(_, e)| !e.eq_ignore_ascii_case(&exe));
                    coord.banner_message = Some(format!("Added game profile: {}", title));
                    *changed = true;
                }
            }
        }
    });
}

fn draw_game_profile_editor(
    ui: &mut Ui,
    coord: &mut Coordinator,
    state: &mut SettingsUiState,
    game_id: &str,
    changed: &mut bool,
) {
    let Some(profile_idx) = coord
        .settings
        .game_profiles
        .iter()
        .position(|p| p.id == game_id)
    else {
        state.expanded_game_id = None;
        return;
    };

    let (profile_id, profile_name, is_global_mode) = {
        let p = &coord.settings.game_profiles[profile_idx];
        (p.id.clone(), p.name.clone(), p.use_global_settings)
    };

    // Header bar: Back button + real game logo + title + Reset to Global + Auto-Record toggle
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if secondary_button(ui, None, "← Back to Games").clicked() {
            state.expanded_game_id = None;
            return;
        }
        let (emblem_r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        paint_game_emblem(ui.ctx(), ui.painter(), emblem_r, &profile_id, &profile_name);

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&profile_name)
                        .font(font_semibold(18.0))
                        .color(TEXT_PRIMARY),
                );
                if is_global_mode {
                    ui.label(
                        RichText::new("Global")
                            .font(font_semibold(11.5))
                            .color(SEMANTIC_POS),
                    );
                } else {
                    ui.label(
                        RichText::new("Custom Profile")
                            .font(font_semibold(11.5))
                            .color(PIN_GOLD),
                    );
                }
            });
            ui.label(
                RichText::new(if is_global_mode {
                    "Synced live with Global Settings"
                } else {
                    "Custom Capture, Video & Audio settings for this game"
                })
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut auto_rec = coord.settings.game_profiles[profile_idx].auto_record;
            if toggle_switch(ui, &mut auto_rec).changed() {
                coord.settings.game_profiles[profile_idx].auto_record = auto_rec;
                *changed = true;
            }
            ui.label(
                RichText::new("Auto Record")
                    .font(font_semibold(12.0))
                    .color(if auto_rec { TEXT_PRIMARY } else { TEXT_MUTED }),
            );
            if !is_global_mode {
                ui.add_space(6.0);
                if secondary_button(ui, Some(Icon::Refresh), "Reset to Global").clicked() {
                    coord.settings.game_profiles[profile_idx].reset_to_global();
                    *changed = true;
                }
            }
        });
    });

    if state.expanded_game_id.is_none() {
        return;
    }

    ui.add_space(16.0);

    let global_capture = coord.settings.capture_mode;
    let global_video = coord.settings.video.clone();
    let global_audio = coord.settings.audio.clone();

    section_card(ui, "Profile Mode", |ui| {
        let mut use_global = coord.settings.game_profiles[profile_idx].use_global_settings;
        if setting_toggle_row(
            ui,
            "Use Global Settings",
            "Automatically inherit and live-sync with your Global Capture, Video, and Audio settings",
            &mut use_global,
        ) {
            let p = &mut coord.settings.game_profiles[profile_idx];
            p.use_global_settings = use_global;
            if use_global {
                p.reset_to_global();
            } else {
                p.ensure_custom_seeded(global_capture, &global_video, &global_audio);
            }
            *changed = true;
        }

        if profile_id == "valorant" {
            divider(ui);
            if setting_toggle_row(
                ui,
                "Valorant Live Tracker",
                "Enable live match scoreboard, player rank lookup, and Tab/Alt+T in-game overlays (turning this off hides the Tracker tab)",
                &mut coord.settings.valorant_tracker_enabled,
            ) {
                *changed = true;
                if !coord.settings.valorant_tracker_enabled {
                    coord.live_tracker = None;
                    coord.tracker_overlay_visible = false;
                }
                coord.sync_tracker_overlay_now();
            }
        }
    });

    // Sub-tab bar matching Global Settings sections
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let tabs = [
            (ProfileSubTab::Capture, Icon::Crosshair, "Auto Capture"),
            (ProfileSubTab::Video, Icon::Monitor, "Video & NVENC"),
            (ProfileSubTab::Audio, Icon::Mic, "Audio Tracks"),
        ];
        for (tab, icon, label) in tabs {
            let active = state.profile_sub_tab == tab;
            let fill = if active { BG_RAISED } else { BG_CARD };
            let stroke = if active {
                Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
            } else {
                Stroke::new(1.0, HAIRLINE)
            };
            let resp = egui::Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_r,
                            icon,
                            if active { ACCENT_CRIMSON } else { TEXT_SECONDARY },
                        );
                        ui.label(
                            RichText::new(label)
                                .font(font_semibold(13.0))
                                .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                        );
                    });
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                state.profile_sub_tab = tab;
            }
        }
    });
    ui.add_space(14.0);

    let use_global = coord.settings.game_profiles[profile_idx].use_global_settings;
    let mut refresh_caps = false;

    if use_global {
        ui.label(
            RichText::new("Inheriting live Global Settings — turn off \"Use Global Settings\" above to customize this game.")
                .size(12.0)
                .color(TEXT_MUTED),
        );
        ui.add_space(10.0);

        let mut tmp_capture = coord.settings.capture_mode;
        let mut tmp_replay = coord.settings.storage.replay_buffer_sec;
        let mut tmp_video = coord.settings.video.clone();
        let mut tmp_audio = coord.settings.audio.clone();
        let mut ignored = false;

        ui.add_enabled_ui(false, |ui| match state.profile_sub_tab {
            ProfileSubTab::Capture => {
                draw_capture_mode_section(ui, &mut tmp_capture, &mut tmp_replay, &mut ignored);
            }
            ProfileSubTab::Video => {
                draw_video_settings_sections(
                    ui,
                    &mut tmp_video,
                    &mut state.show_advanced_encoder,
                    &mut ignored,
                );
            }
            ProfileSubTab::Audio => {
                draw_audio_settings_sections(
                    ui,
                    &mut tmp_audio,
                    &coord.capabilities,
                    &state.mic_tester,
                    &mut refresh_caps,
                    &mut ignored,
                );
            }
        });
    } else {
        coord.settings.game_profiles[profile_idx].ensure_custom_seeded(
            global_capture,
            &global_video,
            &global_audio,
        );

        match state.profile_sub_tab {
            ProfileSubTab::Capture => {
                let mut cm = coord.settings.game_profiles[profile_idx]
                    .capture_mode_override
                    .unwrap_or(global_capture);
                draw_capture_mode_section(
                    ui,
                    &mut cm,
                    &mut coord.settings.storage.replay_buffer_sec,
                    changed,
                );
                coord.settings.game_profiles[profile_idx].capture_mode_override = Some(cm);
            }
            ProfileSubTab::Video => {
                if let Some(video) = coord.settings.game_profiles[profile_idx].video_override.as_mut() {
                    draw_video_settings_sections(
                        ui,
                        video,
                        &mut state.show_advanced_encoder,
                        changed,
                    );
                }
            }
            ProfileSubTab::Audio => {
                let capabilities = coord.capabilities.clone();
                if let Some(audio) = coord.settings.game_profiles[profile_idx].audio_override.as_mut() {
                    draw_audio_settings_sections(
                        ui,
                        audio,
                        &capabilities,
                        &state.mic_tester,
                        &mut refresh_caps,
                        changed,
                    );
                }
            }
        }
    }

    if profile_id == "valorant" && state.profile_sub_tab == ProfileSubTab::Capture {
        section_card(ui, "Valorant Game Modes", |ui| {
            ui.columns(2, |cols| {
                *changed |= mode_toggle_tile(&mut cols[0], "Competitive", &mut coord.settings.modes.competitive);
                cols[0].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[0], "Premier", &mut coord.settings.modes.premier);
                cols[0].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[0], "Unrated", &mut coord.settings.modes.unrated);
                cols[0].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[0], "Swiftplay", &mut coord.settings.modes.swiftplay);
                cols[0].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[0], "Spike Rush", &mut coord.settings.modes.spike_rush);

                *changed |= mode_toggle_tile(&mut cols[1], "Team Deathmatch", &mut coord.settings.modes.team_deathmatch);
                cols[1].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[1], "Deathmatch", &mut coord.settings.modes.deathmatch);
                cols[1].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[1], "Custom Game", &mut coord.settings.modes.custom);
                cols[1].add_space(6.0);
                *changed |= mode_toggle_tile(&mut cols[1], "Practice Range", &mut coord.settings.modes.shooting_range);
            });
        });
    }

    if refresh_caps {
        coord.refresh_capabilities();
    }
}

fn draw_capture_mode_section(
    ui: &mut Ui,
    capture_mode: &mut CaptureMode,
    replay_buffer_sec: &mut u32,
    changed: &mut bool,
) {
    section_card(ui, "Capture Mode", |ui| {
        let modes = [
            (
                CaptureMode::FullMatch,
                "Full Match + Timeline",
                "Records the entire match and pins every kill, clutch, and ace onto the timeline",
            ),
            (
                CaptureMode::HighlightsOnly,
                "Highlights Only (Auto-clip)",
                "Automatically exports kill highlights as MP4 clips and deletes the full VOD",
            ),
            (
                CaptureMode::InstantReplay,
                "Instant Replay Buffer",
                "Keeps the last 30-90s in RAM and saves only when you press your Bookmark hotkey",
            ),
            (
                CaptureMode::Manual,
                "Manual Only",
                "Never auto-record; only capture when you trigger Record or press the hotkey",
            ),
        ];

        for (idx, (mode, title, desc)) in modes.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            let active = *capture_mode == mode;
            if mode_radio_card(ui, active, title, desc).clicked() {
                *capture_mode = mode;
                *changed = true;
            }
        }
        if *capture_mode == CaptureMode::InstantReplay {
            ui.add_space(10.0);
            setting_row(
                ui,
                "Replay Buffer Length",
                "Rolling duration kept in memory during matches",
                |ui| {
                    for sec in [30u32, 45, 60, 90] {
                        if ui
                            .selectable_label(*replay_buffer_sec == sec, format!("{}s", sec))
                            .clicked()
                        {
                            *replay_buffer_sec = sec;
                            *changed = true;
                        }
                    }
                },
            );
        }
    });
}

fn draw_video_quality_tab(
    ui: &mut Ui,
    coord: &mut Coordinator,
    state: &mut SettingsUiState,
    changed: &mut bool,
) {
    page_heading(
        ui,
        "Video & NVENC",
        "Zero-copy GPU capture pipeline tuned for NVIDIA GeForce cards",
    );
    draw_video_settings_sections(
        ui,
        &mut coord.settings.video,
        &mut state.show_advanced_encoder,
        changed,
    );
}

fn draw_video_settings_sections(
    ui: &mut Ui,
    video: &mut VideoSettings,
    show_advanced_encoder: &mut bool,
    changed: &mut bool,
) {
    section_card(ui, "Quality Preset", |ui| {
        let presets = [
            (QualityPreset::Low, "Low", "CQP 26"),
            (QualityPreset::Medium, "Medium", "CQP 22"),
            (QualityPreset::High, "High · Recommended", "CQP 19"),
            (QualityPreset::Ultra, "Ultra", "CQP 16"),
            (QualityPreset::Custom, "Custom", "Manual"),
        ];
        ui.horizontal_wrapped(|ui| {
            for (preset, name, detail) in presets {
                let active = video.quality_preset == preset;
                let fill = if active { BG_RAISED } else { BG_SIDEBAR };
                let stroke = if active {
                    Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
                } else {
                    Stroke::new(1.0, HAIRLINE)
                };
                let resp = egui::Frame::NONE
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                if active {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 3.0, ACCENT_CRIMSON);
                                }
                                ui.label(
                                    RichText::new(name)
                                        .font(font_semibold(13.0))
                                        .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                                );
                            });
                            ui.label(
                                RichText::new(detail)
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    })
                    .response
                    .interact(Sense::click());
                if resp.clicked() {
                    video.quality_preset = preset;
                    *changed = true;
                }
            }
        });
    });

    section_card(ui, "Resolution & Frame Rate", |ui| {
        setting_row(
            ui,
            "Resolution",
            "1080p offers the best balance between sharpness and disk usage",
            |ui| {
                egui::ComboBox::from_id_salt("res_combo")
                    .selected_text(resolution_label(video.resolution))
                    .show_ui(ui, |ui| {
                        for opt in [
                            ResolutionOption::Native,
                            ResolutionOption::P1440,
                            ResolutionOption::P1080,
                            ResolutionOption::P720,
                        ] {
                            *changed |= ui
                                .selectable_value(
                                    &mut video.resolution,
                                    opt,
                                    resolution_label(opt),
                                )
                                .changed();
                        }
                    });
            },
        );
        divider(ui);
        setting_row(
            ui,
            "Frame Rate",
            "60 FPS is smooth for highlights; 120 FPS captures ultra-fast flicks",
            |ui| {
                for fps in [120u32, 60, 30] {
                    let active = video.fps == fps;
                    let text = format!("{} FPS", fps);
                    let resp = ui.add(
                        egui::Button::new(
                            RichText::new(text)
                                .monospace()
                                .size(12.5)
                                .color(if active { Color32::WHITE } else { TEXT_PRIMARY }),
                        )
                        .fill(if active { ACCENT_CRIMSON } else { BG_RAISED }),
                    );
                    if resp.clicked() {
                        video.fps = fps;
                        *changed = true;
                    }
                }
            },
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Auto-stretch 4:3 -> 16:9",
            "Removes side black bars when playing Valorant in True Stretched resolution",
            &mut video.auto_stretch_16_9,
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Capture Mouse Cursor",
            "Show cursor in buy menus and lobby captures",
            &mut video.capture_cursor,
        );
    });

    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let header_resp = ui
                .horizontal(|ui| {
                    let (ic_r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ic_r,
                        if *show_advanced_encoder {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        TEXT_SECONDARY,
                    );
                    ui.label(
                        RichText::new("Advanced Encoder Settings")
                            .font(font_semibold(14.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(video.codec.label())
                                .monospace()
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    });
                })
                .response
                .interact(Sense::click());
            if header_resp.clicked() {
                *show_advanced_encoder = !*show_advanced_encoder;
            }

            if *show_advanced_encoder {
                ui.add_space(12.0);
                divider(ui);
                setting_row(
                    ui,
                    "Video Encoder",
                    "NVENC H.264 or HEVC is recommended for fast playback and Discord sharing",
                    |ui| {
                        egui::ComboBox::from_id_salt("codec_combo")
                            .selected_text(video.codec.label())
                            .show_ui(ui, |ui| {
                                for codec in [
                                    VideoCodec::NvencH264,
                                    VideoCodec::NvencHevc,
                                    VideoCodec::NvencAv1,
                                    VideoCodec::X264,
                                ] {
                                    *changed |= ui
                                        .selectable_value(
                                            &mut video.codec,
                                            codec,
                                            codec.label(),
                                        )
                                        .changed();
                                }
                            });
                    },
                );
                if video.codec == VideoCodec::X264 {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Warning: Software x264 uses your CPU and can cause FPS drops in CPU-heavy games like Valorant. Use NVENC H.264/HEVC when available.",
                        )
                        .size(11.5)
                        .color(PIN_GOLD),
                    );
                }
                divider(ui);
                setting_row(
                    ui,
                    "Rate Control",
                    "CQP dynamically scales bitrate on fast flicks; CBR keeps constant size",
                    |ui| {
                        *changed |= ui
                            .radio_value(
                                &mut video.rate_control,
                                RateControlMode::Cbr,
                                "CBR",
                            )
                            .changed();
                        *changed |= ui
                            .radio_value(
                                &mut video.rate_control,
                                RateControlMode::Cqp,
                                "CQP",
                            )
                            .changed();
                    },
                );
                divider(ui);
                setting_row(
                    ui,
                    "NVENC Preset",
                    "p5 balances GPU speed and crispness",
                    |ui| {
                        egui::ComboBox::from_id_salt("nvenc_preset_combo")
                            .selected_text(&video.nvenc_preset)
                            .show_ui(ui, |ui| {
                                for p in ["p3", "p4", "p5", "p6", "p7"] {
                                    *changed |= ui
                                        .selectable_value(
                                            &mut video.nvenc_preset,
                                            p.to_string(),
                                            p,
                                        )
                                        .changed();
                                }
                            });
                    },
                );

                if video.quality_preset == QualityPreset::Custom {
                    divider(ui);
                    if video.rate_control == RateControlMode::Cqp {
                        setting_row(
                            ui,
                            "Custom CQP",
                            "Lower values yield sharper image quality (16-22 recommended)",
                            |ui| {
                                *changed |= ui
                                    .add(egui::Slider::new(
                                        &mut video.custom_cqp,
                                        12..=34,
                                    ))
                                    .changed();
                            },
                        );
                    } else {
                        setting_row(
                            ui,
                            "Target Bitrate (kbps)",
                            "25,000 - 45,000 kbps recommended for 1080p60",
                            |ui| {
                                *changed |= ui
                                    .add(egui::Slider::new(
                                        &mut video.custom_bitrate_kbps,
                                        5_000..=100_000,
                                    ))
                                    .changed();
                            },
                        );
                    }
                }
            }
        });
}

fn draw_audio_tab(ui: &mut Ui, coord: &mut Coordinator, mic_tester: &MicTester, changed: &mut bool) {
    page_heading(
        ui,
        "Audio Tracks",
        "Isolate game audio from background music and record your mic separately",
    );
    let mut refresh_caps = false;
    draw_audio_settings_sections(
        ui,
        &mut coord.settings.audio,
        &coord.capabilities,
        mic_tester,
        &mut refresh_caps,
        changed,
    );
    if refresh_caps {
        coord.refresh_capabilities();
    }
}

fn draw_audio_settings_sections(
    ui: &mut Ui,
    audio: &mut AudioSettings,
    capabilities: &SystemCapabilities,
    mic_tester: &MicTester,
    refresh_caps: &mut bool,
    changed: &mut bool,
) {
    section_card(ui, "Audio Capture Mode", |ui| {
        let modes = [
            (
                AudioCaptureMode::GameOnly,
                "Game Audio Only",
                "Captures only game process audio; excludes Discord, browsers, and music",
            ),
            (
                AudioCaptureMode::GameAndDiscord,
                "Game + Discord",
                "Captures game and Discord voice chat without browser or music audio",
            ),
            (
                AudioCaptureMode::AllDesktop,
                "All System Audio",
                "Records all desktop output audio including games, Discord, music, and browsers",
            ),
        ];
        for (idx, (mode, title, desc)) in modes.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            let active = audio.capture_mode == mode;
            if mode_radio_card(ui, active, title, desc).clicked() {
                audio.capture_mode = mode;
                audio.capture_game_audio_only = mode != AudioCaptureMode::AllDesktop;
                *changed = true;
            }
        }
    });

    section_card(ui, "Microphone", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Record Microphone (Separate Track)",
            "Saves microphone audio to its own AAC track alongside the combined mix",
            &mut audio.record_microphone,
        );

        if audio.record_microphone {
            divider(ui);
            setting_row(ui, "Microphone Device", "Select input device", |ui| {
                if icon_square_button(ui, Icon::Refresh, TEXT_SECONDARY, "Refresh audio devices")
                    .clicked()
                {
                    *refresh_caps = true;
                }
                let current_name = audio
                    .mic_device_id
                    .as_ref()
                    .and_then(|id| {
                        capabilities
                            .mic_devices
                            .iter()
                            .find(|d| &d.id == id)
                            .map(|d| d.name.clone())
                    })
                    .unwrap_or_else(|| "System Default".to_string());

                egui::ComboBox::from_id_salt("mic_combo")
                    .width(240.0)
                    .selected_text(current_name)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                audio.mic_device_id.is_none(),
                                "System Default",
                            )
                            .clicked()
                        {
                            audio.mic_device_id = None;
                            *changed = true;
                        }
                        for dev in &capabilities.mic_devices {
                            let is_sel = audio.mic_device_id.as_deref()
                                == Some(dev.id.as_str());
                            if ui.selectable_label(is_sel, &dev.name).clicked() {
                                audio.mic_device_id = Some(dev.id.clone());
                                *changed = true;
                            }
                        }
                    });
            });
            divider(ui);
            let testing = mic_tester.is_running();
            setting_row(
                ui,
                "Voice Test",
                "Hear your microphone live and check input level before recording",
                |ui| {
                    if testing {
                        if primary_button(ui, Some(Icon::Mic), "Stop Test").clicked() {
                            mic_tester.stop();
                        }
                    } else if secondary_button(ui, Some(Icon::Mic), "Test Voice").clicked() {
                        mic_tester.start(audio.mic_volume_pct);
                    }
                },
            );
            if testing {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(33));
                ui.add_space(6.0);
                let level = mic_tester.level();
                let db = mic_tester.db();
                ui.horizontal(|ui| {
                    let bar_w = (ui.available_width() - 68.0).max(120.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 10.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(bar_rect, 5.0, BG_RAISED);
                    let fill_w = (bar_w * level).clamp(0.0, bar_w);
                    if fill_w > 1.0 {
                        let fill_col = if level > 0.85 {
                            SIGNAL_REC
                        } else if level > 0.62 {
                            PIN_GOLD
                        } else {
                            SEMANTIC_POS
                        };
                        let fill_rect = Rect::from_min_max(
                            bar_rect.min,
                            Pos2::new(bar_rect.left() + fill_w, bar_rect.bottom()),
                        );
                        p.rect_filled(fill_rect, 5.0, fill_col);
                    }
                    ui.label(
                        RichText::new(format!("{:.0} dB", db))
                            .monospace()
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                });
            }
            divider(ui);
            setting_row(
                ui,
                "Mic Noise Filter",
                audio.mic_filter_mode.description(),
                |ui| {
                    let modes = [
                        MicFilterMode::CleanVoice,
                        MicFilterMode::NoiseGate,
                        MicFilterMode::Rnnoise,
                        MicFilterMode::NvidiaBroadcast,
                        MicFilterMode::Off,
                    ];
                    egui::ComboBox::from_id_salt("mic_filter_mode_combo")
                        .width(240.0)
                        .selected_text(audio.mic_filter_mode.label())
                        .show_ui(ui, |ui| {
                            for mode in modes {
                                let is_sel = audio.mic_filter_mode == mode;
                                if ui.selectable_label(is_sel, mode.label()).clicked() {
                                    audio.mic_filter_mode = mode;
                                    audio.mic_noise_suppression =
                                        mode != MicFilterMode::Off;
                                    *changed = true;
                                }
                            }
                        });
                },
            );
            if audio.mic_filter_mode != MicFilterMode::Off {
                divider(ui);
                setting_row(
                    ui,
                    "Noise Floor Threshold",
                    "Lower (e.g. -45 dB) if soft words get cut; higher (e.g. -30 dB) for loud keyboards/fans",
                    |ui| {
                        *changed |= ui
                            .add(
                                egui::Slider::new(
                                    &mut audio.mic_gate_threshold_db,
                                    -60..=-18,
                                )
                                .suffix(" dB"),
                            )
                            .changed();
                    },
                );
            }
        }
    });

    section_card(ui, "Input Levels", |ui| {
        setting_row(ui, "Game Volume", "Default is 100%", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut audio.game_volume_pct, 0..=150)
                        .suffix("%"),
                )
                .changed();
        });
        divider(ui);
        setting_row(ui, "Microphone Volume", "Adjust voice recording gain", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut audio.mic_volume_pct, 0..=150)
                        .suffix("%"),
                )
                .changed();
        });
    });
}

fn draw_storage_and_keys_tab(
    ui: &mut Ui,
    coord: &mut Coordinator,
    changed: &mut bool,
    hotkeys_changed: &mut bool,
) {
    page_heading(
        ui,
        "Storage & Hotkeys",
        "Manage VOD retention, highlight padding, global shortcuts, and FFmpeg tools",
    );

    let used_gb = (coord.used_storage_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
    let max_gb = coord.settings.storage.max_storage_gb.max(1.0) as f64;
    let ratio = (used_gb / max_gb).clamp(0.0, 1.0) as f32;

    section_card(ui, "Recordings & Quota", |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Used {:.1} / {:.0} GB", used_gb, max_gb))
                    .monospace()
                    .size(13.0)
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} matches · {} clips", coord.matches.len(), coord.clips.len()))
                        .monospace()
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(6.0);
        let bar_w = ui.available_width();
        let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
        ui.painter().rect_filled(bar_rect, 3.0, BG_RAISED);
        let fill_rect = Rect::from_min_max(
            bar_rect.min,
            Pos2::new(bar_rect.left() + bar_w * ratio, bar_rect.bottom()),
        );
        let fill_col = if ratio > 0.85 { SIGNAL_REC } else { ACCENT_CRIMSON };
        ui.painter().rect_filled(fill_rect, 3.0, fill_col);

        ui.add_space(12.0);
        let lang = coord.settings.language;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let mut dir_str = coord
                .settings
                .storage
                .recordings_dir
                .to_string_lossy()
                .to_string();
            if ui
                .add(egui::TextEdit::singleline(&mut dir_str).desired_width(340.0))
                .changed()
            {
                coord.settings.storage.recordings_dir = dir_str.into();
                *changed = true;
            }
            if secondary_button(
                ui,
                Some(Icon::Folder),
                tr(lang, "Select Folder", "Chọn thư mục"),
            )
            .clicked()
            {
                if let Some(chosen) = pick_folder_dialog(&coord.settings.storage.recordings_dir) {
                    coord.settings.storage.recordings_dir = chosen;
                    *changed = true;
                }
            }
            if secondary_button(
                ui,
                None,
                tr(lang, "Open Folder", "Mở thư mục"),
            )
            .clicked()
            {
                let _ = std::fs::create_dir_all(&coord.settings.storage.recordings_dir);
                open_in_explorer(&coord.settings.storage.recordings_dir);
            }
        });

        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Auto-clean Oldest VODs",
            "Automatically deletes oldest unstarred matches when storage exceeds the limit",
            &mut coord.settings.storage.auto_cleanup,
        );
        if coord.settings.storage.auto_cleanup {
            ui.add_space(6.0);
            setting_row(ui, "Maximum Storage", "Limit for automatic cleanup", |ui| {
                *changed |= ui
                    .add(
                        egui::Slider::new(&mut coord.settings.storage.max_storage_gb, 5.0..=500.0)
                            .suffix(" GB"),
                    )
                    .changed();
            });
        }
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Smooth Reel Transitions",
            "Adds short fade transitions between highlight segments in compiled reels",
            &mut coord.settings.storage.reel_crossfade,
        );
        divider(ui);
        if setting_toggle_row(
            ui,
            "Discord Rich Presence",
            "Show recording status, map, and agent on your Discord profile",
            &mut coord.settings.discord_rpc_enabled,
        ) {
            *changed = true;
            coord.sync_discord_rpc_now();
        }
        divider(ui);
        setting_row(
            ui,
            "Discord Webhook URL",
            "Optional webhook for 1-click clip upload (files under 25 MB)",
            |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut coord.settings.storage.discord_webhook_url)
                            .desired_width(240.0)
                            .hint_text("https://discord.com/api/webhooks/..."),
                    )
                    .changed()
                {
                    *changed = true;
                }
            },
        );
    });

    section_card(ui, "Highlight Padding & Hotkeys", |ui| {
        setting_row(ui, "Highlight Lead-in", "Seconds included before each kill", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut coord.settings.storage.highlight_lead_in_sec, 1.0..=15.0)
                        .suffix(" s"),
                )
                .changed();
        });
        divider(ui);
        setting_row(ui, "Highlight Lead-out", "Seconds included after each kill", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut coord.settings.storage.highlight_lead_out_sec, 1.0..=15.0)
                        .suffix(" s"),
                )
                .changed();
        });
        divider(ui);
        setting_row(ui, "Bookmark Highlight", "Drop a manual marker while recording", |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut coord.settings.hotkeys.bookmark_key)
                        .desired_width(72.0),
                )
                .changed()
            {
                *changed = true;
                *hotkeys_changed = true;
            }
            keycap(ui, &coord.settings.hotkeys.bookmark_key);
        });
        divider(ui);
        setting_row(ui, "Toggle Manual Recording", "Global shortcut usable in-game", |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut coord.settings.hotkeys.manual_toggle_key)
                        .desired_width(72.0),
                )
                .changed()
            {
                *changed = true;
                *hotkeys_changed = true;
            }
            keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
        });
        divider(ui);
        setting_row(
            ui,
            "Toggle Recording HUD",
            "Show or hide the in-game REC timer pill anytime",
            |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut coord.settings.hotkeys.toggle_hud_key)
                            .desired_width(72.0),
                    )
                    .changed()
                {
                    *changed = true;
                    *hotkeys_changed = true;
                }
                keycap(ui, &coord.settings.hotkeys.toggle_hud_key);
            },
        );
        divider(ui);
        setting_row(
            ui,
            "Toggle Tracker Overlay",
            "Show or hide the live Valorant Tracker.gg overlay in-game",
            |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut coord.settings.hotkeys.toggle_tracker_key)
                            .desired_width(72.0),
                    )
                    .changed()
                {
                    *changed = true;
                    *hotkeys_changed = true;
                }
                keycap(ui, &coord.settings.hotkeys.toggle_tracker_key);
            },
        );
    });
}

fn settings_nav_item(
    ui: &mut Ui,
    current: &mut SettingsTab,
    target: SettingsTab,
    icon: Icon,
    label: &str,
) {
    let active = *current == target;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *current = target;
    }

    let act_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("snav_act"), active, 0.14);
    let hov_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("snav_hov"), resp.hovered(), 0.12);
    let hover_bg = crate::ui::widgets::lerp_color(Color32::TRANSPARENT, BG_HOVER, hov_t);
    let bg = crate::ui::widgets::lerp_color(hover_bg, BG_RAISED, act_t);
    let p = ui.painter();
    if bg.a() > 0 {
        p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    }
    if act_t > 0.01 {
        let border = crate::ui::widgets::lerp_color(Color32::TRANSPARENT, HAIRLINE, act_t);
        p.rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let half_h = ((rect.height() - 16.0) * 0.5).max(0.0) * act_t;
        let cy = rect.center().y;
        p.line_segment(
            [
                Pos2::new(rect.left() + 1.5, cy - half_h),
                Pos2::new(rect.left() + 1.5, cy + half_h),
            ],
            Stroke::new(2.0, ACCENT_CRIMSON),
        );
    }

    let icon_col = crate::ui::widgets::lerp_color(TEXT_MUTED, ACCENT_CRIMSON, act_t);
    let text_col = crate::ui::widgets::lerp_color(
        TEXT_SECONDARY,
        TEXT_PRIMARY,
        act_t.max(hov_t * 0.55),
    );
    let icon_rect =
        Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), vec2(15.0, 15.0));
    paint_icon(p, icon_rect, icon, icon_col);

    let galley = p.layout_no_wrap(label.to_string(), font_semibold(13.5), text_col);
    p.galley(
        Pos2::new(rect.left() + 34.0, rect.center().y - galley.size().y * 0.5),
        galley,
        text_col,
    );
}

fn mode_toggle_tile(ui: &mut Ui, label: &str, val: &mut bool) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(label)
                        .font(font_semibold(13.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, val).changed() {
                        changed = true;
                    }
                });
            });
        });
    changed
}

fn page_heading(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(
        RichText::new(title)
            .font(font_semibold(20.0))
            .color(TEXT_PRIMARY),
    );
    if !subtitle.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(subtitle).size(13.0).color(TEXT_MUTED));
    }
    ui.add_space(16.0);
}

fn section_card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.label(
        RichText::new(title)
            .font(font_semibold(13.0))
            .color(TEXT_SECONDARY),
    );
    ui.add_space(8.0);
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(16.0);
}

fn divider(ui: &mut Ui) {
    ui.add_space(8.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, HAIRLINE);
    ui.add_space(8.0);
}

fn mode_radio_card(ui: &mut Ui, active: bool, title: &str, desc: &str) -> egui::Response {
    let fill = if active { BG_RAISED } else { Color32::TRANSPARENT };
    let stroke = if active {
        Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
    } else {
        Stroke::NONE
    };
    let resp = egui::Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dot_r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                if active {
                    ui.painter().circle_filled(dot_r.center(), 5.5, ACCENT_CRIMSON);
                } else {
                    ui.painter()
                        .circle_stroke(dot_r.center(), 5.5, Stroke::new(1.5, TEXT_MUTED));
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(font_semibold(13.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(1.0);
                    ui.label(RichText::new(desc).size(12.5).color(TEXT_SECONDARY));
                });
            });
        })
        .response
        .interact(Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if !active {
            ui.painter().rect_filled(
                resp.rect,
                CornerRadius::same(RADIUS_CONTROL),
                Color32::from_white_alpha(8),
            );
        }
    }
    resp
}

fn resolution_label(opt: ResolutionOption) -> &'static str {
    match opt {
        ResolutionOption::Native => "Native (Monitor)",
        ResolutionOption::P1440 => "1440p (2560x1440)",
        ResolutionOption::P1080 => "1080p (1920x1080)",
        ResolutionOption::P720 => "720p (1280x720)",
    }
}
