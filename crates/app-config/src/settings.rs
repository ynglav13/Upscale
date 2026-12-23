use crate::{app_data_dir, default_recordings_dir};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureMode {
    FullMatch,
    HighlightsOnly,
    InstantReplay,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionOption {
    Native,
    P1440,
    P1080,
    P720,
}

impl ResolutionOption {
    pub fn dimensions(&self, native_w: u32, native_h: u32) -> (u32, u32) {
        match self {
            ResolutionOption::Native => (native_w.max(640), native_h.max(360)),
            ResolutionOption::P1440 => (2560, 1440),
            ResolutionOption::P1080 => (1920, 1080),
            ResolutionOption::P720 => (1280, 720),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ResolutionOption::Native => "Native (Monitor)",
            ResolutionOption::P1440 => "1440p (2560x1440)",
            ResolutionOption::P1080 => "1080p (1920x1080)",
            ResolutionOption::P720 => "720p (1280x720)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    NvencH264,
    NvencHevc,
    NvencAv1,
    X264,
}

impl VideoCodec {
    pub fn label(&self) -> &'static str {
        match self {
            VideoCodec::NvencH264 => "NVIDIA NVENC H.264",
            VideoCodec::NvencHevc => "NVIDIA NVENC HEVC",
            VideoCodec::NvencAv1 => "NVIDIA NVENC AV1",
            VideoCodec::X264 => "CPU x264 (Fallback)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    Low,
    Medium,
    High,
    Ultra,
    Custom,
}

impl QualityPreset {
    pub fn cqp_value(&self) -> u32 {
        match self {
            QualityPreset::Low => 26,
            QualityPreset::Medium => 22,
            QualityPreset::High => 19,
            QualityPreset::Ultra => 16,
            QualityPreset::Custom => 19,
        }
    }

    pub fn cbr_kbps(&self) -> u32 {
        match self {
            QualityPreset::Low => 12_000,
            QualityPreset::Medium => 20_000,
            QualityPreset::High => 35_000,
            QualityPreset::Ultra => 55_000,
            QualityPreset::Custom => 35_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RateControlMode {
    Cqp,
    Cbr,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoSettings {
    pub resolution: ResolutionOption,
    pub fps: u32,
    pub codec: VideoCodec,
    pub quality_preset: QualityPreset,
    pub rate_control: RateControlMode,
    pub custom_cqp: u32,
    pub custom_bitrate_kbps: u32,
    pub nvenc_preset: String,
    pub auto_stretch_16_9: bool,
    pub capture_cursor: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            resolution: ResolutionOption::P1080,
            fps: 60,
            codec: VideoCodec::NvencH264,
            quality_preset: QualityPreset::High,
            rate_control: RateControlMode::Cqp,
            custom_cqp: 19,
            custom_bitrate_kbps: 35_000,
            nvenc_preset: "p5".to_string(),
            auto_stretch_16_9: true,
            capture_cursor: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioCaptureMode {
    GameOnly,
    GameAndDiscord,
    AllDesktop,
}

fn default_audio_capture_mode() -> AudioCaptureMode {
    AudioCaptureMode::GameOnly
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSettings {
    #[serde(default = "default_audio_capture_mode")]
    pub capture_mode: AudioCaptureMode,
    #[serde(default = "default_true")]
    pub capture_game_audio_only: bool,
    pub record_microphone: bool,
    #[serde(default = "default_true")]
    pub mic_noise_suppression: bool,
    pub mic_device_id: Option<String>,
    pub game_volume_pct: u32,
    pub mic_volume_pct: u32,
    pub audio_bitrate_kbps: u32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            capture_mode: AudioCaptureMode::GameOnly,
            capture_game_audio_only: true,
            record_microphone: true,
            mic_noise_suppression: true,
            mic_device_id: None,
            game_volume_pct: 100,
            mic_volume_pct: 100,
            audio_bitrate_kbps: 192,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnabledGameModes {
    pub competitive: bool,
    pub premier: bool,
    pub unrated: bool,
    pub swiftplay: bool,
    pub spike_rush: bool,
    pub deathmatch: bool,
    pub team_deathmatch: bool,
    pub custom: bool,
    pub shooting_range: bool,
}

impl Default for EnabledGameModes {
    fn default() -> Self {
        Self {
            competitive: true,
            premier: true,
            unrated: true,
            swiftplay: true,
            spike_rush: true,
            deathmatch: true,
            team_deathmatch: true,
            custom: true,
            shooting_range: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageSettings {
    pub recordings_dir: PathBuf,
    pub max_storage_gb: f32,
    pub auto_cleanup: bool,
    #[serde(default = "default_true")]
    pub auto_convert_mp4: bool,
    #[serde(default = "default_true")]
    pub auto_export_highlight_reel: bool,
    #[serde(default = "default_true")]
    pub reel_crossfade: bool,
    #[serde(default = "default_replay_buffer_sec")]
    pub replay_buffer_sec: u32,
    #[serde(default)]
    pub discord_webhook_url: String,
    pub highlight_lead_in_sec: f32,
    pub highlight_lead_out_sec: f32,
    pub merge_gap_sec: f32,
}

fn default_true() -> bool {
    true
}

fn default_replay_buffer_sec() -> u32 {
    45
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            recordings_dir: default_recordings_dir(),
            max_storage_gb: 60.0,
            auto_cleanup: true,
            auto_convert_mp4: true,
            auto_export_highlight_reel: true,
            reel_crossfade: true,
            replay_buffer_sec: default_replay_buffer_sec(),
            discord_webhook_url: String::new(),
            highlight_lead_in_sec: 2.5,
            highlight_lead_out_sec: 1.5,
            merge_gap_sec: 1.5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeySettings {
    pub bookmark_key: String,
    pub manual_toggle_key: String,
    #[serde(default = "default_toggle_hud_key")]
    pub toggle_hud_key: String,
}

fn default_toggle_hud_key() -> String {
    "Alt+X".to_string()
}

fn default_discord_rpc_client_id() -> String {
    "1585286989903560827".to_string()
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            bookmark_key: "F9".to_string(),
            manual_toggle_key: "F10".to_string(),
            toggle_hud_key: default_toggle_hud_key(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub capture_mode: CaptureMode,
    pub stealth_in_game: bool,
    pub minimize_to_tray_on_close: bool,
    #[serde(default = "default_true")]
    pub show_recording_hud: bool,
    #[serde(default = "default_true")]
    pub toast_sound: bool,
    #[serde(default = "default_true")]
    pub discord_rpc_enabled: bool,
    #[serde(default = "default_discord_rpc_client_id")]
    pub discord_rpc_client_id: String,
    #[serde(default)]
    pub update_manifest_url: String,
    #[serde(default)]
    pub last_seen_version: String,
    pub video: VideoSettings,
    pub audio: AudioSettings,
    pub modes: EnabledGameModes,
    pub storage: StorageSettings,
    pub hotkeys: HotkeySettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            capture_mode: CaptureMode::FullMatch,
            stealth_in_game: true,
            minimize_to_tray_on_close: true,
            show_recording_hud: true,
            toast_sound: true,
            discord_rpc_enabled: true,
            discord_rpc_client_id: default_discord_rpc_client_id(),
            update_manifest_url: String::new(),
            last_seen_version: String::new(),
            video: VideoSettings::default(),
            audio: AudioSettings::default(),
            modes: EnabledGameModes::default(),
            storage: StorageSettings::default(),
            hotkeys: HotkeySettings::default(),
        }
    }
}

impl AppSettings {
    pub fn config_path() -> PathBuf {
        app_data_dir().join("settings.toml")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = std::fs::read_to_string(&path)
            && let Ok(parsed) = toml::from_str::<AppSettings>(&content)
        {
            return parsed;
        }
        let default = Self::default();
        let _ = default.save();
        default
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        std::fs::write(&path, content)?;
        Ok(())
    }
}
