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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MicFilterMode {
    Off,
    CleanVoice,
    NoiseGate,
    Rnnoise,
    NvidiaBroadcast,
}

impl MicFilterMode {
    pub fn label(&self) -> &'static str {
        match self {
            MicFilterMode::Off => "Off (Raw Mic)",
            MicFilterMode::CleanVoice => "AI Clean Voice (RNNoise + Expander)",
            MicFilterMode::NoiseGate => "Noise Gate + Compressor (No AI)",
            MicFilterMode::Rnnoise => "RNNoise AI + Noise Gate (Strong)",
            MicFilterMode::NvidiaBroadcast => "NVIDIA Broadcast RTX AI",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            MicFilterMode::Off => {
                "No OBS filters — recommended if you already use NVIDIA Broadcast, Krisp, or Sonar"
            }
            MicFilterMode::CleanVoice => {
                "AI noise removal (RTX AI or RNNoise) + smooth expander & limiter — removes fan/static even while speaking"
            }
            MicFilterMode::NoiseGate => {
                "Pure non-AI gate + compressor — cuts mic between sentences without AI voice processing"
            }
            MicFilterMode::Rnnoise => {
                "Maximum suppression for loud rooms/keyboards: RNNoise AI + hard Noise Gate + Limiter"
            }
            MicFilterMode::NvidiaBroadcast => {
                "Uses NVIDIA RTX Audio Effects SDK if installed (auto-falls back to RNNoise AI + Expander)"
            }
        }
    }
}

fn default_mic_filter_mode() -> MicFilterMode {
    MicFilterMode::CleanVoice
}

fn default_mic_gate_threshold_db() -> i32 {
    -36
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
    #[serde(default = "default_mic_filter_mode")]
    pub mic_filter_mode: MicFilterMode,
    #[serde(default = "default_mic_gate_threshold_db")]
    pub mic_gate_threshold_db: i32,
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
            mic_filter_mode: default_mic_filter_mode(),
            mic_gate_threshold_db: default_mic_gate_threshold_db(),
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
    #[serde(default = "default_toggle_tracker_key")]
    pub toggle_tracker_key: String,
}

fn default_toggle_hud_key() -> String {
    "Alt+X".to_string()
}

fn default_toggle_tracker_key() -> String {
    "Alt+T".to_string()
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
            toggle_tracker_key: default_toggle_tracker_key(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameProfile {
    pub id: String,
    pub name: String,
    pub exe_names: Vec<String>,
    #[serde(default)]
    pub title_keywords: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_record: bool,
    #[serde(default)]
    pub is_custom: bool,
    /// When true, this game inherits live Global Capture/Video/Audio settings automatically.
    #[serde(default = "default_true")]
    pub use_global_settings: bool,
    #[serde(default)]
    pub capture_mode_override: Option<CaptureMode>,
    #[serde(default)]
    pub video_override: Option<VideoSettings>,
    #[serde(default)]
    pub audio_override: Option<AudioSettings>,
    // Legacy v0.5.0 fields kept for backward-compatible TOML loading
    #[serde(default)]
    pub resolution_override: Option<ResolutionOption>,
    #[serde(default)]
    pub fps_override: Option<u32>,
    #[serde(default)]
    pub auto_stretch_16_9_override: Option<bool>,
}

impl GameProfile {
    pub fn builtin(
        id: &str,
        name: &str,
        exe_names: &[&str],
        title_keywords: &[&str],
        auto_record: bool,
    ) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            exe_names: exe_names.iter().map(|s| s.to_string()).collect(),
            title_keywords: title_keywords.iter().map(|s| s.to_string()).collect(),
            auto_record,
            is_custom: false,
            use_global_settings: true,
            capture_mode_override: None,
            video_override: None,
            audio_override: None,
            resolution_override: None,
            fps_override: None,
            auto_stretch_16_9_override: None,
        }
    }

    pub fn has_custom_profile(&self) -> bool {
        !self.use_global_settings
    }

    /// Seeds custom profile fields from current Global settings when switching to Custom mode.
    pub fn ensure_custom_seeded(&mut self, global_capture: CaptureMode, global_video: &VideoSettings, global_audio: &AudioSettings) {
        self.use_global_settings = false;
        if self.capture_mode_override.is_none() {
            self.capture_mode_override = Some(global_capture);
        }
        if self.video_override.is_none() {
            let mut v = global_video.clone();
            if let Some(res) = self.resolution_override {
                v.resolution = res;
            }
            if let Some(fps) = self.fps_override {
                v.fps = fps;
            }
            if let Some(st) = self.auto_stretch_16_9_override {
                v.auto_stretch_16_9 = st;
            }
            self.video_override = Some(v);
        }
        if self.audio_override.is_none() {
            self.audio_override = Some(global_audio.clone());
        }
    }

    pub fn reset_to_global(&mut self) {
        self.use_global_settings = true;
        self.capture_mode_override = None;
        self.video_override = None;
        self.audio_override = None;
        self.resolution_override = None;
        self.fps_override = None;
        self.auto_stretch_16_9_override = None;
    }

    pub fn matches_window(&self, exe_name: &str, title: &str) -> bool {
        if self
            .exe_names
            .iter()
            .any(|e| !e.is_empty() && exe_name.eq_ignore_ascii_case(e))
        {
            return true;
        }
        if is_non_game_process(exe_name) {
            return false;
        }
        // Only fall back to window-title matching when the profile has no exe_names
        // or the process is a shared runtime (e.g. javaw.exe / java.exe for Minecraft).
        let allow_title_fallback = self.exe_names.is_empty()
            || exe_name.eq_ignore_ascii_case("javaw.exe")
            || exe_name.eq_ignore_ascii_case("java.exe");
        if !allow_title_fallback {
            return false;
        }
        let lower_title = title.to_ascii_lowercase();
        self.title_keywords
            .iter()
            .any(|kw| !kw.is_empty() && lower_title.contains(&kw.to_ascii_lowercase()))
    }
}

/// Processes that must never be auto-recorded via window-title keyword matching
/// (browsers watching YouTube/Twitch, chat apps, media players, game launchers, editors).
pub fn is_non_game_process(exe_name: &str) -> bool {
    const EXCLUDED: &[&str] = &[
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "opera_gx.exe",
        "vivaldi.exe",
        "arc.exe",
        "zen.exe",
        "coccoc.exe",
        "browser.exe",
        "waterfox.exe",
        "librewolf.exe",
        "discord.exe",
        "discordptb.exe",
        "discordcanary.exe",
        "vlc.exe",
        "mpv.exe",
        "potplayermini64.exe",
        "potplayermini.exe",
        "wmplayer.exe",
        "video.ui.exe",
        "explorer.exe",
        "upscale.exe",
        "obs64.exe",
        "steam.exe",
        "steamwebhelper.exe",
        "epicgameslauncher.exe",
        "riotclientux.exe",
        "riotclientservices.exe",
        "code.exe",
        "telegram.exe",
        "zalo.exe",
    ];
    EXCLUDED.iter().any(|e| exe_name.eq_ignore_ascii_case(e))
}

pub fn default_game_profiles() -> Vec<GameProfile> {
    vec![
        GameProfile::builtin(
            "valorant",
            "Valorant",
            &["VALORANT-Win64-Shipping.exe"],
            &["VALORANT"],
            true,
        ),
        GameProfile::builtin(
            "ready_or_not",
            "Ready or Not",
            &[
                "ReadyOrNot-Win64-Shipping.exe",
                "ReadyOrNotSteam-Win64-Shipping.exe",
                "ReadyOrNot.exe",
            ],
            &["Ready Or Not", "Ready or Not"],
            true,
        ),
        GameProfile::builtin("cs2", "Counter-Strike 2", &["cs2.exe"], &["Counter-Strike 2"], true),
        GameProfile::builtin(
            "league_of_legends",
            "League of Legends",
            &["League of Legends.exe"],
            &[],
            true,
        ),
        GameProfile::builtin("dota2", "Dota 2", &["dota2.exe"], &[], true),
        GameProfile::builtin(
            "apex_legends",
            "Apex Legends",
            &["r5apex.exe", "r5apex_dx12.exe"],
            &[],
            true,
        ),
        GameProfile::builtin("pubg", "PUBG: BATTLEGROUNDS", &["TslGame.exe"], &[], true),
        GameProfile::builtin(
            "fortnite",
            "Fortnite",
            &["FortniteClient-Win64-Shipping.exe"],
            &[],
            true,
        ),
        GameProfile::builtin("overwatch2", "Overwatch 2", &["Overwatch.exe"], &[], true),
        GameProfile::builtin(
            "marvel_rivals",
            "Marvel Rivals",
            &["Marvel-Win64-Shipping.exe"],
            &[],
            true,
        ),
        GameProfile::builtin(
            "delta_force",
            "Delta Force",
            &["DeltaForceClient-Win64-Shipping.exe"],
            &[],
            true,
        ),
        GameProfile::builtin(
            "r6_siege",
            "Rainbow Six Siege",
            &["RainbowSix.exe", "RainbowSix_Vulkan.exe", "RainbowSix_DX12.exe"],
            &[],
            true,
        ),
        GameProfile::builtin(
            "gta5",
            "GTA V / FiveM",
            &["GTA5.exe", "FiveM_GTAProcess.exe"],
            &[],
            true,
        ),
        GameProfile::builtin(
            "minecraft",
            "Minecraft",
            &["Minecraft.Windows.exe"],
            &["Minecraft"],
            false,
        ),
        GameProfile::builtin("elden_ring", "Elden Ring", &["eldenring.exe"], &[], true),
        GameProfile::builtin(
            "genshin_impact",
            "Genshin Impact",
            &["GenshinImpact.exe", "YuanShen.exe"],
            &[],
            true,
        ),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum YouTubePrivacy {
    Unlisted,
    Private,
    Public,
}

impl YouTubePrivacy {
    pub fn api_str(&self) -> &'static str {
        match self {
            YouTubePrivacy::Unlisted => "unlisted",
            YouTubePrivacy::Private => "private",
            YouTubePrivacy::Public => "public",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            YouTubePrivacy::Unlisted => "Unlisted",
            YouTubePrivacy::Private => "Private",
            YouTubePrivacy::Public => "Public",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct YouTubeVodEntry {
    pub title: String,
    pub url: String,
    pub created_at_ms: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct YouTubeStreamSettings {
    /// Master on/off toggle: when enabled, recordings stream live to YouTube RTMP (0 GB local disk).
    pub enabled: bool,
    /// YouTube ingest server URL (default: rtmp://a.rtmp.youtube.com/live2).
    pub rtmp_url: String,
    /// Manual YouTube Studio Stream Key (fallback when Google OAuth is not connected).
    pub stream_key: String,
    /// Constant bitrate in kbps for YouTube RTMP (default: 6000 kbps for 1080p60).
    pub bitrate_kbps: u32,
    /// Default privacy for auto-created YouTube Live broadcasts.
    pub privacy: YouTubePrivacy,
    /// When true, stream uses the same Resolution, FPS, Codec & NVENC preset as Recording settings.
    pub sync_encoder_with_recording: bool,
    /// Custom stream resolution (used when sync_encoder_with_recording is false).
    pub stream_resolution: ResolutionOption,
    /// Custom stream FPS (used when sync_encoder_with_recording is false).
    pub stream_fps: u32,
    /// Custom stream codec (used when sync_encoder_with_recording is false).
    pub stream_codec: VideoCodec,
    /// Custom stream NVENC preset (used when sync_encoder_with_recording is false).
    pub stream_nvenc_preset: String,
    /// Google OAuth 2.0 tokens for 1-click Auto-Broadcast, Auto-Title & Auto-Chapters.
    pub oauth_access_token: String,
    pub oauth_refresh_token: String,
    pub oauth_expires_at_epoch: i64,
    pub oauth_channel_title: String,
    /// Optional user-provided Google OAuth Desktop Client ID / Secret override.
    pub custom_oauth_client_id: String,
    pub custom_oauth_client_secret: String,
    /// Recent finished YouTube Live VODs (newest first, capped at 25).
    pub recent_vods: Vec<YouTubeVodEntry>,
}

impl YouTubeStreamSettings {
    pub fn is_oauth_connected(&self) -> bool {
        !self.oauth_refresh_token.trim().is_empty() || !self.oauth_access_token.trim().is_empty()
    }
}

impl Default for YouTubeStreamSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            rtmp_url: "rtmp://a.rtmp.youtube.com/live2".to_string(),
            stream_key: String::new(),
            bitrate_kbps: 6000,
            privacy: YouTubePrivacy::Unlisted,
            sync_encoder_with_recording: true,
            stream_resolution: ResolutionOption::P1080,
            stream_fps: 60,
            stream_codec: VideoCodec::NvencH264,
            stream_nvenc_preset: "p4".to_string(),
            oauth_access_token: String::new(),
            oauth_refresh_token: String::new(),
            oauth_expires_at_epoch: 0,
            oauth_channel_title: String::new(),
            custom_oauth_client_id: String::new(),
            custom_oauth_client_secret: String::new(),
            recent_vods: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppLanguage {
    #[default]
    En,
    Vi,
}

impl AppLanguage {
    pub fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Vi => "Tiếng Việt",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub capture_mode: CaptureMode,
    pub stealth_in_game: bool,
    pub minimize_to_tray_on_close: bool,
    #[serde(default = "default_true")]
    pub auto_record_enabled: bool,
    #[serde(default = "default_true")]
    pub show_recording_hud: bool,
    #[serde(default = "default_true")]
    pub valorant_tracker_enabled: bool,
    #[serde(default = "default_true")]
    pub tracker_overlay_enabled: bool,
    #[serde(default = "default_true")]
    pub tracker_auto_show: bool,
    #[serde(default = "default_true")]
    pub tracker_hold_tab: bool,
    #[serde(default = "default_true")]
    pub toast_sound: bool,
    #[serde(default = "default_true")]
    pub discord_rpc_enabled: bool,
    #[serde(default = "default_discord_rpc_client_id")]
    pub discord_rpc_client_id: String,
    #[serde(default = "default_true")]
    pub auto_record_other_games: bool,
    #[serde(default = "default_game_profiles")]
    pub game_profiles: Vec<GameProfile>,
    #[serde(default)]
    pub update_manifest_url: String,
    #[serde(default)]
    pub last_seen_version: String,
    #[serde(default = "default_true")]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub manual_capture_screen: bool,
    #[serde(default = "default_true")]
    pub screen_record_countdown: bool,
    #[serde(default)]
    pub manual_capture_monitor_id: Option<String>,
    #[serde(default)]
    pub language: AppLanguage,
    #[serde(default)]
    pub youtube_stream: YouTubeStreamSettings,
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
            auto_record_enabled: true,
            show_recording_hud: false,
            valorant_tracker_enabled: true,
            tracker_overlay_enabled: true,
            tracker_auto_show: true,
            tracker_hold_tab: true,
            toast_sound: true,
            discord_rpc_enabled: true,
            discord_rpc_client_id: default_discord_rpc_client_id(),
            auto_record_other_games: true,
            game_profiles: default_game_profiles(),
            update_manifest_url: String::new(),
            last_seen_version: String::new(),
            onboarding_completed: false,
            manual_capture_screen: false,
            screen_record_countdown: true,
            manual_capture_monitor_id: None,
            language: AppLanguage::En,
            youtube_stream: YouTubeStreamSettings::default(),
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
            && let Ok(mut parsed) = toml::from_str::<AppSettings>(&content)
        {
            // Migrate legacy mic_noise_suppression=false configs that predate mic_filter_mode.
            if !content.contains("mic_filter_mode") && !parsed.audio.mic_noise_suppression {
                parsed.audio.mic_filter_mode = MicFilterMode::Off;
            }
            // Merge any newly added built-in game profiles without overwriting user toggles.
            for builtin in default_game_profiles() {
                if !parsed.game_profiles.iter().any(|p| p.id == builtin.id) {
                    if builtin.id == "valorant" {
                        parsed.game_profiles.insert(0, builtin);
                    } else {
                        parsed.game_profiles.push(builtin);
                    }
                }
            }
            // Migrate legacy v0.5.0 partial overrides into full custom profiles if present.
            for p in &mut parsed.game_profiles {
                if p.use_global_settings
                    && (p.resolution_override.is_some()
                        || p.fps_override.is_some()
                        || p.auto_stretch_16_9_override.is_some())
                {
                    p.use_global_settings = false;
                    p.ensure_custom_seeded(parsed.capture_mode, &parsed.video, &parsed.audio);
                }
            }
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

    /// Returns true if auto-record is enabled globally AND for the specified game profile.
    pub fn is_auto_record_enabled_for(&self, game_id: &str) -> bool {
        if !self.auto_record_enabled || self.capture_mode == CaptureMode::Manual {
            return false;
        }
        if game_id != "valorant" && !self.auto_record_other_games {
            return false;
        }
        self.game_profiles
            .iter()
            .find(|p| p.id == game_id)
            .map(|p| p.auto_record)
            .unwrap_or(true)
    }

    /// Returns a cloned `AppSettings` with any per-game overrides applied.
    /// Games with `use_global_settings = true` always inherit live Global settings immediately.
    pub fn effective_for_game(&self, game_id: &str) -> Self {
        let mut out = self.clone();
        if let Some(p) = self.game_profiles.iter().find(|p| p.id == game_id)
            && !p.use_global_settings
        {
            if let Some(cm) = p.capture_mode_override {
                out.capture_mode = cm;
            }
            if let Some(v) = &p.video_override {
                out.video = v.clone();
            } else {
                if let Some(res) = p.resolution_override {
                    out.video.resolution = res;
                }
                if let Some(fps) = p.fps_override {
                    out.video.fps = fps;
                }
                if let Some(stretch) = p.auto_stretch_16_9_override {
                    out.video.auto_stretch_16_9 = stretch;
                }
            }
            if let Some(a) = &p.audio_override {
                out.audio = a.clone();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_toml_deserializes_with_defaults() {
        let toml_str = r#"
capture_mode = "FullMatch"
stealth_in_game = true
minimize_to_tray_on_close = true

[video]
resolution = "P1080"
fps = 60
codec = "NvencAv1"
quality_preset = "High"
rate_control = "Cqp"
custom_cqp = 19
custom_bitrate_kbps = 35000
nvenc_preset = "p5"
auto_stretch_16_9 = true
capture_cursor = false

[audio]
capture_mode = "GameAndDiscord"
record_microphone = true
mic_noise_suppression = true
game_volume_pct = 100
mic_volume_pct = 100
audio_bitrate_kbps = 192

[modes]
competitive = true
premier = true
unrated = true
swiftplay = true
spike_rush = true
deathmatch = true
team_deathmatch = true
custom = true
shooting_range = false

[storage]
recordings_dir = "C:\\Videos"
max_storage_gb = 60.0
auto_cleanup = true
highlight_lead_in_sec = 2.5
highlight_lead_out_sec = 1.5
merge_gap_sec = 1.5

[hotkeys]
bookmark_key = "F9"
manual_toggle_key = "F10"
"#;
        let parsed: AppSettings = toml::from_str(toml_str).unwrap();
        assert_eq!(parsed.audio.mic_filter_mode, MicFilterMode::CleanVoice);
        assert_eq!(parsed.audio.mic_gate_threshold_db, -36);
        assert!(parsed.tracker_overlay_enabled);
        assert!(parsed.tracker_auto_show);
        assert!(parsed.tracker_hold_tab);
        assert_eq!(parsed.hotkeys.toggle_tracker_key, "Alt+T");
    }

    #[test]
    fn browser_youtube_never_matches_game_profile() {
        let profiles = default_game_profiles();
        let mc = profiles.iter().find(|p| p.id == "minecraft").unwrap();
        let val = profiles.iter().find(|p| p.id == "valorant").unwrap();
        assert!(!mc.matches_window("chrome.exe", "Minecraft 100 Days - YouTube - Google Chrome"));
        assert!(!mc.matches_window("msedge.exe", "Minecraft Survival - YouTube - Microsoft Edge"));
        assert!(!val.matches_window("chrome.exe", "VALORANT Highlights - YouTube"));
        assert!(mc.matches_window("javaw.exe", "Minecraft* 1.21.4"));
        assert!(mc.matches_window("Minecraft.Windows.exe", "Minecraft"));
        assert!(val.matches_window("VALORANT-Win64-Shipping.exe", "VALORANT  "));
    }
}
