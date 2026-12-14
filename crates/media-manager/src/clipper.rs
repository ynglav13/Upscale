use crate::highlights::HighlightClipRange;
use anyhow::{Result, anyhow};
use app_config::app_data_dir;
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
    pub mic_gain: f32,
    pub vertical_9_16: bool,
    pub vertical_mode: VerticalMode,
    pub crossfade: bool,
}

impl Default for ClipExportOptions {
    fn default() -> Self {
        Self {
            include_game_audio: true,
            include_discord_audio: true,
            include_desktop_audio: true,
            include_mic_audio: true,
            mic_gain: 1.0,
            vertical_9_16: false,
            vertical_mode: VerticalMode::BlurBackground,
            crossfade: true,
        }
    }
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

fn build_audio_filter_and_map(
    input_idx: usize,
    audio_count: usize,
    opts: ClipExportOptions,
) -> (Option<String>, String) {
    let any_audio = opts.include_game_audio
        || opts.include_mic_audio
        || opts.include_discord_audio
        || opts.include_desktop_audio;
    if audio_count == 0 || !any_audio {
        return (None, String::new());
    }
    let gain = opts.mic_gain.clamp(0.0, 2.0);
    if audio_count >= 5 {
        if opts.include_game_audio
            && opts.include_mic_audio
            && opts.include_discord_audio
            && opts.include_desktop_audio
            && (gain - 1.0).abs() <= 0.02
        {
            return (None, format!("{}:a:0", input_idx));
        }
        let mut selected = Vec::new();
        let mut pre_filters = Vec::new();
        if opts.include_game_audio {
            selected.push(format!("[{}:a:1]", input_idx));
        }
        if opts.include_mic_audio {
            if (gain - 1.0).abs() > 0.02 {
                let lbl = format!("amic{}", input_idx);
                pre_filters.push(format!("[{}:a:2]volume={:.2}[{}]", input_idx, gain, lbl));
                selected.push(format!("[{}]", lbl));
            } else {
                selected.push(format!("[{}:a:2]", input_idx));
            }
        }
        if opts.include_discord_audio {
            selected.push(format!("[{}:a:3]", input_idx));
        }
        if opts.include_desktop_audio {
            selected.push(format!("[{}:a:4]", input_idx));
        }
        if selected.len() == 1 && pre_filters.is_empty() {
            let single = selected[0].trim_matches(|c| c == '[' || c == ']').to_string();
            return (None, single);
        }
        if selected.len() == 1 {
            return (Some(pre_filters.join(";")), selected[0].clone());
        }
        let mix_lbl = format!("amix{}", input_idx);
        pre_filters.push(format!(
            "{}amix=inputs={}:duration=longest:normalize=0[{}]",
            selected.join(""),
            selected.len(),
            mix_lbl
        ));
        return (Some(pre_filters.join(";")), format!("[{}]", mix_lbl));
    }
    if audio_count == 4 {
        if opts.include_game_audio
            && opts.include_mic_audio
            && opts.include_discord_audio
            && (gain - 1.0).abs() <= 0.02
        {
            return (None, format!("{}:a:0", input_idx));
        }
        let mut selected = Vec::new();
        let mut pre_filters = Vec::new();
        if opts.include_game_audio {
            selected.push(format!("[{}:a:1]", input_idx));
        }
        if opts.include_mic_audio {
            if (gain - 1.0).abs() > 0.02 {
                let lbl = format!("amic{}", input_idx);
                pre_filters.push(format!("[{}:a:2]volume={:.2}[{}]", input_idx, gain, lbl));
                selected.push(format!("[{}]", lbl));
            } else {
                selected.push(format!("[{}:a:2]", input_idx));
            }
        }
        if opts.include_discord_audio {
            selected.push(format!("[{}:a:3]", input_idx));
        }
        if selected.len() == 1 && pre_filters.is_empty() {
            let single = selected[0].trim_matches(|c| c == '[' || c == ']').to_string();
            return (None, single);
        }
        if selected.len() == 1 {
            return (Some(pre_filters.join(";")), selected[0].clone());
        }
        let mix_lbl = format!("amix{}", input_idx);
        pre_filters.push(format!(
            "{}amix=inputs={}:duration=longest:normalize=0[{}]",
            selected.join(""),
            selected.len(),
            mix_lbl
        ));
        return (Some(pre_filters.join(";")), format!("[{}]", mix_lbl));
    }
    if audio_count == 3 {
        match (opts.include_game_audio, opts.include_mic_audio) {
            (true, false) => (None, format!("{}:a:1", input_idx)),
            (false, true) => {
                if (gain - 1.0).abs() > 0.02 {
                    let lbl = format!("aout{}", input_idx);
                    (
                        Some(format!("[{}:a:2]volume={:.2}[{}]", input_idx, gain, lbl)),
                        format!("[{}]", lbl),
                    )
                } else {
                    (None, format!("{}:a:2", input_idx))
                }
            }
            (true, true) => {
                if (gain - 1.0).abs() > 0.02 {
                    let mic_lbl = format!("amic{}", input_idx);
                    let mix_lbl = format!("amix{}", input_idx);
                    (
                        Some(format!(
                            "[{}:a:2]volume={:.2}[{}];[{}:a:1][{}]amix=inputs=2:duration=longest:normalize=0[{}]",
                            input_idx, gain, mic_lbl, input_idx, mic_lbl, mix_lbl
                        )),
                        format!("[{}]", mix_lbl),
                    )
                } else {
                    (None, format!("{}:a:0", input_idx))
                }
            }
            (false, false) => (None, String::new()),
        }
    } else if audio_count == 2 && opts.include_game_audio && !opts.include_mic_audio {
        (None, format!("{}:a:1", input_idx))
    } else {
        (None, format!("{}:a:0", input_idx))
    }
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

    let start_sec = format!("{:.3}", (start_ms.max(0) as f64) / 1000.0);
    let dur_sec = format!("{:.3}", ((end_ms - start_ms) as f64) / 1000.0);
    let in_str = input_path.to_string_lossy().to_string();
    let out_str = output_mp4.to_string_lossy().to_string();
    let audio_count = probe_audio_stream_count(ffmpeg_exe, input_path);
    let (audio_filter, audio_map) = build_audio_filter_and_map(0, audio_count, opts);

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

    for encoder in ["h264_nvenc", "libx264"] {
        let mut args = vec![
            "-y".to_string(),
            "-v".to_string(),
            "error".to_string(),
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
            args.extend(["-c:a".to_string(), "aac".to_string(), "-b:a".to_string(), "192k".to_string()]);
        }
        if encoder == "h264_nvenc" {
            args.extend([
                "-c:v".to_string(),
                "h264_nvenc".to_string(),
                "-preset".to_string(),
                "p4".to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
                "-rc".to_string(),
                "vbr".to_string(),
                "-cq".to_string(),
                "19".to_string(),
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
                "-crf".to_string(),
                "19".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
            ]);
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
    let audio_count = probe_audio_stream_count(ffmpeg_exe, input_path);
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
    let audio_attempts: &[bool] = if audio_count > 0
        && (opts.include_game_audio
            || opts.include_mic_audio
            || opts.include_discord_audio
            || opts.include_desktop_audio)
    {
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
                audio_count,
                with_audio,
                opts,
                encoder,
                output_mp4,
            ) {
                Ok(()) => return Ok(total_ms),
                Err(e) => last_err = e,
            }
        }
    }

    Err(last_err)
}

fn run_concat_ffmpeg(
    ffmpeg_exe: &Path,
    input_args: &[String],
    dur_secs: &[f64],
    audio_count: usize,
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
            let (pre_af, amap) = build_audio_filter_and_map(i, audio_count, opts);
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
            "-rc".to_string(),
            "vbr".to_string(),
            "-cq".to_string(),
            "20".to_string(),
            "-pix_fmt".to_string(),
            "yuv420p".to_string(),
        ]);
    } else {
        args.extend([
            "-c:v".to_string(),
            "libx264".to_string(),
            "-preset".to_string(),
            "veryfast".to_string(),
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

pub fn remux_to_mp4(ffmpeg_exe: &Path, input_mkv: &Path, output_mp4: &Path) -> Result<()> {
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let output = silent_cmd(ffmpeg_exe)
        .args([
            "-y",
            "-i",
            input_mkv.to_string_lossy().as_ref(),
            "-map",
            "0",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            output_mp4.to_string_lossy().as_ref(),
        ])
        .output()?;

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
    if let Some(parent) = output_mp4.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_mp4 = output_mp4.with_extension("converting.mp4");
    let _ = std::fs::remove_file(&tmp_mp4);

    let in_str = input_mkv.to_string_lossy().to_string();
    let tmp_str = tmp_mp4.to_string_lossy().to_string();

    let remux_ok = silent_cmd(ffmpeg_exe)
        .args([
            "-y",
            "-v",
            "error",
            "-i",
            &in_str,
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            &tmp_str,
        ])
        .output()
        .is_ok_and(|o| o.status.success());

    if remux_ok && std::fs::metadata(&tmp_mp4).is_ok_and(|m| m.len() > 0) {
        if output_mp4.exists() {
            let _ = std::fs::remove_file(output_mp4);
        }
        std::fs::rename(&tmp_mp4, output_mp4)?;
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp_mp4);

    let nvenc_ok = silent_cmd(ffmpeg_exe)
        .args([
            "-y",
            "-v",
            "error",
            "-fflags",
            "+genpts",
            "-i",
            &in_str,
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-avoid_negative_ts",
            "make_zero",
            "-fps_mode",
            "cfr",
            "-c:v",
            "h264_nvenc",
            "-preset",
            "p5",
            "-profile:v",
            "high",
            "-g",
            "120",
            "-rc",
            "vbr",
            "-cq",
            "24",
            "-b:v",
            "0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-af",
            "aresample=async=1:first_pts=0",
            "-movflags",
            "+faststart",
            &tmp_str,
        ])
        .output()
        .is_ok_and(|o| o.status.success());

    if nvenc_ok && std::fs::metadata(&tmp_mp4).is_ok_and(|m| m.len() > 0) {
        if output_mp4.exists() {
            let _ = std::fs::remove_file(output_mp4);
        }
        std::fs::rename(&tmp_mp4, output_mp4)?;
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp_mp4);

    let x264_out = silent_cmd(ffmpeg_exe)
        .args([
            "-y",
            "-v",
            "error",
            "-fflags",
            "+genpts",
            "-i",
            &in_str,
            "-map",
            "0:v:0",
            "-map",
            "0:a?",
            "-avoid_negative_ts",
            "make_zero",
            "-fps_mode",
            "cfr",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-profile:v",
            "high",
            "-g",
            "120",
            "-crf",
            "24",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-af",
            "aresample=async=1:first_pts=0",
            "-movflags",
            "+faststart",
            &tmp_str,
        ])
        .output()?;

    if !x264_out.status.success() {
        let _ = std::fs::remove_file(&tmp_mp4);
        let stderr = String::from_utf8_lossy(&x264_out.stderr);
        return Err(anyhow!("FFmpeg MP4 conversion failed: {}", stderr));
    }
    if std::fs::metadata(&tmp_mp4).is_ok_and(|m| m.len() > 0) {
        if output_mp4.exists() {
            let _ = std::fs::remove_file(output_mp4);
        }
        std::fs::rename(&tmp_mp4, output_mp4)?;
        Ok(())
    } else {
        let _ = std::fs::remove_file(&tmp_mp4);
        Err(anyhow!("Converted MP4 file is empty"))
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
}
