use super::{BackgroundResult, Coordinator};
use crate::ui::toast_overlay::ToastKind;
use app_config::{ClipRecord, HighlightEventRecord};
use chrono::Utc;
use media_manager::{
    ClipExportOptions, build_merged_highlight_ranges, compile_highlight_reel_with_options,
    cut_clip_with_options, download_ffmpeg_blocking, repair_video_to_clean_mp4,
    total_recordings_bytes,
};
use riot_detector::probe_match_details_blocking;
use std::path::{Path, PathBuf};
use std::time::Duration;

impl Coordinator {
    pub fn refresh_library(&mut self) {
        self.matches = self.db.list_matches().unwrap_or_default();
        self.clips = self.db.list_clips().unwrap_or_default();
        self.highlights_cache.clear();
        for m in &self.matches {
            self.highlights_cache
                .insert(m.id, self.db.list_highlights(m.id).unwrap_or_default());
        }
        self.used_storage_bytes = total_recordings_bytes(&self.settings.storage.recordings_dir);
    }

    pub fn delete_media_batch(
        &mut self,
        match_ids: &[i64],
        clip_ids: &[i64],
        move_to_recycle_bin: bool,
    ) {
        let mut deleted_count = 0usize;
        let mut failed_count = 0usize;
        let mut freed_bytes = 0u64;

        let try_remove = |p: &Path| -> bool {
            crate::player_view::VideoPlayerView::invalidate_cache_for(p);
            crate::thumbnails::ThumbnailCache::invalidate_for(p);
            for attempt in 0..8 {
                if delete_file_with_mode(p, move_to_recycle_bin) {
                    return true;
                }
                if attempt < 7 {
                    std::thread::sleep(Duration::from_millis(80));
                }
            }
            false
        };

        for &id in match_ids {
            if self.converting_match_ids.contains(&id) || self.compiling_reel_match_ids.contains(&id) {
                failed_count += 1;
                continue;
            }
            if let Some(m) = self.matches.iter().find(|m| m.id == id).cloned() {
                let p = PathBuf::from(&m.video_path);
                let size = std::fs::metadata(&p).map(|md| md.len()).unwrap_or(m.file_size_bytes);
                if try_remove(&p) {
                    if self.db.delete_match(id).is_ok() {
                        deleted_count += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                } else {
                    log::warn!("Failed to delete locked match file: {}", p.display());
                    failed_count += 1;
                }
            }
        }
        for &id in clip_ids {
            if let Some(c) = self.clips.iter().find(|c| c.id == id).cloned() {
                let p = PathBuf::from(&c.file_path);
                let size = std::fs::metadata(&p).map(|md| md.len()).unwrap_or(c.file_size_bytes);
                if try_remove(&p) {
                    if self.db.delete_clip(id).is_ok() {
                        deleted_count += 1;
                        freed_bytes = freed_bytes.saturating_add(size);
                    }
                } else {
                    log::warn!("Failed to delete locked clip file: {}", p.display());
                    failed_count += 1;
                }
            }
        }

        let lang = self.settings.language;
        if failed_count > 0 {
            let msg = if lang == app_config::AppLanguage::Vi {
                if deleted_count > 0 {
                    format!(
                        "Đã xóa {} video, nhưng {} file đang bị ffmpeg/ứng dụng khác mở nên chưa thể xóa. Hãy thử lại sau vài giây.",
                        deleted_count, failed_count
                    )
                } else {
                    "Không thể xóa: file video đang bị ffmpeg hoặc ứng dụng khác mở. Vui lòng chờ xử lý xong rồi thử lại.".to_string()
                }
            } else if deleted_count > 0 {
                format!(
                    "Deleted {} video(s), but {} file(s) are still open in FFmpeg or another app.",
                    deleted_count, failed_count
                )
            } else {
                "Cannot delete: file is still open in FFmpeg or another app. Please try again in a moment.".to_string()
            };
            self.banner_message = Some(msg.clone());
            self.show_toast(
                ToastKind::Warning,
                crate::i18n::tr(lang, "Delete Failed", "Không thể xóa file"),
                msg,
            );
        } else if deleted_count > 0 {
            let msg = if lang == app_config::AppLanguage::Vi {
                if move_to_recycle_bin {
                    format!("Đã chuyển {} video vào Thùng rác", deleted_count)
                } else {
                    format!("Đã xóa vĩnh viễn {} video", deleted_count)
                }
            } else {
                let noun = if deleted_count == 1 { "video" } else { "videos" };
                if move_to_recycle_bin {
                    format!("Moved {} {} to Recycle Bin", deleted_count, noun)
                } else {
                    format!("Deleted {} {} permanently", deleted_count, noun)
                }
            };
            self.banner_message = Some(msg.clone());
            self.show_toast(
                ToastKind::Bookmark,
                crate::i18n::tr(lang, "Library Updated", "Đã cập nhật Thư viện"),
                msg,
            );
        }
        self.refresh_library();
        self.used_storage_bytes = self.used_storage_bytes.saturating_sub(freed_bytes);
    }

    pub fn highlights_for(&self, match_db_id: i64) -> &[HighlightEventRecord] {
        self.highlights_cache
            .get(&match_db_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn refresh_capabilities(&mut self) {
        if let Some(rec) = &self.recorder
            && let Ok(caps) = rec.probe_capabilities()
        {
            self.capabilities = caps;
        }
    }


    pub(super) fn sanitize_folder_name(name: &str) -> String {
        let cleaned: String = name
            .chars()
            .map(|c| match c {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => c,
            })
            .collect();
        let trimmed = cleaned.trim().trim_matches('.');
        if trimmed.is_empty() {
            "Other".to_string()
        } else {
            trimmed.to_string()
        }
    }

    pub(super) fn game_recordings_dir(&self, game_name: &str) -> PathBuf {
        self.settings
            .storage
            .recordings_dir
            .join(Self::sanitize_folder_name(game_name))
    }

    pub(super) fn game_clips_dir(&self, game_name: &str) -> PathBuf {
        self.game_recordings_dir(game_name).join("Clips")
    }


    pub fn start_ffmpeg_download(&mut self) {
        if self.ffmpeg_downloading {
            return;
        }
        self.ffmpeg_downloading = true;
        self.banner_message = Some("Downloading FFmpeg...".to_string());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = download_ffmpeg_blocking().map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::FfmpegDownloaded(res));
        });
    }


    pub fn save_instant_replay(&mut self) {
        let Some(replay) = self.recorder.as_ref().and_then(|r| r.replay_handle()) else {
            return;
        };
        let duration_ms = (self.settings.storage.replay_buffer_sec as i64) * 1000;
        let (game_id, game_name, map_name, game_mode, agent_name) =
            if let Some(m) = self.active_match.as_ref() {
                (
                    "valorant".to_string(),
                    "Valorant".to_string(),
                    m.map_name.clone(),
                    m.queue_mode.display_name().to_string(),
                    m.agent_name.clone(),
                )
            } else if let Some((gid, gname, _)) = self.active_game.as_ref() {
                (
                    gid.clone(),
                    gname.clone(),
                    gname.clone(),
                    "Replay".to_string(),
                    gname.clone(),
                )
            } else {
                (
                    "valorant".to_string(),
                    "Valorant".to_string(),
                    "Instant Replay".to_string(),
                    "Replay".to_string(),
                    "Replay".to_string(),
                )
            };
        let tx = self.bg_tx.clone();
        self.banner_message = Some("Saving Instant Replay...".to_string());
        self.show_toast(ToastKind::Bookmark, "Saving Replay...", "Writing buffer to disk");
        std::thread::spawn(move || {
            let res = replay
                .save_buffer()
                .map(|p| {
                    (
                        p.to_path_buf(),
                        duration_ms,
                        game_id,
                        game_name,
                        map_name,
                        game_mode,
                        agent_name,
                    )
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::ReplaySaved(res));
        });
    }

    pub fn share_clip_to_discord_async(&mut self, file_path: PathBuf, title: String) {
        let webhook = self.settings.storage.discord_webhook_url.clone();
        if webhook.trim().is_empty() {
            self.banner_message =
                Some("Set Discord Webhook URL in Settings -> Storage & Hotkeys".to_string());
            self.show_toast(
                ToastKind::Warning,
                "Webhook Not Set",
                "Configure Discord Webhook in Settings",
            );
            return;
        }
        let tx = self.bg_tx.clone();
        self.banner_message = Some(format!("Uploading {} to Discord...", title));
        std::thread::spawn(move || {
            let res = crate::share::upload_to_discord_webhook(&webhook, &file_path, &title)
                .map(|_| title)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::DiscordShared(res));
        });
    }

    pub fn repair_match_video_async(&mut self, match_db_id: i64) {
        if self.converting_match_ids.contains(&match_db_id) {
            return;
        }
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message = Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        let src_path = PathBuf::from(&m.video_path);
        if !src_path.is_file() {
            self.banner_message = Some("Video file not found on disk".to_string());
            return;
        }
        let target_mp4 = src_path.with_extension("mp4");
        let remove_old_src = src_path != target_mp4;
        self.converting_match_ids.insert(match_db_id);
        self.banner_message = Some(format!("Repairing video for {}...", m.map_name));
        self.show_toast(
            ToastKind::Bookmark,
            "Repairing Video...",
            format!("Re-encoding {} to clean CFR MP4", m.map_name),
        );
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let remuxed_vod = if repair_video_to_clean_mp4(&ffmpeg, &src_path, &target_mp4).is_ok() {
                if remove_old_src {
                    let _ = std::fs::remove_file(&src_path);
                }
                Some(target_mp4)
            } else {
                None
            };
            let _ = tx.send(BackgroundResult::AutoHighlightsProcessed {
                match_db_id,
                clips: Vec::new(),
                deleted_vod: None,
                remuxed_vod,
                finished_conversion: true,
            });
        });
    }

    pub fn export_clip_with_options_async(
        &mut self,
        match_db_id: Option<i64>,
        source_video: PathBuf,
        title: String,
        start_ms: i64,
        end_ms: i64,
        opts: ClipExportOptions,
    ) {
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message =
                Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let game_name = match_db_id
            .and_then(|id| self.matches.iter().find(|m| m.id == id))
            .map(|m| m.game_name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Valorant".to_string());
        let out_dir = self.game_clips_dir(&game_name);
        let safe_title: String = title
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let file_name = format!("{}_{}.mp4", safe_title, Utc::now().format("%Y%m%d_%H%M%S"));
        let out_path = out_dir.join(file_name);
        let tx = self.bg_tx.clone();
        self.clip_busy = true;
        self.banner_message = Some(format!("Cutting clip: {}...", title));
        self.show_toast(ToastKind::Bookmark, "Cutting Clip...", title.clone());

        std::thread::spawn(move || {
            let res = cut_clip_with_options(&ffmpeg, &source_video, &out_path, start_ms, end_ms, opts)
                .map(|_| {
                    let size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                    ClipRecord {
                        id: 0,
                        match_db_id,
                        title,
                        file_path: out_path.to_string_lossy().to_string(),
                        start_ms,
                        end_ms,
                        created_at_ms: Utc::now().timestamp_millis(),
                        file_size_bytes: size,
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::ClipExported(res));
        });
    }

    pub fn compile_match_reel_with_options_async(
        &mut self,
        match_db_id: i64,
        opts: ClipExportOptions,
    ) {
        let Some(ffmpeg) = self.ffmpeg_path.clone() else {
            self.banner_message =
                Some("FFmpeg not found — install it in Settings".to_string());
            self.show_toast(
                ToastKind::Warning,
                "FFmpeg Missing",
                "Install FFmpeg in Settings -> Storage & Hotkeys",
            );
            return;
        };
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        let highlights = self.db.list_highlights(match_db_id).unwrap_or_default();
        let ranges = build_merged_highlight_ranges(
            &highlights,
            self.settings.storage.highlight_lead_in_sec,
            self.settings.storage.highlight_lead_out_sec,
            self.settings.storage.merge_gap_sec,
            m.duration_ms,
        );
        if ranges.is_empty() {
            if !m.is_manual && m.score_display.is_empty() {
                self.sync_match_highlights_async(match_db_id, false);
                self.banner_message =
                    Some("Waiting for Riot server to finish match — Reel will auto-build".to_string());
                self.show_toast(
                    ToastKind::Bookmark,
                    "Waiting for Match Stats",
                    "Match still running on Riot server — Reel will auto-build when finished",
                );
            } else {
                self.banner_message =
                    Some("0 official kills in recording (Warmup doesn't count) — use Cut Clip or F9".to_string());
                self.show_toast(
                    ToastKind::Warning,
                    "No Kills or Bookmarks",
                    "0 official kills in recording (Warmup doesn't count) — use Cut Clip or F9",
                );
            }
            return;
        }

        let safe_map: String = m
            .map_name
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let out_path = self.game_clips_dir(&m.game_name).join(format!(
            "Highlight_{}_{}.mp4",
            safe_map,
            Utc::now().format("%Y%m%d_%H%M%S")
        ));
        let title = format!("{} · Highlight Reel ({} clips)", m.map_name, ranges.len());
        let vod_path = PathBuf::from(&m.video_path);
        let tx = self.bg_tx.clone();

        self.clip_busy = true;
        self.compiling_reel_match_ids.insert(match_db_id);
        self.banner_message = Some(format!("Compiling {}...", title));
        self.show_toast(
            ToastKind::Bookmark,
            "Compiling Highlight Reel...",
            format!("{} · {} clips", m.map_name, ranges.len()),
        );

        std::thread::spawn(move || {
            let res = compile_highlight_reel_with_options(&ffmpeg, &vod_path, &out_path, &ranges, opts)
                .map(|compiled_ms| {
                    let size = std::fs::metadata(&out_path).map(|meta| meta.len()).unwrap_or(0);
                    ClipRecord {
                        id: 0,
                        match_db_id: Some(match_db_id),
                        title,
                        file_path: out_path.to_string_lossy().to_string(),
                        start_ms: 0,
                        end_ms: compiled_ms,
                        created_at_ms: Utc::now().timestamp_millis(),
                        file_size_bytes: size,
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::HighlightReelCompiled(res));
        });
    }

    pub fn sync_match_highlights_async(&mut self, match_db_id: i64, manual: bool) {
        let Some(m) = self.matches.iter().find(|m| m.id == match_db_id).cloned() else {
            return;
        };
        if m.is_manual {
            return;
        }
        if manual {
            self.expired_unsynced_ids.remove(&match_db_id);
        }
        if self.syncing_match_ids.contains(&match_db_id) {
            if manual {
                self.show_toast(
                    ToastKind::Bookmark,
                    "Syncing Highlights...",
                    format!("Checking Riot match {}", m.map_name),
                );
            }
            return;
        }
        self.syncing_match_ids.insert(match_db_id);
        if manual {
            self.banner_message = Some(format!("Syncing match details for {}...", m.map_name));
        }
        let match_id = m.match_id.clone();
        let started_at_ms = m.started_at_ms;
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let status = probe_match_details_blocking(&match_id, started_at_ms)
                .map_err(|e| e.to_string());
            let _ = tx.send(BackgroundResult::MatchProbeFinished {
                match_db_id,
                status,
                manual,
            });
        });
    }

}

pub fn format_ms(ms: i64) -> String {
    let total_sec = (ms.max(0)) / 1000;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    format!("{:02}:{:02}", mins, secs)
}

pub fn open_in_explorer(path: &Path) {
    let _ = if path.is_dir() {
        std::process::Command::new("explorer").arg(path).spawn()
    } else {
        std::process::Command::new("explorer")
            .args(["/select,", path.to_string_lossy().as_ref()])
            .spawn()
    };
}

/// Opens a native Windows folder selection dialog and returns the chosen path.
pub fn pick_folder_dialog(initial: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let init_escaped = initial.to_string_lossy().replace('\'', "''");
        let script = format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
             Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $d.Description = 'Select Upscale Recordings Folder'; \
             $d.UseDescriptionForTitle = $true; \
             $d.ShowNewFolderButton = $true; \
             if (Test-Path '{}') {{ $d.SelectedPath = '{}' }}; \
             if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.SelectedPath }}",
            init_escaped, init_escaped
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if chosen.is_empty() {
            None
        } else {
            Some(PathBuf::from(chosen))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = initial;
        None
    }
}

/// Deletes a file either by moving it to the Windows Recycle Bin (`move_to_recycle_bin = true`)
/// or removing it permanently from disk (`move_to_recycle_bin = false`).
pub fn delete_file_with_mode(path: &Path, move_to_recycle_bin: bool) -> bool {
    if !path.exists() {
        return true;
    }
    if move_to_recycle_bin {
        return move_to_windows_recycle_bin(path);
    }
    std::fs::remove_file(path).is_ok()
}

fn move_to_windows_recycle_bin(path: &Path) -> bool {
    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: *mut core::ffi::c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut core::ffi::c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 0x0003;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    let wide: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain([0u16, 0u16])
        .collect();

    let mut op = ShFileOpStructW {
        hwnd: std::ptr::null_mut(),
        w_func: FO_DELETE,
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO | FOF_NOERRORUI,
        f_any_operations_aborted: 0,
        h_name_mappings: std::ptr::null_mut(),
        lpsz_progress_title: std::ptr::null(),
    };

    let rc = unsafe { SHFileOperationW(&mut op) };
    rc == 0 && op.f_any_operations_aborted == 0 && !path.exists()
}

