use crate::highlights::HighlightClipRange;
use anyhow::{Result, anyhow};
use app_config::app_data_dir;
use std::collections::HashMap;
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(1);
static PATH_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

fn path_lock_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        raw.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}

fn path_mutex_for(path: &Path) -> Arc<Mutex<()>> {
    let map = PATH_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = path_lock_key(path);
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

fn unique_temp_mp4_path(output_mp4: &Path) -> PathBuf {
    let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
    let stem = output_mp4
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let file_name = format!("{}.converting.{}.{}.mp4", stem, std::process::id(), id);
    output_mp4.with_file_name(file_name)
}

fn silent_cmd(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

const FFMPEG_DOWNLOAD_URL: &str =
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";

pub fn tools_dir() -> PathBuf {
    app_data_dir().join("tools")
}

pub fn find_ffmpeg_exe() -> Option<PathBuf> {
    let managed = tools_dir().join("ffmpeg.exe");
    if managed.is_file() {
        return Some(managed);
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("ffmpeg.exe");
        if sibling.is_file() {
            return Some(sibling);
        }
    }

    if let Ok(path_var) = std::env::var("PATH") {
        for entry in std::env::split_paths(&path_var) {
            let candidate = entry.join("ffmpeg.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub fn cut_clip_stream_copy(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
    start_ms: i64,
    end_ms: i64,
) -> Result<()> {
    if end_ms <= start_ms {
        return Err(anyhow!("Invalid cut range"));
    }
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let start_sec = format!("{:.3}", (start_ms.max(0) as f64) / 1000.0);
    let dur_sec = format!("{:.3}", ((end_ms - start_ms) as f64) / 1000.0);

    let output = silent_cmd(ffmpeg_exe)
        .args([
            "-y",
            "-fflags",
            "+genpts",
            "-ss",
            &start_sec,
            "-i",
            input_path.to_string_lossy().as_ref(),
            "-t",
            &dur_sec,
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c",
            "copy",
            "-avoid_negative_ts",
            "make_zero",
            "-movflags",
            "+faststart",
            output_mp4.to_string_lossy().as_ref(),
        ])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("FFmpeg cut clip failed: {}", stderr));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalMode {
    #[default]
    BlurBackground,
    ZoomCrop,
}

#[derive(Debug, Clone, Copy)]
pub struct ClipExportOptions {
    pub include_game_audio: bool,
    pub include_discord_audio: bool,
    pub include_desktop_audio: bool,
    pub include_mic_audio: bool,
    pub game_gain: f32,
    pub discord_gain: f32,
    pub desktop_gain: f32,
    pub mic_gain: f32,
    pub vertical_9_16: bool,
    pub vertical_mode: VerticalMode,
    pub crossfade: bool,
    pub fast_cut: bool,
    pub target_size_mb: Option<f32>,
}

impl Default for ClipExportOptions {
    fn default() -> Self {
        Self {
            include_game_audio: true,
            include_discord_audio: true,
            include_desktop_audio: true,
            include_mic_audio: true,
            game_gain: 1.0,
            discord_gain: 1.0,
            desktop_gain: 1.0,
            mic_gain: 1.0,
            vertical_9_16: false,
            vertical_mode: VerticalMode::BlurBackground,
            crossfade: true,
            fast_cut: false,
            target_size_mb: None,
        }
    }
}

/// Remove orphaned `*.converting.*.mp4` files left behind after an abrupt power loss or crash.
pub fn cleanup_orphaned_converting_files(recordings_dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = std::fs::read_dir(recordings_dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            removed += cleanup_orphaned_converting_files(&path);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.contains(".converting.")
            && name.ends_with(".mp4")
            && std::fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
}

fn vertical_filter_chain(input_label: &str, mode: VerticalMode) -> String {
    match mode {
        VerticalMode::BlurBackground => format!(
            "[{0}]split=2[bg][fg];[bg]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,boxblur=20:5[bgb];[fg]scale=1080:-2[fg_s];[bgb][fg_s]overlay=(W-w)/2:(H-h)/2[outv]",
            input_label
        ),
        VerticalMode::ZoomCrop => format!(
            "[{0}]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920[outv]",
            input_label
        ),
    }
}

pub fn probe_audio_stream_count(ffmpeg_exe: &Path, input: &Path) -> usize {
    let Ok(out) = silent_cmd(ffmpeg_exe)
        .args(["-hide_banner", "-i", input.to_string_lossy().as_ref()])
        .output()
    else {
        return 1;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr.lines().filter(|l| l.contains("Audio:")).count()
}

#[derive(Debug, Clone, Copy, Default)]
struct AudioTrackActivity {
    count: usize,
    /// Whether audio track `i` (0..5) has real non-silent audio (`max_volume > -80 dB`).
    audible: [bool; 5],
}

fn parse_max_volume_db(stderr: &str) -> Option<f32> {
    for line in stderr.lines() {
        if let Some(idx) = line.find("max_volume:") {
            let after = line[idx + "max_volume:".len()..].trim_start();
            let token = after.split_whitespace().next()?;
            if let Ok(val) = token.parse::<f32>()
                && val.is_finite()
            {
                return Some(val);
            }
        }
    }
    None
}

fn probe_single_track_audible(
    ffmpeg_exe: &Path,
    input: &Path,
    stream_idx: usize,
    sample_start_secs: f64,
) -> bool {
    let mut args = vec!["-hide_banner".to_string(), "-nostats".to_string()];
    if sample_start_secs > 0.5 {
        args.push("-ss".to_string());
        args.push(format!("{:.2}", sample_start_secs));
    }
    args.extend([
        "-t".to_string(),
        "10".to_string(),
        "-i".to_string(),
        input.to_string_lossy().to_string(),
        "-map".to_string(),
        format!("0:a:{}", stream_idx),
        "-af".to_string(),
        "volumedetect".to_string(),
        "-f".to_string(),
        "null".to_string(),
        "-".to_string(),
    ]);
    let Ok(out) = silent_cmd(ffmpeg_exe).args(&args).output() else {
        return true;
    };
    let stderr = String::from_utf8_lossy(&out.stderr);
    // Pure digital silence from an unused OBS track reports -91.0 dB (or no output).
    // Treat anything above -78 dB as containing actual audio.
    parse_max_volume_db(&stderr).is_some_and(|db| db > -78.0)
}

fn probe_audio_track_activity(
    ffmpeg_exe: &Path,
    input: &Path,
    sample_start_secs: f64,
    opts: ClipExportOptions,
) -> AudioTrackActivity {
    let count = probe_audio_stream_count(ffmpeg_exe, input);
    let mut act = AudioTrackActivity {
        count,
        audible: [false; 5],
    };
    if count == 0 {
        return act;
    }
    if count == 1 {
        act.audible[0] = true;
        return act;
    }
    // Check a second window at midpoint if the first window happens to be a quiet moment (e.g. buy phase).
    let dur = probe_duration_secs(ffmpeg_exe, input).unwrap_or(0.0);
    let fallback_window = if dur > 30.0 {
        (dur * 0.5).max(0.0)
    } else {
        0.0
    };
    let probe_idx = |idx: usize| -> bool {
        if idx >= count {
            return false;
        }
        if probe_single_track_audible(ffmpeg_exe, input, idx, sample_start_secs) {
            return true;
        }
        if (fallback_window - sample_start_secs).abs() > 8.0 {
            return probe_single_track_audible(ffmpeg_exe, input, idx, fallback_window);
        }
        false
    };

    // Fast path: if all tracks are enabled at 1.0x gain, we use combined track 0:a:0 directly.
    let gains_unity = (opts.game_gain.clamp(0.0, 2.0) - 1.0).abs() <= 0.02
        && (opts.discord_gain.clamp(0.0, 2.0) - 1.0).abs() <= 0.02
        && (opts.desktop_gain.clamp(0.0, 2.0) - 1.0).abs() <= 0.02
        && (opts.mic_gain.clamp(0.0, 2.0) - 1.0).abs() <= 0.02;
    let all_selected = opts.include_game_audio
        && opts.include_mic_audio
        && (count < 4 || opts.include_discord_audio)
        && (count < 5 || opts.include_desktop_audio)
        && gains_unity;
    if all_selected {
        act.audible[0] = true;
        return act;
    }

    for idx in 0..count.min(5) {
        act.audible[idx] = probe_idx(idx);
    }
    act
}

/// Resolves which `(audio_stream_idx, volume_gain)` tracks to mix for an export.
/// Automatically falls back when a requested track (e.g. Game Audio `0:a:1`) is completely silent
/// because the VOD was recorded in AllDesktop mode (`0:a:4`) or an older build (`0:a:0`).
fn resolve_audio_plan(activity: &AudioTrackActivity, opts: ClipExportOptions) -> Vec<(usize, f32)> {
    let any_audio = opts.include_game_audio
        || opts.include_mic_audio
        || opts.include_discord_audio
        || opts.include_desktop_audio;
    if activity.count == 0 || !any_audio {
        return Vec::new();
    }
    let game_gain = opts.game_gain.clamp(0.0, 2.0);
    let discord_gain = opts.discord_gain.clamp(0.0, 2.0);
    let desktop_gain = opts.desktop_gain.clamp(0.0, 2.0);
    let mic_gain = opts.mic_gain.clamp(0.0, 2.0);
    if activity.count == 1 {
        return vec![(0, game_gain)];
    }

    let gains_unity = (game_gain - 1.0).abs() <= 0.02
        && (discord_gain - 1.0).abs() <= 0.02
        && (desktop_gain - 1.0).abs() <= 0.02
        && (mic_gain - 1.0).abs() <= 0.02;
    let all_selected = opts.include_game_audio
        && opts.include_mic_audio
        && (activity.count < 4 || opts.include_discord_audio)
        && (activity.count < 5 || opts.include_desktop_audio)
        && gains_unity;
    if all_selected {
        return vec![(0, 1.0)];
    }

    let mut tracks: Vec<(usize, f32)> = Vec::new();
    fn push_unique(tracks: &mut Vec<(usize, f32)>, count: usize, idx: usize, g: f32) {
        if idx < count && !tracks.iter().any(|(i, _)| *i == idx) {
            tracks.push((idx, g));
        }
    }

    if opts.include_game_audio {
        if activity.audible[1] {
            push_unique(&mut tracks, activity.count, 1, game_gain);
        } else if activity.count >= 5 && activity.audible[4] {
            // Recorded in AllDesktop / Display Capture mode: desktop track (4) holds game audio without mic.
            log::info!("Game track 0:a:1 is silent; falling back to Desktop track 0:a:4 for Game Audio");
            push_unique(&mut tracks, activity.count, 4, game_gain);
        } else if activity.audible[0] {
            // Legacy recording where individual game track wasn't populated, but combined track has audio.
            log::info!("Game track 0:a:1 is silent; falling back to Combined track 0:a:0 for Game Audio");
            push_unique(&mut tracks, activity.count, 0, game_gain);
        } else {
            push_unique(&mut tracks, activity.count, 1, game_gain);
        }
    }
    if opts.include_mic_audio && activity.count >= 3 && !tracks.iter().any(|(i, _)| *i == 0) {
        if activity.audible[2] || tracks.is_empty() {
            push_unique(&mut tracks, activity.count, 2, mic_gain);
        }
    }
    if opts.include_discord_audio && activity.count >= 4 && !tracks.iter().any(|(i, _)| *i == 0) {
        if activity.audible[3] || tracks.is_empty() {
            push_unique(&mut tracks, activity.count, 3, discord_gain);
        }
    }
    if opts.include_desktop_audio && activity.count >= 5 && !tracks.iter().any(|(i, _)| *i == 0) {
        if activity.audible[4] {
            push_unique(&mut tracks, activity.count, 4, desktop_gain);
        } else if !opts.include_game_audio && activity.audible[1] {
            push_unique(&mut tracks, activity.count, 1, desktop_gain);
        } else if tracks.is_empty() && activity.audible[0] {
            push_unique(&mut tracks, activity.count, 0, desktop_gain);
        }
    }

    // Safety net: if every chosen individual track is silent but combined track 0:a:0 has audio, use 0:a:0.
    let any_selected_audible = tracks
        .iter()
        .any(|(idx, _)| *idx < 5 && activity.audible[*idx]);
    if (!any_selected_audible || tracks.is_empty()) && activity.audible[0] {
        return vec![(0, 1.0)];
    }

    tracks
}

fn build_audio_filter_and_map_for_plan(
    input_idx: usize,
    plan: &[(usize, f32)],
) -> (Option<String>, String) {
    if plan.is_empty() {
        return (None, String::new());
    }
    if plan.len() == 1 {
        let (track_idx, gain) = plan[0];
        if (gain - 1.0).abs() <= 0.02 {
            return (None, format!("{}:a:{}", input_idx, track_idx));
        }
        let lbl = format!("aout{}", input_idx);
        return (
            Some(format!(
                "[{}:a:{}]volume={:.2}[{}]",
                input_idx, track_idx, gain, lbl
            )),
            format!("[{}]", lbl),
        );
    }

    let mut selected = Vec::with_capacity(plan.len());
    let mut pre_filters = Vec::new();
    for &(track_idx, gain) in plan {
        if (gain - 1.0).abs() > 0.02 {
            let lbl = format!("ag{}_{}", input_idx, track_idx);
            pre_filters.push(format!(
                "[{}:a:{}]volume={:.2}[{}]",
                input_idx, track_idx, gain, lbl
            ));
            selected.push(format!("[{}]", lbl));
        } else {
            selected.push(format!("[{}:a:{}]", input_idx, track_idx));
        }
    }
    let mix_lbl = format!("amix{}", input_idx);
    pre_filters.push(format!(
        "{}amix=inputs={}:duration=longest:normalize=0[{}]",
        selected.join(""),
        selected.len(),
        mix_lbl
    ));
    (Some(pre_filters.join(";")), format!("[{}]", mix_lbl))
}

pub fn cut_clip_accurate(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
    start_ms: i64,
    end_ms: i64,
) -> Result<()> {
    cut_clip_with_options(
        ffmpeg_exe,
        input_path,
        output_mp4,
        start_ms,
        end_ms,
        ClipExportOptions::default(),
    )
}

pub fn cut_clip_with_options(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
    start_ms: i64,
    end_ms: i64,
    opts: ClipExportOptions,
) -> Result<()> {
    if end_ms <= start_ms {
        return Err(anyhow!("Invalid cut range"));
    }
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let start_sec_f = (start_ms.max(0) as f64) / 1000.0;
    let dur_sec_f = ((end_ms - start_ms) as f64) / 1000.0;
    let start_sec = format!("{:.3}", start_sec_f);
    let dur_sec = format!("{:.3}", dur_sec_f);
    let in_str = input_path.to_string_lossy().to_string();
    let out_str = output_mp4.to_string_lossy().to_string();
    let activity = probe_audio_track_activity(ffmpeg_exe, input_path, start_sec_f, opts);
    let audio_plan = resolve_audio_plan(&activity, opts);
    let (audio_filter, audio_map) = build_audio_filter_and_map_for_plan(0, &audio_plan);

    // Fast Cut: zero re-encode (<1s) when keeping original 16:9 video and single unmodified audio stream
    if opts.fast_cut
        && !opts.vertical_9_16
        && opts.target_size_mb.is_none()
        && audio_filter.is_none()
        && cut_clip_stream_copy(ffmpeg_exe, input_path, output_mp4, start_ms, end_ms).is_ok()
    {
        return Ok(());
    }

    let mut filter_parts = Vec::new();
    let video_map = if opts.vertical_9_16 {
        filter_parts.push(vertical_filter_chain("0:v:0", opts.vertical_mode));
        "[outv]".to_string()
    } else {
        "0:v:0".to_string()
    };
    if let Some(af) = audio_filter {
        filter_parts.push(af);
    }

    // Target bitrate for Discord Auto-Fit (e.g. 9.5 MB for Free, 24 MB for Nitro)
    let audio_kbps: u32 = if opts.target_size_mb.is_some_and(|mb| mb <= 12.0) {
        128
    } else {
        192
    };
    let target_video_kbps: Option<u32> = opts.target_size_mb.map(|mb| {
        let total_kbits = (mb as f64) * 8_000.0 * 0.90;
        let total_kbps = total_kbits / dur_sec_f.max(1.0);
        (total_kbps - audio_kbps as f64).clamp(350.0, 20_000.0) as u32
    });

    for encoder in ["h264_nvenc", "libx264"] {
        let mut args = vec![
            "-y".to_string(),
            "-v".to_string(),
            "error".to_string(),
            "-fflags".to_string(),
            "+genpts".to_string(),
            "-ss".to_string(),
            start_sec.clone(),
            "-t".to_string(),
            dur_sec.clone(),
            "-i".to_string(),
            in_str.clone(),
        ];
        if !filter_parts.is_empty() {
            args.push("-filter_complex".to_string());
            args.push(filter_parts.join(";"));
        }
        args.push("-map".to_string());
        args.push(video_map.clone());
        if !audio_map.is_empty() {
            args.push("-map".to_string());
            args.push(audio_map.clone());
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                format!("{}k", audio_kbps),
            ]);
        }
        args.extend(["-avoid_negative_ts".to_string(), "make_zero".to_string()]);
        if encoder == "h264_nvenc" {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p4".to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
                "-bf".to_string(),
                "0".to_string(),
            ]);
            if let Some(vkbps) = target_video_kbps {
                let maxrate = (vkbps as f32 * 1.15) as u32;
                let bufsize = vkbps * 2;
                args.extend([
                    "-rc".to_string(),
                    "vbr".to_string(),
                    "-b:v".to_string(),
                    format!("{}k", vkbps),
                    "-maxrate".to_string(),
                    format!("{}k", maxrate),
                    "-bufsize".to_string(),
                    format!("{}k", bufsize),
                ]);
            } else {
                args.extend([
                    "-rc".to_string(),
                    "vbr".to_string(),
                    "-cq".to_string(),
                    "19".to_string(),
                    "-b:v".to_string(),
                    "0".to_string(),
                ]);
            }
            args.extend(["-pix_fmt".to_string(), "yuv420p".to_string()]);
        } else {
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
                "-bf".to_string(),
                "0".to_string(),
            ]);
            if let Some(vkbps) = target_video_kbps {
                let maxrate = (vkbps as f32 * 1.15) as u32;
                let bufsize = vkbps * 2;
                args.extend([
                    "-b:v".to_string(),
                    format!("{}k", vkbps),
                    "-maxrate".to_string(),
                    format!("{}k", maxrate),
                    "-bufsize".to_string(),
                    format!("{}k", bufsize),
                ]);
            } else {
                args.extend(["-crf".to_string(), "19".to_string()]);
            }
            args.extend(["-pix_fmt".to_string(), "yuv420p".to_string()]);
        }
        args.extend(["-movflags".to_string(), "+faststart".to_string(), out_str.clone()]);
        if silent_cmd(ffmpeg_exe)
            .args(&args)
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Ok(());
        }
    }

    cut_clip_stream_copy(ffmpeg_exe, input_path, output_mp4, start_ms, end_ms)
}

pub fn compile_highlight_reel(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
    ranges: &[HighlightClipRange],
) -> Result<i64> {
    compile_highlight_reel_with_options(
        ffmpeg_exe,
        input_path,
        output_mp4,
        ranges,
        ClipExportOptions::default(),
    )
}

pub fn compile_highlight_reel_with_options(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
    ranges: &[HighlightClipRange],
    opts: ClipExportOptions,
) -> Result<i64> {
    if ranges.is_empty() {
        return Err(anyhow!("No highlight segments to compile"));
    }
    let total_ms: i64 = ranges
        .iter()
        .map(|r| (r.end_ms - r.start_ms).max(0))
        .sum();
    if total_ms <= 0 {
        return Err(anyhow!("No valid highlight duration"));
    }

    if ranges.len() == 1 {
        cut_clip_with_options(
            ffmpeg_exe,
            input_path,
            output_mp4,
            ranges[0].start_ms,
            ranges[0].end_ms,
            opts,
        )?;
        return Ok(total_ms);
    }

    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let in_str = input_path.to_string_lossy().to_string();
    let sample_start_s = (ranges[0].start_ms.max(0) as f64) / 1000.0;
    let activity = probe_audio_track_activity(ffmpeg_exe, input_path, sample_start_s, opts);
    let audio_plan = resolve_audio_plan(&activity, opts);
    let mut input_args = Vec::with_capacity(ranges.len() * 6);
    let mut dur_secs = Vec::with_capacity(ranges.len());
    for r in ranges {
        let dur_ms = (r.end_ms - r.start_ms).max(500);
        let dur_s = (dur_ms as f64) / 1000.0;
        dur_secs.push(dur_s);
        input_args.push("-ss".to_string());
        input_args.push(format!("{:.3}", (r.start_ms.max(0) as f64) / 1000.0));
        input_args.push("-t".to_string());
        input_args.push(format!("{:.3}", dur_s));
        input_args.push("-i".to_string());
        input_args.push(in_str.clone());
    }

    let mut last_err = anyhow!("Failed to compile highlight reel");
    let audio_attempts: &[bool] = if !audio_plan.is_empty() {
        &[true, false]
    } else {
        &[false]
    };
    for &with_audio in audio_attempts {
        for encoder in ["h264_nvenc", "libx264"] {
            match run_concat_ffmpeg(
                ffmpeg_exe,
                &input_args,
                &dur_secs,
                &audio_plan,
                with_audio,
                opts,
                encoder,
                output_mp4,
            ) {
                Ok(()) => return Ok(total_ms),
                Err(e) => {
                    log::warn!("Highlight concat (audio={}, encoder={}) failed: {}", with_audio, encoder, e);
                    last_err = e;
                }
            }
        }
    }

    Err(last_err)
}

#[allow(clippy::too_many_arguments)]
fn run_concat_ffmpeg(
    ffmpeg_exe: &Path,
    input_args: &[String],
    dur_secs: &[f64],
    audio_plan: &[(usize, f32)],
    with_audio: bool,
    opts: ClipExportOptions,
    encoder: &str,
    output_mp4: &Path,
) -> Result<()> {
    let segment_count = dur_secs.len();
    let mut filter = String::new();
    let mut concat_inputs = String::new();
    let fade_d = 0.22_f64;

    for (i, &dur_s) in dur_secs.iter().enumerate() {
        let v_lbl = if opts.crossfade && dur_s > 0.8 {
            let fade_out_st = (dur_s - fade_d).max(0.1);
            let out_v = format!("vf{}", i);
            filter.push_str(&format!(
                "[{}:v:0]fade=t=in:st=0:d={:.2},fade=t=out:st={:.2}:d={:.2}[{}];",
                i, fade_d, fade_out_st, fade_d, out_v
            ));
            format!("[{}]", out_v)
        } else {
            format!("[{}:v:0]", i)
        };
        concat_inputs.push_str(&v_lbl);

        if with_audio {
            let (pre_af, amap) = build_audio_filter_and_map_for_plan(i, audio_plan);
            if let Some(af) = pre_af {
                filter.push_str(&af);
                filter.push(';');
            }
            let raw_a = if amap.starts_with('[') {
                amap
            } else {
                format!("[{}]", amap)
            };
            let a_lbl = if opts.crossfade && dur_s > 0.8 {
                let fade_out_st = (dur_s - fade_d).max(0.1);
                let out_a = format!("af{}", i);
                filter.push_str(&format!(
                    "{}afade=t=in:st=0:d={:.2},afade=t=out:st={:.2}:d={:.2}[{}];",
                    raw_a, fade_d, fade_out_st, fade_d, out_a
                ));
                format!("[{}]", out_a)
            } else {
                raw_a
            };
            concat_inputs.push_str(&a_lbl);
        }
    }

    if with_audio {
        if opts.vertical_9_16 {
            filter.push_str(&format!(
                "{}concat=n={}:v=1:a=1[cv][outa];{}",
                concat_inputs,
                segment_count,
                vertical_filter_chain("cv", opts.vertical_mode)
            ));
        } else {
            filter.push_str(&format!(
                "{}concat=n={}:v=1:a=1[outv][outa]",
                concat_inputs, segment_count
            ));
        }
    } else if opts.vertical_9_16 {
        filter.push_str(&format!(
            "{}concat=n={}:v=1:a=0[cv];{}",
            concat_inputs,
            segment_count,
            vertical_filter_chain("cv", opts.vertical_mode)
        ));
    } else {
        filter.push_str(&format!(
            "{}concat=n={}:v=1:a=0[outv]",
            concat_inputs, segment_count
        ));
    }

    let mut args = vec!["-y".to_string(), "-v".to_string(), "error".to_string()];
    args.extend(input_args.iter().cloned());
    args.push("-filter_complex".to_string());
    args.push(filter);
    args.push("-map".to_string());
    args.push("[outv]".to_string());
    if with_audio {
        args.push("-map".to_string());
        args.push("[outa]".to_string());
        args.push("-c:a".to_string());
        args.push("aac".to_string());
        args.push("-b:a".to_string());
        args.push("192k".to_string());
    }
    if encoder == "h264_nvenc" {
        args.extend([
            "-c:v".to_string(),
            "h264_nvenc".to_string(),
            "-preset".to_string(),
            "p4".to_string(),
            "-profile:v".to_string(),
            "high".to_string(),
            "-bf".to_string(),
            "0".to_string(),
            "-rc".to_string(),
            "vbr".to_string(),
            "-cq".to_string(),
            "20".to_string(),
            "-b:v".to_string(),
            "0".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ]);
    } else {
        args.extend([
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            "veryfast".to_string(),
            "-profile:v".to_string(),
            "high".to_string(),
            "-bf".to_string(),
            "0".to_string(),
            "-crf".to_string(),
            "20".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ]);
    }
    args.extend([
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_mp4.to_string_lossy().to_string(),
    ]);

    let output = silent_cmd(ffmpeg_exe).args(&args).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("FFmpeg concat ({}) failed: {}", encoder, stderr));
    }
    Ok(())
}

pub fn probe_video_codec(ffmpeg_exe: &Path, input: &Path) -> Option<String> {
    let out = silent_cmd(ffmpeg_exe)
        .args(["-hide_banner", "-i", input.to_string_lossy().as_ref()])
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    parse_video_codec_from_ffmpeg_stderr(&stderr)
}

fn parse_video_codec_from_ffmpeg_stderr(stderr: &str) -> Option<String> {
    for line in stderr.lines() {
        if let Some(idx) = line.find("Video:") {
            let after = line[idx + "Video:".len()..].trim_start();
            let codec = after
                .split(|c: char| c.is_whitespace() || c == ',' || c == '(')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !codec.is_empty() {
                return Some(codec);
            }
        }
    }
    None
}

fn has_remux_corruption_warnings(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    const BAD_PATTERNS: &[&str] = &[
        "non-monotonous dts",
        "non monotonically increasing dts",
        "dts out of order",
        "invalid dropping",
        "invalid data found",
        "corrupt",
        "missing picture",
        "concealing",
        "error while decoding",
        "malformed",
        "pts has no value",
        "cannot find a matching stream",
        "timestamps are unset",
        "failed to write",
    ];
    BAD_PATTERNS.iter().any(|p| lower.contains(p))
}

fn probe_duration_secs(ffmpeg_exe: &Path, input: &Path) -> Option<f64> {
    let out = silent_cmd(ffmpeg_exe)
        .args(["-hide_banner", "-i", input.to_string_lossy().as_ref()])
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    parse_duration_secs_from_ffmpeg_stderr(&stderr)
}

fn parse_duration_secs_from_ffmpeg_stderr(stderr: &str) -> Option<f64> {
    for line in stderr.lines() {
        if let Some(idx) = line.find("Duration:") {
            let after = line[idx + "Duration:".len()..].trim_start();
            let token = after.split(',').next()?.trim();
            if token.eq_ignore_ascii_case("N/A") {
                return None;
            }
            let mut parts = token.split(':');
            let h: f64 = parts.next()?.parse().ok()?;
            let m: f64 = parts.next()?.parse().ok()?;
            let s: f64 = parts.next()?.parse().ok()?;
            let total = h * 3600.0 + m * 60.0 + s;
            if total.is_finite() && total > 0.0 {
                return Some(total);
            }
        }
    }
    None
}

fn verify_window_playable(ffmpeg_exe: &Path, path: &Path, seek_secs: Option<f64>) -> bool {
    let mut args = vec!["-v".to_string(), "error".to_string(), "-xerror".to_string()];
    if let Some(ss) = seek_secs
        && ss > 0.0
    {
        args.push("-ss".to_string());
        args.push(format!("{:.2}", ss));
    }
    args.extend([
        "-i".to_string(),
        path.to_string_lossy().to_string(),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "0:a:0?".to_string(),
        "-t".to_string(),
        "2".to_string(),
        "-f".to_string(),
        "null".to_string(),
        "-".to_string(),
    ]);
    let Ok(out) = silent_cmd(ffmpeg_exe).args(&args).output() else {
        return false;
    };
    out.status.success() && String::from_utf8_lossy(&out.stderr).trim().is_empty()
}

pub fn verify_video_playable(ffmpeg_exe: &Path, path: &Path) -> bool {
    if !std::fs::metadata(path).is_ok_and(|m| m.len() > 1024) {
        return false;
    }
    if !verify_window_playable(ffmpeg_exe, path, None) {
        return false;
    }
    if let Some(dur) = probe_duration_secs(ffmpeg_exe, path) {
        if dur >= 12.0 && !verify_window_playable(ffmpeg_exe, path, Some(dur * 0.5)) {
            return false;
        }
        if dur >= 8.0 {
            let tail = (dur - 4.0).max(2.0);
            if !verify_window_playable(ffmpeg_exe, path, Some(tail)) {
                return false;
            }
        }
    }
    true
}

pub fn remux_to_mp4(ffmpeg_exe: &Path, input_mkv: &Path, output_mp4: &Path) -> Result<()> {
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let is_hevc = probe_video_codec(ffmpeg_exe, input_mkv).as_deref() == Some("hevc");
    let mut args = vec![
        "-y".to_string(),
        "-fflags".to_string(),
        "+genpts".to_string(),
        "-i".to_string(),
        input_mkv.to_string_lossy().to_string(),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
        "-max_muxing_queue_size".to_string(),
        "4096".to_string(),
    ];
    if is_hevc {
        args.extend(["-tag:v".to_string(), "hvc1".to_string()]);
    }
    args.extend([
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_mp4.to_string_lossy().to_string(),
    ]);
    let output = silent_cmd(ffmpeg_exe).args(&args).output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("FFmpeg remux failed: {}", stderr));
    }
    Ok(())
}

pub fn convert_to_compact_mp4(
    ffmpeg_exe: &Path,
    input_mkv: &Path,
    output_mp4: &Path,
) -> Result<()> {
    let lock = path_mutex_for(output_mp4);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    if !input_mkv.is_file() {
        if output_mp4.is_file() && verify_video_playable(ffmpeg_exe, output_mp4) {
            return Ok(());
        }
        return Err(anyhow!(
            "Source video not found for conversion: {}",
            input_mkv.display()
        ));
    }

    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_mp4 = unique_temp_mp4_path(output_mp4);
    let _ = std::fs::remove_file(&tmp_mp4);

    let in_str = input_mkv.to_string_lossy().to_string();
    let tmp_str = tmp_mp4.to_string_lossy().to_string();
    let video_codec = probe_video_codec(ffmpeg_exe, input_mkv);
    let is_hevc = video_codec.as_deref() == Some("hevc");

    let mut remux_args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "warning".to_string(),
        "-fflags".to_string(),
        "+genpts".to_string(),
        "-i".to_string(),
        in_str.clone(),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-avoid_negative_ts".to_string(),
        "make_zero".to_string(),
        "-max_muxing_queue_size".to_string(),
        "4096".to_string(),
    ];
    if is_hevc {
        remux_args.extend(["-tag:v".to_string(), "hvc1".to_string()]);
    }
    remux_args.extend([
        "-movflags".to_string(),
        "+faststart".to_string(),
        tmp_str.clone(),
    ]);

    let remux_out = silent_cmd(ffmpeg_exe).args(&remux_args).output();
    if let Ok(out) = remux_out {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let clean_remux = out.status.success()
            && !has_remux_corruption_warnings(&stderr)
            && verify_video_playable(ffmpeg_exe, &tmp_mp4);
        if clean_remux {
            if output_mp4.exists() {
                let _ = std::fs::remove_file(output_mp4);
            }
            std::fs::rename(&tmp_mp4, output_mp4)?;
            return Ok(());
        }
        log::warn!(
            "Lossless MP4 remux had timestamp/stream issues for {}, falling back to clean CFR encode: {}",
            input_mkv.display(),
            stderr.lines().take(5).collect::<Vec<_>>().join(" | ")
        );
    }
    let _ = std::fs::remove_file(&tmp_mp4);

    reencode_to_clean_mp4_locked(ffmpeg_exe, input_mkv, output_mp4)
}

pub fn repair_video_to_clean_mp4(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
) -> Result<()> {
    let lock = path_mutex_for(output_mp4);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    reencode_to_clean_mp4_locked(ffmpeg_exe, input_path, output_mp4)
}

fn reencode_to_clean_mp4_locked(
    ffmpeg_exe: &Path,
    input_path: &Path,
    output_mp4: &Path,
) -> Result<()> {
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_mp4 = unique_temp_mp4_path(output_mp4);
    let _ = std::fs::remove_file(&tmp_mp4);

    let in_str = input_path.to_string_lossy().to_string();
    let tmp_str = tmp_mp4.to_string_lossy().to_string();
    let has_audio = probe_audio_stream_count(ffmpeg_exe, input_path) > 0;

    let build_args = |use_nvenc: bool| -> Vec<String> {
        let mut args = vec![
            "-y".to_string(),
            "-v".to_string(),
            "error".to_string(),
            "-fflags".to_string(),
            "+genpts+discardcorrupt".to_string(),
            "-err_detect".to_string(),
            "ignore_err".to_string(),
            "-i".to_string(),
            in_str.clone(),
            "-map".to_string(),
            "0:v:0".to_string(),
        ];
        if has_audio {
            args.extend(["-map".to_string(), "0:a?".to_string()]);
        }
        args.extend([
            "-avoid_negative_ts".to_string(),
            "make_zero".to_string(),
            "-fps_mode".to_string(),
            "cfr".to_string(),
        ]);
        if use_nvenc {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p4".to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
                "-bf".to_string(),
                "0".to_string(),
                "-g".to_string(),
                "120".to_string(),
                "-rc".to_string(),
                "vbr".to_string(),
                "-cq".to_string(),
                "20".to_string(),
                "-b:v".to_string(),
                "0".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        } else {
            args.extend([
                "-c:v".to_string(),
                "libx264".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
                "-bf".to_string(),
                "0".to_string(),
                "-g".to_string(),
                "120".to_string(),
                "-crf".to_string(),
                "20".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
        }
        if has_audio {
            args.extend([
                "-c:a".to_string(),
                "aac".to_string(),
                "-b:a".to_string(),
                "192k".to_string(),
                "-af".to_string(),
                "aresample=async=1:first_pts=0".to_string(),
            ]);
        }
        args.extend([
            "-max_muxing_queue_size".to_string(),
            "4096".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            tmp_str.clone(),
        ]);
        args
    };

    let nvenc_ok = silent_cmd(ffmpeg_exe)
        .args(build_args(true))
        .output()
        .is_ok_and(|o| o.status.success());

    if nvenc_ok && verify_video_playable(ffmpeg_exe, &tmp_mp4) {
        if output_mp4.exists() {
            let _ = std::fs::remove_file(output_mp4);
        }
        std::fs::rename(&tmp_mp4, output_mp4)?;
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp_mp4);

    let x264_out = silent_cmd(ffmpeg_exe).args(build_args(false)).output()?;

    if !x264_out.status.success() {
        let _ = std::fs::remove_file(&tmp_mp4);
        let stderr = String::from_utf8_lossy(&x264_out.stderr);
        return Err(anyhow!("FFmpeg MP4 conversion failed: {}", stderr));
    }
    if verify_video_playable(ffmpeg_exe, &tmp_mp4) {
        if output_mp4.exists() {
            let _ = std::fs::remove_file(output_mp4);
        }
        std::fs::rename(&tmp_mp4, output_mp4)?;
        Ok(())
    } else {
        let _ = std::fs::remove_file(&tmp_mp4);
        Err(anyhow!("Converted MP4 file failed playback verification"))
    }
}

pub fn download_ffmpeg_blocking() -> Result<PathBuf> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(download_ffmpeg_async())
}

pub async fn download_ffmpeg_async() -> Result<PathBuf> {
    let dir = tools_dir();
    std::fs::create_dir_all(&dir)?;
    let zip_path = dir.join("ffmpeg-download.zip");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let resp = client.get(FFMPEG_DOWNLOAD_URL).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    std::fs::write(&zip_path, &bytes)?;

    let extract_dir = dir.join("extract_tmp");
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;

    let status = silent_cmd("tar")
        .args([
            "-xf",
            zip_path.to_string_lossy().as_ref(),
            "-C",
            extract_dir.to_string_lossy().as_ref(),
        ])
        .status()?;

    if !status.success() {
        return Err(anyhow!("Failed to extract FFmpeg archive"));
    }

    let found = find_file_recursive(&extract_dir, "ffmpeg.exe")
        .ok_or_else(|| anyhow!("ffmpeg.exe not found inside archive"))?;
    let target = dir.join("ffmpeg.exe");
    std::fs::copy(&found, &target)?;
    let _ = std::fs::remove_file(&zip_path);
    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(target)
}

fn find_file_recursive(root: &Path, filename: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file_recursive(&path, filename) {
                return Some(found);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(filename))
        {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_and_compiles_highlight_reel_when_ffmpeg_present() {
        let Some(ffmpeg) = find_ffmpeg_exe() else {
            return;
        };
        let temp_dir = std::env::temp_dir().join(format!("upscale-clipper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        let src_mkv = temp_dir.join("sample_src.mkv");
        let gen_ok = silent_cmd(&ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2.5:size=320x180:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2.5",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                src_mkv.to_string_lossy().as_ref(),
            ])
            .status()
            .is_ok_and(|s| s.success());

        if !gen_ok {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return;
        }

        let single_mp4 = temp_dir.join("single_cut.mp4");
        cut_clip_accurate(&ffmpeg, &src_mkv, &single_mp4, 200, 1200).unwrap();
        assert!(std::fs::metadata(&single_mp4).unwrap().len() > 1000);

        let reel_mp4 = temp_dir.join("compiled_reel.mp4");
        let ranges = vec![
            HighlightClipRange {
                start_ms: 100,
                end_ms: 800,
                label: "1K".to_string(),
                round_num: 1,
            },
            HighlightClipRange {
                start_ms: 1400,
                end_ms: 2300,
                label: "2K".to_string(),
                round_num: 2,
            },
        ];
        let total_ms = compile_highlight_reel(&ffmpeg, &src_mkv, &reel_mp4, &ranges).unwrap();
        assert_eq!(total_ms, 1600);
        assert!(std::fs::metadata(&reel_mp4).unwrap().len() > 1000);

        let compact_mp4 = temp_dir.join("compact.mp4");
        convert_to_compact_mp4(&ffmpeg, &src_mkv, &compact_mp4).unwrap();
        assert!(std::fs::metadata(&compact_mp4).unwrap().len() > 1000);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn vertical_filter_chain_builds_blur_and_zoom_modes() {
        let blur = vertical_filter_chain("0:v:0", VerticalMode::BlurBackground);
        assert!(blur.contains("boxblur=20:5"));
        assert!(blur.contains("overlay=(W-w)/2:(H-h)/2[outv]"));

        let zoom = vertical_filter_chain("cv", VerticalMode::ZoomCrop);
        assert_eq!(
            zoom,
            "[cv]scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920[outv]"
        );
    }

    #[test]
    fn parses_video_codec_from_ffmpeg_stderr() {
        let h264 = "  Stream #0:0: Video: h264 (High), yuv420p(tv, bt709), 1920x1080, 60 fps";
        assert_eq!(parse_video_codec_from_ffmpeg_stderr(h264).as_deref(), Some("h264"));

        let hevc = "  Stream #0:0(eng): Video: hevc (Main), yuv420p(tv), 2560x1440";
        assert_eq!(parse_video_codec_from_ffmpeg_stderr(hevc).as_deref(), Some("hevc"));

        let av1 = "  Stream #0:0: Video: av1 (Main), yuv420p, 1920x1080";
        assert_eq!(parse_video_codec_from_ffmpeg_stderr(av1).as_deref(), Some("av1"));

        assert_eq!(parse_video_codec_from_ffmpeg_stderr("Stream #0:1: Audio: aac"), None);
    }

    #[test]
    fn detects_remux_timestamp_and_corruption_warnings() {
        assert!(has_remux_corruption_warnings(
            "[mp4 @ 0x1] Non-monotonous DTS in output stream 0:0; previous: 120, current: 118"
        ));
        assert!(has_remux_corruption_warnings(
            "[h264 @ 0x1] error while decoding MB 40 22, bytestream -5"
        ));
        assert!(has_remux_corruption_warnings(
            "Invalid data found when processing input"
        ));
        assert!(!has_remux_corruption_warnings(
            "frame= 1200 fps=0.0 q=-1.0 Lsize= 52000kB time=00:00:20.00"
        ));
    }

    #[test]
    fn parses_duration_secs_from_ffmpeg_stderr() {
        let sample = "  Duration: 00:32:15.50, start: 0.000000, bitrate: 14052 kb/s";
        let dur = parse_duration_secs_from_ffmpeg_stderr(sample).unwrap();
        assert!((dur - (32.0 * 60.0 + 15.5)).abs() < 0.01);
        assert_eq!(
            parse_duration_secs_from_ffmpeg_stderr("  Duration: N/A, bitrate: N/A"),
            None
        );
    }

    #[test]
    fn generates_distinct_temp_mp4_paths() {
        let out = PathBuf::from("valorant_Summit.mp4");
        let a = unique_temp_mp4_path(&out);
        let b = unique_temp_mp4_path(&out);
        assert_ne!(a, b);
        assert_ne!(a, out);
        assert_eq!(a.extension().and_then(|e| e.to_str()), Some("mp4"));
    }

    #[test]
    fn parses_volumedetect_max_volume() {
        let silent = "[Parsed_volumedetect_0 @ 0x1] mean_volume: -91.0 dB\n[Parsed_volumedetect_0 @ 0x1] max_volume: -91.0 dB\n";
        assert_eq!(parse_max_volume_db(silent), Some(-91.0));
        let active = "[Parsed_volumedetect_0 @ 0x1] max_volume: -12.4 dB\n";
        assert_eq!(parse_max_volume_db(active), Some(-12.4));
        assert_eq!(parse_max_volume_db("no volume info"), None);
    }

    #[test]
    fn resolve_audio_plan_falls_back_when_game_track_is_silent() {
        let game_only_opts = ClipExportOptions {
            include_game_audio: true,
            include_discord_audio: false,
            include_desktop_audio: false,
            include_mic_audio: false,
            ..Default::default()
        };

        // Case 1: Dedicated game track (1) is audible -> pick ONLY track 1.
        let per_process = AudioTrackActivity {
            count: 5,
            audible: [true, true, true, true, false],
        };
        assert_eq!(resolve_audio_plan(&per_process, game_only_opts), vec![(1, 1.0)]);

        // Case 2: AllDesktop recording -> track 1 silent, desktop track 4 audible -> pick track 4 (no mic).
        let all_desktop = AudioTrackActivity {
            count: 5,
            audible: [true, false, true, false, true],
        };
        assert_eq!(resolve_audio_plan(&all_desktop, game_only_opts), vec![(4, 1.0)]);

        // Case 3: Legacy recording where tracks 1 & 4 are silent, combined track 0 is audible -> pick track 0.
        let legacy = AudioTrackActivity {
            count: 5,
            audible: [true, false, true, false, false],
        };
        assert_eq!(resolve_audio_plan(&legacy, game_only_opts), vec![(0, 1.0)]);

        // Case 4: Game + Mic with custom gain -> mixes tracks 1 and 2 with gain.
        let game_and_mic = ClipExportOptions {
            include_game_audio: true,
            include_discord_audio: false,
            include_desktop_audio: false,
            include_mic_audio: true,
            mic_gain: 1.4,
            ..Default::default()
        };
        assert_eq!(
            resolve_audio_plan(&per_process, game_and_mic),
            vec![(1, 1.0), (2, 1.4)]
        );
    }
}
