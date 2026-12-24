pub mod client;
pub mod lockfile;
pub mod log_info;
pub mod models;
pub mod watcher;

pub use lockfile::{LockfileData, default_lockfile_path, read_lockfile};
pub use log_info::{
    ValorantLogInfo, default_shooter_log_path, find_match_t0_epoch_ms, find_match_t0_from_rounds,
    is_shooter_log_fresh, read_shooter_log_info,
};
pub use models::{
    LiveMatchPhase, LiveRoundOutcome, LiveTrackerPlayer, LiveTrackerSnapshot, MatchDetailsResponse,
    RoundEndReason, SessionLoopState, ValorantQueueMode, agent_display_name, map_display_name,
    rank_tier_name, rank_tier_rgb, rank_tier_short, weapon_display_name,
};
pub use watcher::{
    ActiveMatchContext, DetectorEvent, MatchSyncStatus, WakerCallback,
    fetch_match_details_once_blocking, is_valorant_window_present, probe_match_details_blocking,
    spawn_riot_watcher, spawn_riot_watcher_with_waker,
};

pub fn version_tag() -> &'static str {
    "riot-detector-0.1"
}
