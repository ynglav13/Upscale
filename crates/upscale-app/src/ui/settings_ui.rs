use crate::coordinator::{Coordinator, open_in_explorer};
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, BG_CARD, BG_HOVER, BG_PAGE, BG_RAISED, BG_SIDEBAR,
    HAIRLINE, PIN_GOLD, RADIUS_CARD, RADIUS_CONTROL, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY, font_semibold,
};
use crate::ui::game_emblems::paint_game_emblem;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    icon_square_button, keycap, primary_button, secondary_button, setting_row, setting_toggle_row,
    toggle_switch,
};
use crate::updater::APP_VERSION;
use app_config::{
    AudioCaptureMode, CaptureMode, GameProfile, MicFilterMode, QualityPreset, RateControlMode,
    ResolutionOption, VideoCodec,
};
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};
use recorder_core::list_capturable_windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    AutoCapture,
    Games,
    VideoQuality,
    Audio,
    StorageAndKeys,
    About,
}

pub struct SettingsUiState {
    pub tab: SettingsTab,
    pub show_advanced_encoder: bool,
    pub custom_game_name: String,
    pub custom_game_exe: String,
    pub scanned_windows: Vec<(String, String)>,
    pub expanded_game_id: Option<String>,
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

    egui::Panel::left("settings_nav_rail")
        .exact_size(232.0)
        .resizable(false)
        .frame(
            egui::Frame::NONE
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0, HAIRLINE))
                .inner_margin(18.0),
        )
        .show(ui, |ui| {
            ui.label(
                RichText::new("Settings")
                    .font(font_semibold(17.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(16.0);

            settings_nav_item(ui, &mut state.tab, SettingsTab::AutoCapture, Icon::Crosshair, "Auto Capture");
            ui.add_space(4.0);
            settings_nav_item(ui, &mut state.tab, SettingsTab::Games, Icon::Library, "Games");
            ui.add_space(4.0);
            settings_nav_item(ui, &mut state.tab, SettingsTab::VideoQuality, Icon::Monitor, "Video & NVENC");
            ui.add_space(4.0);
            settings_nav_item(ui, &mut state.tab, SettingsTab::Audio, Icon::Mic, "Audio Tracks");
            ui.add_space(4.0);
            settings_nav_item(ui, &mut state.tab, SettingsTab::StorageAndKeys, Icon::HardDrive, "Storage & Hotkeys");
            ui.add_space(4.0);
            settings_nav_item(ui, &mut state.tab, SettingsTab::About, Icon::StarOutline, "About");
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_PAGE).inner_margin(28.0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(740.0);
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
                            draw_audio_tab(ui, coord, &mut changed);
                        }
                        SettingsTab::StorageAndKeys => {
                            draw_storage_and_keys_tab(
                                ui,
                                coord,
                                &mut changed,
                                &mut hotkeys_changed,
                            );
                        }
                        SettingsTab::About => {
                            draw_about_tab(ui, coord);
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
        "Choose how Upscale responds when you load into a Valorant match",
    );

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
            let active = coord.settings.capture_mode == mode;
            if mode_radio_card(ui, active, title, desc).clicked() {
                coord.settings.capture_mode = mode;
                *changed = true;
            }
        }
        if coord.settings.capture_mode == CaptureMode::InstantReplay {
            ui.add_space(10.0);
            setting_row(
                ui,
                "Replay Buffer Length",
                "Rolling duration kept in memory during matches",
                |ui| {
                    for sec in [30u32, 45, 60, 90] {
                        if ui
                            .selectable_label(
                                coord.settings.storage.replay_buffer_sec == sec,
                                format!("{}s", sec),
                            )
                            .clicked()
                        {
                            coord.settings.storage.replay_buffer_sec = sec;
                            *changed = true;
                        }
                    }
                },
            );
        }
    });

    section_card(ui, "In-Game Behavior", |ui| {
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

fn draw_games_tab(
    ui: &mut Ui,
    coord: &mut Coordinator,
    state: &mut SettingsUiState,
    changed: &mut bool,
) {
    page_heading(
        ui,
        "Games",
        "Auto-detect and record Ready or Not and other PC games with isolated game audio",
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
        let mut tracker_enabled = coord.settings.valorant_tracker_enabled;
        let mut tracker_toggled = false;

        let mut remove_idx: Option<usize> = None;
        for (idx, profile) in coord.settings.game_profiles.iter_mut().enumerate() {
            if idx > 0 {
                divider(ui);
            }
            let is_expanded = state.expanded_game_id.as_deref() == Some(profile.id.as_str());

            // Compute live effective summary (always stays 100% in sync with Global when use_global_settings=true)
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

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (emblem_r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                paint_game_emblem(ui.painter(), emblem_r, &profile.id, &profile.name);

                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&profile.name)
                                .font(font_semibold(13.5))
                                .color(TEXT_PRIMARY),
                        );
                        if profile.has_custom_profile() {
                            ui.label(
                                RichText::new("Custom Profile")
                                    .size(11.0)
                                    .color(PIN_GOLD),
                            );
                        } else {
                            ui.label(
                                RichText::new("Global")
                                    .size(11.0)
                                    .color(SEMANTIC_POS),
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
                    ui.add_space(6.0);
                    let cfg_lbl = if is_expanded { "Done" } else { "Configure" };
                    if secondary_button(ui, None, cfg_lbl).clicked() {
                        if is_expanded {
                            state.expanded_game_id = None;
                        } else {
                            state.expanded_game_id = Some(profile.id.clone());
                        }
                    }
                    if profile.is_custom {
                        ui.add_space(6.0);
                        if icon_square_button(ui, Icon::Trash, SIGNAL_REC, "Remove custom game")
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    }
                });
            });

            if is_expanded {
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        // Valorant-specific master Tracker switch
                        if profile.id == "valorant" {
                            if setting_toggle_row(
                                ui,
                                "Valorant Live Tracker",
                                "Enable/disable Tracker tab and in-game rank/round overlay",
                                &mut tracker_enabled,
                            ) {
                                tracker_toggled = true;
                                *changed = true;
                            }
                            divider(ui);
                        }

                        // Global Sync vs Custom Profile toggle
                        let prev_use_global = profile.use_global_settings;
                        if setting_toggle_row(
                            ui,
                            "Use Global Settings",
                            "Automatically stays in sync whenever you edit Global Capture, Video, or Audio settings",
                            &mut profile.use_global_settings,
                        ) {
                            *changed = true;
                            if prev_use_global && !profile.use_global_settings {
                                profile.ensure_custom_seeded(
                                    global_capture,
                                    &global_video,
                                    &global_audio,
                                );
                            }
                        }

                        if profile.use_global_settings {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "Live Global: {} · {} @ {}fps · {} · {} · Mic: {}",
                                    mode_short,
                                    res_short,
                                    global_video.fps,
                                    global_video.codec.label().replace("NVIDIA ", ""),
                                    audio_short,
                                    if global_audio.record_microphone { "On" } else { "Off" }
                                ))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                            );
                        } else {
                            profile.ensure_custom_seeded(
                                global_capture,
                                &global_video,
                                &global_audio,
                            );
                            divider(ui);

                            // Capture Mode
                            if let Some(cm) = profile.capture_mode_override.as_mut() {
                                setting_row(ui, "Capture Mode", "How Upscale records this game", |ui| {
                                    let lbl = match cm {
                                        CaptureMode::FullMatch => "Full Match",
                                        CaptureMode::HighlightsOnly => "Highlights Only",
                                        CaptureMode::InstantReplay => "Instant Replay",
                                        CaptureMode::Manual => "Manual",
                                    };
                                    egui::ComboBox::from_id_salt(format!("gp_cm_{}", profile.id))
                                        .selected_text(lbl)
                                        .width(150.0)
                                        .show_ui(ui, |ui| {
                                            for (opt, text) in [
                                                (CaptureMode::FullMatch, "Full Match"),
                                                (CaptureMode::HighlightsOnly, "Highlights Only"),
                                                (CaptureMode::InstantReplay, "Instant Replay"),
                                                (CaptureMode::Manual, "Manual"),
                                            ] {
                                                if ui.selectable_value(cm, opt, text).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                            }

                            // Video Profile
                            if let Some(v) = profile.video_override.as_mut() {
                                divider(ui);
                                setting_row(ui, "Resolution", "Output video resolution", |ui| {
                                    egui::ComboBox::from_id_salt(format!("gp_res_{}", profile.id))
                                        .selected_text(v.resolution.label())
                                        .width(170.0)
                                        .show_ui(ui, |ui| {
                                            for opt in [
                                                ResolutionOption::Native,
                                                ResolutionOption::P1440,
                                                ResolutionOption::P1080,
                                                ResolutionOption::P720,
                                            ] {
                                                if ui.selectable_value(&mut v.resolution, opt, opt.label()).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                                divider(ui);
                                setting_row(ui, "Frame Rate", "Capture FPS for this game", |ui| {
                                    egui::ComboBox::from_id_salt(format!("gp_fps_{}", profile.id))
                                        .selected_text(format!("{} FPS", v.fps))
                                        .width(110.0)
                                        .show_ui(ui, |ui| {
                                            for f in [30u32, 60, 120] {
                                                if ui.selectable_value(&mut v.fps, f, format!("{} FPS", f)).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                                divider(ui);
                                setting_row(ui, "Video Codec", "Hardware encoder for this game", |ui| {
                                    egui::ComboBox::from_id_salt(format!("gp_codec_{}", profile.id))
                                        .selected_text(v.codec.label())
                                        .width(180.0)
                                        .show_ui(ui, |ui| {
                                            for c in [
                                                VideoCodec::NvencAv1,
                                                VideoCodec::NvencHevc,
                                                VideoCodec::NvencH264,
                                                VideoCodec::X264,
                                            ] {
                                                if ui.selectable_value(&mut v.codec, c, c.label()).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                                divider(ui);
                                setting_row(ui, "Quality Preset", "Encoding quality vs file size", |ui| {
                                    let q_lbl = match v.quality_preset {
                                        QualityPreset::Low => "Low",
                                        QualityPreset::Medium => "Medium",
                                        QualityPreset::High => "High",
                                        QualityPreset::Ultra => "Ultra",
                                        QualityPreset::Custom => "Custom",
                                    };
                                    egui::ComboBox::from_id_salt(format!("gp_q_{}", profile.id))
                                        .selected_text(q_lbl)
                                        .width(120.0)
                                        .show_ui(ui, |ui| {
                                            for (opt, text) in [
                                                (QualityPreset::Low, "Low"),
                                                (QualityPreset::Medium, "Medium"),
                                                (QualityPreset::High, "High"),
                                                (QualityPreset::Ultra, "Ultra"),
                                            ] {
                                                if ui.selectable_value(&mut v.quality_preset, opt, text).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                                divider(ui);
                                *changed |= setting_toggle_row(
                                    ui,
                                    "Auto-Stretch 4:3 to 16:9",
                                    "Stretch 4:3 gameplay cleanly to 16:9 output",
                                    &mut v.auto_stretch_16_9,
                                );
                                divider(ui);
                                *changed |= setting_toggle_row(
                                    ui,
                                    "Capture Mouse Cursor",
                                    "Show mouse cursor in recordings for this game",
                                    &mut v.capture_cursor,
                                );
                            }

                            // Audio Profile
                            if let Some(a) = profile.audio_override.as_mut() {
                                divider(ui);
                                setting_row(ui, "Audio Source", "Which audio streams to capture", |ui| {
                                    let a_lbl = match a.capture_mode {
                                        AudioCaptureMode::GameOnly => "Game Only",
                                        AudioCaptureMode::GameAndDiscord => "Game + Discord",
                                        AudioCaptureMode::AllDesktop => "All Desktop",
                                    };
                                    egui::ComboBox::from_id_salt(format!("gp_aud_{}", profile.id))
                                        .selected_text(a_lbl)
                                        .width(150.0)
                                        .show_ui(ui, |ui| {
                                            for (opt, text) in [
                                                (AudioCaptureMode::GameOnly, "Game Only"),
                                                (AudioCaptureMode::GameAndDiscord, "Game + Discord"),
                                                (AudioCaptureMode::AllDesktop, "All Desktop"),
                                            ] {
                                                if ui.selectable_value(&mut a.capture_mode, opt, text).changed() {
                                                    *changed = true;
                                                }
                                            }
                                        });
                                });
                                divider(ui);
                                *changed |= setting_toggle_row(
                                    ui,
                                    "Record Microphone",
                                    "Capture microphone audio for this game",
                                    &mut a.record_microphone,
                                );
                                if a.record_microphone {
                                    divider(ui);
                                    setting_row(ui, "Mic Filter", "Noise suppression filter", |ui| {
                                        let m_lbl = match a.mic_filter_mode {
                                            MicFilterMode::Off => "Off",
                                            MicFilterMode::CleanVoice => "Clean Voice",
                                            MicFilterMode::NoiseGate => "Noise Gate",
                                            MicFilterMode::Rnnoise => "RNNoise",
                                            MicFilterMode::NvidiaBroadcast => "NVIDIA Broadcast",
                                        };
                                        egui::ComboBox::from_id_salt(format!("gp_micf_{}", profile.id))
                                            .selected_text(m_lbl)
                                            .width(150.0)
                                            .show_ui(ui, |ui| {
                                                for (opt, text) in [
                                                    (MicFilterMode::Off, "Off"),
                                                    (MicFilterMode::CleanVoice, "Clean Voice"),
                                                    (MicFilterMode::NoiseGate, "Noise Gate"),
                                                    (MicFilterMode::Rnnoise, "RNNoise"),
                                                    (MicFilterMode::NvidiaBroadcast, "NVIDIA Broadcast"),
                                                ] {
                                                    if ui.selectable_value(&mut a.mic_filter_mode, opt, text).changed() {
                                                        *changed = true;
                                                    }
                                                }
                                            });
                                    });
                                }
                            }

                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if secondary_button(ui, Some(Icon::Refresh), "Reset to Global").clicked() {
                                        profile.reset_to_global();
                                        *changed = true;
                                    }
                                });
                            });
                        }
                    });
            }
        }
        if tracker_toggled {
            coord.settings.valorant_tracker_enabled = tracker_enabled;
            if !tracker_enabled {
                coord.live_tracker = None;
                coord.tracker_overlay_visible = false;
            }
            coord.sync_tracker_overlay_now();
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
                    .hint_text("Executable (e.g. EscapeFromTarkov.exe)")
                    .desired_width(240.0),
            );
            if primary_button(ui, None, "Add").clicked() {
                let name = state.custom_game_name.trim().to_string();
                let exe = state.custom_game_exe.trim().to_string();
                if !name.is_empty() && !exe.is_empty() {
                    let id = name
                        .to_ascii_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect::<String>();
                    if !coord.settings.game_profiles.iter().any(|p| p.id == id) {
                        coord.settings.game_profiles.insert(
                            0,
                            GameProfile {
                                id,
                                name,
                                exe_names: vec![exe],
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
            if secondary_button(ui, Some(Icon::Refresh), "Scan Open Windows").clicked() {
                state.scanned_windows = list_capturable_windows()
                    .into_iter()
                    .filter(|w| {
                        !w.exe_name.eq_ignore_ascii_case("upscale.exe")
                            && !w.exe_name.eq_ignore_ascii_case("explorer.exe")
                    })
                    .map(|w| (w.title, w.exe_name))
                    .collect();
            }
            ui.label(
                RichText::new("Pick any currently running game window to fill in automatically")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        });

        if !state.scanned_windows.is_empty() {
            ui.add_space(8.0);
            let mut picked: Option<(String, String)> = None;
            for (title, exe) in &state.scanned_windows {
                ui.horizontal(|ui| {
                    let label = format!("{} ({})", title, exe);
                    if secondary_button(ui, None, &label).clicked() {
                        picked = Some((title.clone(), exe.clone()));
                    }
                });
                ui.add_space(4.0);
            }
            if let Some((title, exe)) = picked {
                state.custom_game_name = title;
                state.custom_game_exe = exe;
            }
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
                let active = coord.settings.video.quality_preset == preset;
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
                    coord.settings.video.quality_preset = preset;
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
                    .selected_text(resolution_label(coord.settings.video.resolution))
                    .show_ui(ui, |ui| {
                        for opt in [
                            ResolutionOption::Native,
                            ResolutionOption::P1440,
                            ResolutionOption::P1080,
                            ResolutionOption::P720,
                        ] {
                            *changed |= ui
                                .selectable_value(
                                    &mut coord.settings.video.resolution,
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
                    let active = coord.settings.video.fps == fps;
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
                        coord.settings.video.fps = fps;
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
            &mut coord.settings.video.auto_stretch_16_9,
        );
        divider(ui);
        *changed |= setting_toggle_row(
            ui,
            "Capture Mouse Cursor",
            "Show cursor in buy menus and lobby captures",
            &mut coord.settings.video.capture_cursor,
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
                        if state.show_advanced_encoder {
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
                            RichText::new(coord.settings.video.codec.label())
                                .monospace()
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    });
                })
                .response
                .interact(Sense::click());
            if header_resp.clicked() {
                state.show_advanced_encoder = !state.show_advanced_encoder;
            }

            if state.show_advanced_encoder {
                ui.add_space(12.0);
                divider(ui);
                setting_row(
                    ui,
                    "Video Encoder",
                    "NVENC H.264 or HEVC is recommended for fast playback and Discord sharing",
                    |ui| {
                        egui::ComboBox::from_id_salt("codec_combo")
                            .selected_text(coord.settings.video.codec.label())
                            .show_ui(ui, |ui| {
                                for codec in [
                                    VideoCodec::NvencH264,
                                    VideoCodec::NvencHevc,
                                    VideoCodec::NvencAv1,
                                    VideoCodec::X264,
                                ] {
                                    *changed |= ui
                                        .selectable_value(
                                            &mut coord.settings.video.codec,
                                            codec,
                                            codec.label(),
                                        )
                                        .changed();
                                }
                            });
                    },
                );
                divider(ui);
                setting_row(
                    ui,
                    "Rate Control",
                    "CQP dynamically scales bitrate on fast flicks; CBR keeps constant size",
                    |ui| {
                        *changed |= ui
                            .radio_value(
                                &mut coord.settings.video.rate_control,
                                RateControlMode::Cbr,
                                "CBR",
                            )
                            .changed();
                        *changed |= ui
                            .radio_value(
                                &mut coord.settings.video.rate_control,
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
                            .selected_text(&coord.settings.video.nvenc_preset)
                            .show_ui(ui, |ui| {
                                for p in ["p3", "p4", "p5", "p6", "p7"] {
                                    *changed |= ui
                                        .selectable_value(
                                            &mut coord.settings.video.nvenc_preset,
                                            p.to_string(),
                                            p,
                                        )
                                        .changed();
                                }
                            });
                    },
                );

                if coord.settings.video.quality_preset == QualityPreset::Custom {
                    divider(ui);
                    if coord.settings.video.rate_control == RateControlMode::Cqp {
                        setting_row(
                            ui,
                            "Custom CQP",
                            "Lower values yield sharper image quality (16-22 recommended)",
                            |ui| {
                                *changed |= ui
                                    .add(egui::Slider::new(
                                        &mut coord.settings.video.custom_cqp,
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
                                        &mut coord.settings.video.custom_bitrate_kbps,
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

fn draw_audio_tab(ui: &mut Ui, coord: &mut Coordinator, changed: &mut bool) {
    page_heading(
        ui,
        "Audio Tracks",
        "Isolate Valorant audio from background music and record your mic separately",
    );

    section_card(ui, "Audio Capture Mode", |ui| {
        let modes = [
            (
                AudioCaptureMode::GameOnly,
                "Game Audio Only",
                "Captures only Valorant process audio; excludes Discord, browsers, and music",
            ),
            (
                AudioCaptureMode::GameAndDiscord,
                "Game + Discord",
                "Captures Valorant and Discord voice chat without browser or music audio",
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
            let active = coord.settings.audio.capture_mode == mode;
            if mode_radio_card(ui, active, title, desc).clicked() {
                coord.settings.audio.capture_mode = mode;
                coord.settings.audio.capture_game_audio_only = mode != AudioCaptureMode::AllDesktop;
                *changed = true;
            }
        }
    });

    section_card(ui, "Microphone", |ui| {
        *changed |= setting_toggle_row(
            ui,
            "Record Microphone (Separate Track)",
            "Saves microphone audio to its own AAC track alongside the combined mix",
            &mut coord.settings.audio.record_microphone,
        );

        if coord.settings.audio.record_microphone {
            divider(ui);
            setting_row(ui, "Microphone Device", "Select input device", |ui| {
                if icon_square_button(ui, Icon::Refresh, TEXT_SECONDARY, "Refresh audio devices")
                    .clicked()
                {
                    coord.refresh_capabilities();
                }
                let current_name = coord
                    .settings
                    .audio
                    .mic_device_id
                    .as_ref()
                    .and_then(|id| {
                        coord
                            .capabilities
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
                                coord.settings.audio.mic_device_id.is_none(),
                                "System Default",
                            )
                            .clicked()
                        {
                            coord.settings.audio.mic_device_id = None;
                            *changed = true;
                        }
                        for dev in &coord.capabilities.mic_devices {
                            let is_sel = coord.settings.audio.mic_device_id.as_deref()
                                == Some(dev.id.as_str());
                            if ui.selectable_label(is_sel, &dev.name).clicked() {
                                coord.settings.audio.mic_device_id = Some(dev.id.clone());
                                *changed = true;
                            }
                        }
                    });
            });
            divider(ui);
            setting_row(
                ui,
                "Mic Noise Filter",
                coord.settings.audio.mic_filter_mode.description(),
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
                        .selected_text(coord.settings.audio.mic_filter_mode.label())
                        .show_ui(ui, |ui| {
                            for mode in modes {
                                let is_sel = coord.settings.audio.mic_filter_mode == mode;
                                if ui.selectable_label(is_sel, mode.label()).clicked() {
                                    coord.settings.audio.mic_filter_mode = mode;
                                    coord.settings.audio.mic_noise_suppression =
                                        mode != MicFilterMode::Off;
                                    *changed = true;
                                }
                            }
                        });
                },
            );
            if coord.settings.audio.mic_filter_mode != MicFilterMode::Off {
                divider(ui);
                setting_row(
                    ui,
                    "Noise Floor Threshold",
                    "Lower (e.g. -45 dB) if soft words get cut; higher (e.g. -30 dB) for loud keyboards/fans",
                    |ui| {
                        *changed |= ui
                            .add(
                                egui::Slider::new(
                                    &mut coord.settings.audio.mic_gate_threshold_db,
                                    -60..=-18,
                                )
                                .suffix(" dB"),
                            )
                            .changed();
                    },
                );
                divider(ui);
                let mf = &coord.capabilities.mic_filters;
                let (status_label, status_color, status_desc) = if mf.nvafx_available {
                    (
                        "RTX AI + RNNoise Ready",
                        SEMANTIC_POS,
                        "OBS obs-filters plugin & NVIDIA Broadcast RTX Audio Effects detected",
                    )
                } else if mf.rnnoise_available {
                    (
                        "RNNoise AI + Expander Ready",
                        SEMANTIC_POS,
                        "OBS obs-filters plugin loaded with RNNoise AI & Expander/Gate",
                    )
                } else if mf.obs_filters_loaded {
                    (
                        "Expander / Gate Ready",
                        PIN_GOLD,
                        "OBS obs-filters loaded (RNNoise unavailable on this build)",
                    )
                } else {
                    (
                        "OBS Filter Plugin Missing",
                        SIGNAL_REC,
                        "obs-filters.dll not found — reinstall or update via Upscale-Setup.exe to enable AI noise suppression",
                    )
                };
                setting_row(ui, "Filter Engine Status", status_desc, |ui| {
                    ui.label(
                        RichText::new(status_label)
                            .font(font_semibold(12.0))
                            .color(status_color),
                    );
                });
            }
        }
    });

    section_card(ui, "Input Levels", |ui| {
        setting_row(ui, "Game Volume", "Default is 100%", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut coord.settings.audio.game_volume_pct, 0..=150)
                        .suffix("%"),
                )
                .changed();
        });
        divider(ui);
        setting_row(ui, "Microphone Volume", "Adjust voice recording gain", |ui| {
            *changed |= ui
                .add(
                    egui::Slider::new(&mut coord.settings.audio.mic_volume_pct, 0..=150)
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
        ui.horizontal(|ui| {
            let mut dir_str = coord
                .settings
                .storage
                .recordings_dir
                .to_string_lossy()
                .to_string();
            if ui
                .add(egui::TextEdit::singleline(&mut dir_str).desired_width(420.0))
                .changed()
            {
                coord.settings.storage.recordings_dir = dir_str.into();
                *changed = true;
            }
            if secondary_button(ui, Some(Icon::Folder), "Open Folder").clicked() {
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
        divider(ui);
        if setting_toggle_row(
            ui,
            "Valorant Live Tracker",
            "Master switch: disable to hide the Tracker tab and turn off all Valorant tracker overlays",
            &mut coord.settings.valorant_tracker_enabled,
        ) {
            *changed = true;
            if !coord.settings.valorant_tracker_enabled {
                coord.live_tracker = None;
                coord.tracker_overlay_visible = false;
            }
            coord.sync_tracker_overlay_now();
        }
        if coord.settings.valorant_tracker_enabled {
            divider(ui);
            if setting_toggle_row(
                ui,
                "In-Game Tracker Overlay",
                "In-game ranks, RR, and round timeline overlay",
                &mut coord.settings.tracker_overlay_enabled,
            ) {
                *changed = true;
                if !coord.settings.tracker_overlay_enabled {
                    coord.tracker_overlay_visible = false;
                }
                coord.sync_tracker_overlay_now();
            }
            if coord.settings.tracker_overlay_enabled {
                divider(ui);
                if setting_toggle_row(
                    ui,
                    "Hold TAB Timeline",
                    "Show round timeline bar under scoreboard while holding TAB",
                    &mut coord.settings.tracker_hold_tab,
                ) {
                    *changed = true;
                    coord.sync_tracker_overlay_now();
                }
                divider(ui);
                *changed |= setting_toggle_row(
                    ui,
                    "Auto-Show in Agent Select",
                    "Reveal lobby ranks during Agent Select",
                    &mut coord.settings.tracker_auto_show,
                );
            }
        }
    });

    section_card(ui, "FFmpeg Clipper", |ui| {
        ui.horizontal(|ui| {
            if let Some(p) = &coord.ffmpeg_path {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("FFmpeg Ready")
                            .font(font_semibold(13.5))
                            .color(SEMANTIC_POS),
                    );
                    ui.label(
                        RichText::new(p.to_string_lossy().as_ref())
                            .monospace()
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
            } else {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("FFmpeg Not Installed")
                            .font(font_semibold(13.5))
                            .color(SIGNAL_REC),
                    );
                    ui.label(
                        RichText::new("Required for lossless MP4 clip export and auto-remuxing")
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if coord.ffmpeg_downloading {
                        ui.label(
                            RichText::new("Downloading...")
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                        );
                    } else if primary_button(ui, Some(Icon::Download), "Install FFmpeg").clicked() {
                        coord.start_ffmpeg_download();
                    }
                });
            }
        });
    });
}

fn draw_about_tab(ui: &mut Ui, coord: &Coordinator) {
    page_heading(ui, "About", "Upscale desktop recorder & tracker");

    section_card(ui, "Application", |ui| {
        setting_row(ui, "Version", "Auto-updates via GitHub Releases", |ui| {
            let status_txt = match &coord.update_state {
                crate::updater::UpdateState::Error(err) => {
                    format!("v{} · Update error: {}", APP_VERSION, err)
                }
                crate::updater::UpdateState::UpToDate => format!("v{} · Up to date", APP_VERSION),
                _ => format!("v{}", APP_VERSION),
            };
            let status_col = if matches!(coord.update_state, crate::updater::UpdateState::Error(_))
            {
                SIGNAL_REC
            } else {
                SEMANTIC_POS
            };
            ui.label(RichText::new(status_txt).monospace().size(13.0).color(status_col));
        });
        divider(ui);
        setting_row(ui, "Encoders & Tools", "Detected hardware & media tools", |ui| {
            let nvenc_count = coord
                .capabilities
                .video_encoders
                .iter()
                .filter(|e| e.hardware)
                .count();
            let ffmpeg_state = if coord.ffmpeg_path.is_some() {
                "FFmpeg Ready"
            } else {
                "FFmpeg Missing"
            };
            ui.label(
                RichText::new(format!("{} HW encoders · {}", nvenc_count, ffmpeg_state))
                    .monospace()
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
        });
        divider(ui);
        setting_row(ui, "Repository", "Source code & releases", |ui| {
            ui.hyperlink_to(
                RichText::new("ynglav13/Upscale")
                    .size(13.0)
                    .color(ACCENT_CRIMSON),
                "https://github.com/ynglav13/Upscale",
            );
        });
        divider(ui);
        setting_row(ui, "App Data", "Database, settings.toml, logs", |ui| {
            if secondary_button(ui, Some(Icon::Folder), "Open Folder").clicked() {
                open_in_explorer(&app_config::app_data_dir());
            }
        });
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
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *current = target;
    }

    let bg = if active {
        BG_RAISED
    } else if resp.hovered() {
        BG_HOVER
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg != Color32::TRANSPARENT {
        p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    }
    if active {
        p.rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL),
            Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
            egui::StrokeKind::Inside,
        );
        p.line_segment(
            [
                Pos2::new(rect.left() + 1.5, rect.top() + 8.0),
                Pos2::new(rect.left() + 1.5, rect.bottom() - 8.0),
            ],
            Stroke::new(3.0, ACCENT_CRIMSON),
        );
    }

    let icon_col = if active { ACCENT_CRIMSON } else { TEXT_MUTED };
    let text_col = if active {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    let icon_rect =
        Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), vec2(16.0, 16.0));
    paint_icon(p, icon_rect, icon, icon_col);

    let galley = p.layout_no_wrap(label.to_string(), font_semibold(14.0), text_col);
    p.galley(
        Pos2::new(rect.left() + 38.0, rect.center().y - galley.size().y * 0.5),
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
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(label)
                        .font(font_semibold(13.5))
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
            .font(font_semibold(22.0))
            .color(TEXT_PRIMARY),
    );
    if !subtitle.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(subtitle).size(13.0).color(TEXT_MUTED));
    }
    ui.add_space(22.0);
}

fn section_card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.label(
        RichText::new(title.to_ascii_uppercase())
            .font(font_semibold(11.5))
            .color(TEXT_MUTED),
    );
    ui.add_space(8.0);
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(20, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(20.0);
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
