pub mod db;
pub mod settings;

pub use db::{ClipRecord, Database, HighlightEventRecord, HighlightKind, MatchRecord};
pub use settings::{
    AppLanguage, AppSettings, AudioCaptureMode, AudioSettings, CaptureMode, EnabledGameModes,
    GameProfile, HotkeySettings, MicFilterMode, QualityPreset, RateControlMode, ResolutionOption,
    StorageSettings, VideoCodec, VideoSettings, YouTubePrivacy, YouTubeStreamSettings,
    YouTubeVodEntry, default_game_profiles, is_non_game_process,
};

use std::path::PathBuf;

pub fn app_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("Upscale");
    }
    directories::BaseDirs::new()
        .map(|d| d.data_local_dir().join("Upscale"))
        .unwrap_or_else(|| PathBuf::from(".upscale"))
}

pub fn default_recordings_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.video_dir().map(|v| v.join("Upscale")))
        .unwrap_or_else(|| app_data_dir().join("Recordings"))
}
