pub mod clipper;
pub mod highlights;
pub mod storage;

pub use clipper::{
    ClipExportOptions, VerticalMode, cleanup_orphaned_converting_files, compile_highlight_reel,
    compile_highlight_reel_with_options, convert_to_compact_mp4, cut_clip_accurate,
    cut_clip_stream_copy, cut_clip_with_options, download_ffmpeg_async, download_ffmpeg_blocking,
    find_ffmpeg_exe, probe_video_codec, remux_to_mp4, repair_video_to_clean_mp4, tools_dir,
    verify_video_playable,
};
pub use highlights::{
    AnalyzedMatch, HighlightClipRange, analyze_match_details, analyze_match_details_with_t0,
    build_merged_highlight_ranges,
};
pub use storage::{enforce_storage_quota, enforce_storage_quota_bytes, total_recordings_bytes};

pub fn version_tag() -> &'static str {
    "media-manager-0.1"
}
