use crate::coordinator::{Coordinator, format_ms, open_in_explorer};
use crate::player_view::VideoPlayerView;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, ACCENT_CRIMSON_SOFT, BG_CARD, BG_HOVER, BG_RAISED,
    BG_SIDEBAR, HAIRLINE, HAIRLINE_STRONG, PIN_CYAN, PIN_GOLD, PIN_GOLD_SOFT, RADIUS_CARD,
    RADIUS_CONTROL,
    RADIUS_TAG, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, font_semibold,
};
use crate::ui::hero_art::load_blended_hero_texture;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    icon_square_button, keycap, primary_button, secondary_button, status_pill,
};
use crate::ui::{AppTab, LibraryFilter, SelectedMedia};
use app_config::{CaptureMode, HighlightEventRecord, HighlightKind};
use egui::{
    Color32, CornerRadius, Key, Mesh, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragTarget {
    None,
    Playhead,
    TrimIn,
    TrimOut,
}

pub struct TimelineState {
    pub show_kills: bool,
    pub show_multi: bool,
    pub show_clutch: bool,
    pub show_deaths: bool,
    pub show_bookmarks: bool,
    pub trim_in_ms: i64,
    pub trim_out_ms: i64,
    pub clip_title: String,
    pub initialized_for: Option<SelectedMedia>,
    pub drag_target: DragTarget,
    pub pending_delete: Option<SelectedMedia>,
    pub hero_texture: Option<egui::TextureHandle>,
    pub hero_load_attempted: bool,
    pub previewing_trim: bool,
    pub last_drag_seek: Option<Instant>,
    pub export_game_audio: bool,
    pub export_discord_audio: bool,
    pub export_desktop_audio: bool,
    pub export_mic_audio: bool,
    pub export_vertical_9_16: bool,
    pub export_vertical_mode: media_manager::VerticalMode,
    pub highlight_modal_match_id: Option<i64>,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            show_kills: true,
            show_multi: true,
            show_clutch: true,
            show_deaths: true,
            show_bookmarks: true,
            trim_in_ms: 0,
            trim_out_ms: 15_000,
            clip_title: "Valorant Highlight".to_string(),
            initialized_for: None,
            drag_target: DragTarget::None,
            pending_delete: None,
            hero_texture: None,
            hero_load_attempted: false,
            previewing_trim: false,
            last_drag_seek: None,
            export_game_audio: true,
            export_discord_audio: true,
            export_desktop_audio: true,
            export_mic_audio: true,
            export_vertical_9_16: false,
            export_vertical_mode: media_manager::VerticalMode::BlurBackground,
            highlight_modal_match_id: None,
        }
    }
}

impl TimelineState {
    pub fn clear_textures(&mut self) {
        self.hero_texture = None;
        self.hero_load_attempted = false;
    }
}

pub fn draw_player_and_timeline(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    selected: &mut Option<SelectedMedia>,
    active_filter: &mut LibraryFilter,
    tl: &mut TimelineState,
    active_tab: &mut AppTab,
) {
    let Some(sel) = selected.clone() else {
        draw_readiness_slate(ui, coord, tl, active_tab);
        return;
    };

    let media = match &sel {
        SelectedMedia::Match(id) => {
            let Some(m) = coord.matches.iter().find(|m| m.id == *id).cloned() else {
                *selected = None;
                return;
            };
            let hl = coord.highlights_for(m.id).to_vec();
            let sub = if m.is_manual {
                format!("{} · {}", m.agent_name, format_ms(m.duration_ms))
            } else if m.score_display.is_empty() {
                let wait_text = if coord.riot_state == riot_detector::SessionLoopState::Offline {
                    "Open Riot Client to sync K/D/A & Build Reel"
                } else {
                    "Waiting for Riot server to finish match…"
                };
                format!("{} · {} · {}", m.game_mode, m.agent_name, wait_text)
            } else {
                format!(
                    "{} · {} · K/D/A {}/{}/{}",
                    m.game_mode, m.agent_name, m.kills, m.deaths, m.assists
                )
            };
            (
                m.map_name.clone(),
                sub,
                m.score_display.clone(),
                m.won,
                m.starred,
                PathBuf::from(&m.video_path),
                Some(m.id),
                m.is_manual,
                m.duration_ms,
                hl,
            )
        }
        SelectedMedia::Clip(id) => {
            let Some(c) = coord.clips.iter().find(|c| c.id == *id).cloned() else {
                *selected = None;
                return;
            };
            let dur = (c.end_ms - c.start_ms).max(0);
            let mb = (c.file_size_bytes as f64) / (1024.0 * 1024.0);
            (
                c.title.clone(),
                format!("MP4 Clip · {} · {:.1} MB", format_ms(dur), mb),
                String::new(),
                None,
                false,
                PathBuf::from(&c.file_path),
                c.match_db_id,
                true,
                dur,
                Vec::new(),
            )
        }
    };

    let (
        title,
        subtitle,
        score,
        won,
        starred,
        path,
        match_db_id,
        is_manual,
        db_duration_ms,
        highlights,
    ) = media;

    if tl.initialized_for.as_ref() != Some(&sel) {
        tl.initialized_for = Some(sel.clone());
        tl.pending_delete = None;
        tl.drag_target = DragTarget::None;
        tl.previewing_trim = false;
        tl.last_drag_seek = None;
        tl.trim_in_ms = 0;
        tl.trim_out_ms = db_duration_ms.max(1_000).min(20_000);
        tl.clip_title = title.clone();
    }

    draw_media_header(
        ui,
        coord,
        &sel,
        &title,
        &subtitle,
        &score,
        won,
        starred,
        &path,
        is_manual,
        &highlights,
        selected,
        active_filter,
        player,
        tl,
    );

    ui.add_space(8.0);

    let is_recording_this = matches!(sel, SelectedMedia::Match(id) if coord.is_recording() && coord.active_match_db_id == Some(id));
    let is_converting_this = matches!(sel, SelectedMedia::Match(id) if coord.converting_match_ids.contains(&id));
    if is_recording_this || is_converting_this {
        if player.opened_path().is_some() || player.is_preparing_preview() {
            player.unload();
        }
        let status_title = if is_recording_this {
            "Recording in progress…"
        } else {
            "Finalizing & verifying MP4…"
        };
        let status_sub = if is_recording_this {
            "Stop recording to open this video in the player."
        } else {
            "Waiting for FFmpeg conversion to finish so the video plays cleanly."
        };
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, HAIRLINE))
            .corner_radius(CornerRadius::same(RADIUS_CARD))
            .inner_margin(24.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(status_title)
                        .font(font_semibold(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(status_sub).size(12.5).color(TEXT_SECONDARY));
            });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        return;
    }

    player.poll_pending_open(ui.ctx());
    if player.opened_path() != Some(path.as_path())
        && let Err(err) = player.open(&path, false)
    {
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, HAIRLINE))
            .corner_radius(CornerRadius::same(RADIUS_CARD))
            .inner_margin(24.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("Failed to open video file: {}", err))
                        .size(14.0)
                        .color(SIGNAL_REC),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(path.to_string_lossy().as_ref())
                        .monospace()
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, Some(Icon::Refresh), "Retry").clicked() {
                        VideoPlayerView::invalidate_cache_for(&path);
                        player.clear_error();
                    }
                    if let SelectedMedia::Match(mid) = sel
                        && coord.ffmpeg_path.is_some()
                        && path.is_file()
                        && secondary_button(ui, None, "Repair Video (Re-encode MP4)").clicked()
                    {
                        player.unload();
                        VideoPlayerView::invalidate_cache_for(&path);
                        coord.repair_match_video_async(mid);
                    }
                });
            });
        return;
    }

    let duration_ms = player.duration_ms().max(db_duration_ms).max(1_000);
    let pos_ms = player.position_ms().clamp(0, duration_ms);

    if tl.previewing_trim && player.is_playing() {
        if pos_ms >= tl.trim_out_ms {
            player.toggle_play_pause();
            player.seek_ms(tl.trim_in_ms);
            tl.previewing_trim = false;
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }

    if !ui.ctx().egui_wants_keyboard_input() {
        ui.input(|i| {
            if i.key_pressed(Key::Space) {
                tl.previewing_trim = false;
                player.toggle_play_pause();
            }
            if i.key_pressed(Key::I) {
                set_trim_start(tl, pos_ms, duration_ms);
            }
            if i.key_pressed(Key::O) {
                set_trim_end(tl, pos_ms, duration_ms);
            }
            if i.key_pressed(Key::ArrowLeft) {
                tl.previewing_trim = false;
                player.seek_ms((pos_ms - 5_000).max(0));
            }
            if i.key_pressed(Key::ArrowRight) {
                tl.previewing_trim = false;
                player.seek_ms((pos_ms + 5_000).min(duration_ms));
            }
        });
    }

    let avail = ui.available_size();
    let reserve_h = if highlights.is_empty() { 236.0 } else { 304.0 };
    let video_h = (avail.y - reserve_h).clamp(200.0, 540.0);
    let video_w = avail.x.max(320.0);
    let ppp = ui.ctx().pixels_per_point();
    player.set_target_display_size((video_w * ppp) as u32, (video_h * ppp) as u32);

    let (video_rect, video_resp) =
        ui.allocate_exact_size(vec2(video_w, video_h), Sense::click());
    let p = ui.painter();
    p.rect_filled(video_rect, CornerRadius::same(RADIUS_CARD), BG_SIDEBAR);

    if let Some(tex) = player.update_frame(ui.ctx()) {
        let tex_size = tex.resolution_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).max(0.1);
        let box_aspect = video_rect.width() / video_rect.height().max(1.0);
        let draw_size = if box_aspect > aspect {
            vec2(video_rect.height() * aspect, video_rect.height())
        } else {
            vec2(video_rect.width(), video_rect.width() / aspect)
        };
        let draw_rect = Rect::from_center_size(video_rect.center(), draw_size);
        p.image(
            tex.id(),
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    if player.is_preparing_preview() {
        p.text(
            video_rect.center() + vec2(0.0, 42.0),
            egui::Align2::CENTER_CENTER,
            "Preparing clip preview...",
            egui::FontId::proportional(13.0),
            TEXT_SECONDARY,
        );
    } else if !player.is_playing() {
        let badge_bg = Color32::from_rgba_unmultiplied(8, 9, 12, 220);
        p.circle_filled(video_rect.center(), 26.0, badge_bg);
        p.circle_stroke(video_rect.center(), 26.0, Stroke::new(1.0, HAIRLINE_STRONG));
        paint_icon(
            p,
            Rect::from_center_size(video_rect.center(), vec2(20.0, 20.0)),
            Icon::Play,
            TEXT_PRIMARY,
        );
    }

    if let Some(err) = player.last_error() {
        p.text(
            Pos2::new(video_rect.left() + 14.0, video_rect.bottom() - 14.0),
            egui::Align2::LEFT_BOTTOM,
            err,
            egui::FontId::proportional(12.0),
            SIGNAL_REC,
        );
    }

    p.rect_stroke(
        video_rect,
        CornerRadius::same(RADIUS_CARD),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    if video_resp.clicked() {
        tl.previewing_trim = false;
        player.toggle_play_pause();
    }

    if let Some(err_text) = player.last_error().map(str::to_string) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Decode error: {}", err_text)).size(12.0).color(SIGNAL_REC));
            if secondary_button(ui, Some(Icon::Refresh), "Reload").clicked() {
                player.unload();
                VideoPlayerView::invalidate_cache_for(&path);
            }
            if let SelectedMedia::Match(mid) = sel
                && coord.ffmpeg_path.is_some()
                && path.is_file()
                && secondary_button(ui, None, "Repair Video").clicked()
            {
                player.unload();
                VideoPlayerView::invalidate_cache_for(&path);
                coord.repair_match_video_async(mid);
            }
        });
    }

    ui.add_space(10.0);
    draw_custom_scrubber(ui, player, tl, &highlights, pos_ms, duration_ms);

    ui.add_space(8.0);
    draw_transport_and_export_bar(
        ui,
        coord,
        player,
        tl,
        &highlights,
        match_db_id,
        &path,
        pos_ms,
        duration_ms,
    );

    if !highlights.is_empty() {
        ui.add_space(8.0);
        draw_highlight_jump_strip(ui, coord, player, tl, &highlights, &title, duration_ms);
    }

    draw_highlight_confirm_modal(ui, coord, tl);
}

#[allow(clippy::too_many_arguments)]
fn draw_media_header(
    ui: &mut Ui,
    coord: &mut Coordinator,
    sel: &SelectedMedia,
    title: &str,
    subtitle: &str,
    score: &str,
    won: Option<bool>,
    starred: bool,
    path: &Path,
    is_manual: bool,
    highlights: &[HighlightEventRecord],
    selected: &mut Option<SelectedMedia>,
    active_filter: &mut LibraryFilter,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(font_semibold(18.0))
                .color(TEXT_PRIMARY),
        );
        if !score.is_empty() {
            let sc_color = match won {
                Some(true) => SEMANTIC_POS,
                Some(false) => SIGNAL_REC,
                None => TEXT_SECONDARY,
            };
            ui.label(RichText::new(score).monospace().size(15.0).color(sc_color));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(subtitle)
                .monospace()
                .size(12.5)
                .color(TEXT_MUTED),
        );

        let is_converting = match sel {
            SelectedMedia::Match(id) => coord.converting_match_ids.contains(id),
            SelectedMedia::Clip(_) => false,
        };
        let is_compiling = match sel {
            SelectedMedia::Match(id) => coord.compiling_reel_match_ids.contains(id),
            SelectedMedia::Clip(_) => false,
        };
        let is_busy_media = is_converting || is_compiling;
        if is_converting {
            status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Converting MP4…");
        } else if is_compiling {
            status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Compiling…");
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let confirming = !is_busy_media && tl.pending_delete.as_ref() == Some(sel);
            if confirming {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Cancel").size(12.5).color(TEXT_SECONDARY),
                        )
                        .fill(BG_RAISED),
                    )
                    .clicked()
                {
                    tl.pending_delete = None;
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Confirm Delete").size(12.5).color(Color32::WHITE),
                        )
                        .fill(ACCENT_CRIMSON),
                    )
                    .clicked()
                {
                    player.unload();
                    let mut remove_err: Option<String> = None;
                    if path.exists() {
                        for attempt in 0..4 {
                            match std::fs::remove_file(path) {
                                Ok(()) => {
                                    remove_err = None;
                                    break;
                                }
                                Err(e) => {
                                    remove_err = Some(e.to_string());
                                    if attempt < 3 {
                                        std::thread::sleep(std::time::Duration::from_millis(45));
                                    }
                                }
                            }
                        }
                    }
                    if let Some(err) = remove_err
                        && path.exists()
                    {
                        coord.banner_message =
                            Some(format!("Cannot delete file (in use): {}", err));
                        tl.pending_delete = None;
                        return;
                    }
                    match sel {
                        SelectedMedia::Match(id) => {
                            let _ = coord.db.delete_match(*id);
                        }
                        SelectedMedia::Clip(id) => {
                            let _ = coord.db.delete_clip(*id);
                        }
                    }
                    tl.pending_delete = None;
                    *selected = None;
                    coord.refresh_library();
                    return;
                }
            } else {
                let del_clicked = ui
                    .add_enabled_ui(!is_busy_media, |ui| {
                        let tip = if is_busy_media {
                            "Wait for MP4 conversion to finish before deleting"
                        } else {
                            "Delete recording"
                        };
                        icon_square_button(ui, Icon::Trash, TEXT_MUTED, tip).clicked()
                    })
                    .inner;
                if del_clicked && !is_busy_media {
                    tl.pending_delete = Some(sel.clone());
                }
            }

            if icon_square_button(ui, Icon::Folder, TEXT_SECONDARY, "Show in Explorer").clicked() {
                open_in_explorer(path);
            }

            if matches!(sel, SelectedMedia::Clip(_)) {
                if secondary_button(ui, None, "Discord")
                    .on_hover_text("Upload clip to Discord Webhook")
                    .clicked()
                {
                    coord.share_clip_to_discord_async(path.to_path_buf(), title.to_string());
                }
                if secondary_button(ui, None, "Copy")
                    .on_hover_text("Copy clip file to clipboard (Ctrl+V in Discord)")
                    .clicked()
                {
                    match crate::share::copy_file_to_clipboard(path) {
                        Ok(()) => {
                            coord.banner_message =
                                Some("Clip copied to clipboard — Ctrl+V in Discord!".to_string());
                        }
                        Err(e) => {
                            coord.banner_message = Some(format!("Copy failed: {}", e));
                        }
                    }
                }
            }

            if let SelectedMedia::Match(id) = sel {
                let (star_icon, star_tint) = if starred {
                    (Icon::StarFilled, PIN_GOLD)
                } else {
                    (Icon::StarOutline, TEXT_SECONDARY)
                };
                if icon_square_button(ui, star_icon, star_tint, "Favorite match").clicked() {
                    let _ = coord.db.set_starred(*id, !starred);
                    coord.refresh_library();
                }

                if !is_manual
                    && icon_square_button(
                        ui,
                        Icon::Refresh,
                        TEXT_SECONDARY,
                        "Sync Valorant kills & deaths",
                    )
                    .clicked()
                {
                    coord.sync_match_highlights_async(*id, true);
                }

                let existing_reel = coord
                    .clips
                    .iter()
                    .find(|c| c.match_db_id == Some(*id) && c.title.contains("Highlight Reel"))
                    .cloned();
                if let Some(reel) = existing_reel
                    && secondary_button(ui, Some(Icon::Play), "View Reel")
                        .on_hover_text("Open compiled Highlight Reel")
                        .clicked()
                {
                    player.unload();
                    *active_filter = LibraryFilter::Clips;
                    *selected = Some(SelectedMedia::Clip(reel.id));
                }
                if (!is_manual || !highlights.is_empty())
                    && ui
                        .add_enabled_ui(!coord.clip_busy && !is_busy_media, |ui| {
                            secondary_button(ui, Some(Icon::Scissors), "Create Highlight")
                                .on_hover_text("Choose audio & export options to build a Highlight Reel")
                        })
                        .inner
                        .clicked()
                {
                    tl.highlight_modal_match_id = Some(*id);
                }
            }
        });
    });
}

fn draw_custom_scrubber(
    ui: &mut Ui,
    player: &VideoPlayerView,
    tl: &mut TimelineState,
    highlights: &[HighlightEventRecord],
    pos_ms: i64,
    duration_ms: i64,
) {
    let w = ui.available_width().max(240.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 68.0), Sense::click_and_drag());
    let p = ui.painter();

    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), BG_CARD);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );

    let pad_x = 12.0;
    let track_left = rect.left() + pad_x;
    let track_right = rect.right() - pad_x;
    let track_w = (track_right - track_left).max(1.0);

    let ms_to_x = |ms: i64| -> f32 {
        let ratio = (ms as f32 / duration_ms as f32).clamp(0.0, 1.0);
        track_left + ratio * track_w
    };
    let x_to_ms = |x: f32| -> i64 {
        let ratio = ((x - track_left) / track_w).clamp(0.0, 1.0);
        (ratio * duration_ms as f32) as i64
    };

    let track_rect = Rect::from_min_max(
        Pos2::new(track_left, rect.bottom() - 16.0),
        Pos2::new(track_right, rect.bottom() - 10.0),
    );
    p.rect_filled(track_rect, 3.0, BG_RAISED);

    let in_x = ms_to_x(tl.trim_in_ms);
    let out_x = ms_to_x(tl.trim_out_ms).max(in_x + 4.0);
    let dim_fill = Color32::from_rgba_premultiplied(0, 0, 0, 75);
    if in_x > track_left + 1.0 {
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(track_left, rect.top() + 4.0),
                Pos2::new(in_x, rect.bottom() - 4.0),
            ),
            2.0,
            dim_fill,
        );
    }
    if out_x < track_right - 1.0 {
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(out_x, rect.top() + 4.0),
                Pos2::new(track_right, rect.bottom() - 4.0),
            ),
            2.0,
            dim_fill,
        );
    }

    let trim_band = Rect::from_min_max(
        Pos2::new(in_x, rect.top() + 4.0),
        Pos2::new(out_x, rect.bottom() - 4.0),
    );
    p.rect_filled(trim_band, 2.0, ACCENT_CRIMSON_SOFT);
    p.line_segment(
        [Pos2::new(in_x, trim_band.top()), Pos2::new(out_x, trim_band.top())],
        Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
    );
    p.line_segment(
        [Pos2::new(in_x, trim_band.bottom()), Pos2::new(out_x, trim_band.bottom())],
        Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
    );

    let cur_x = ms_to_x(pos_ms);
    let played_rect = Rect::from_min_max(
        track_rect.min,
        Pos2::new(cur_x.max(track_left), track_rect.bottom()),
    );
    p.rect_filled(played_rect, 3.0, ACCENT_CRIMSON);

    let hover_pos = resp.hover_pos();
    let mut hovered_marker: Option<&HighlightEventRecord> = None;
    if let Some(hp) = hover_pos
        && hp.y < track_rect.top() - 4.0
        && (hp.x - in_x).abs() > 14.0
        && (hp.x - out_x).abs() > 14.0
    {
        hovered_marker = highlights
            .iter()
            .filter(|e| e.kind != HighlightKind::RoundStart && should_show_event(e.kind, tl))
            .filter(|e| (ms_to_x(e.video_offset_ms) - hp.x).abs() <= 12.0)
            .min_by_key(|e| (ms_to_x(e.video_offset_ms) - hp.x).abs() as i32);
    }

    let mut last_round_label_x = -100.0f32;
    for ev in highlights {
        if ev.kind == HighlightKind::RoundStart {
            let rx = ms_to_x(ev.video_offset_ms);
            p.line_segment(
                [
                    Pos2::new(rx, rect.top() + 6.0),
                    Pos2::new(rx, rect.bottom() - 6.0),
                ],
                Stroke::new(1.0, HAIRLINE),
            );
            if rx - last_round_label_x > 28.0 {
                p.text(
                    Pos2::new(rx + 3.0, rect.top() + 6.0),
                    egui::Align2::LEFT_TOP,
                    format!("R{}", ev.round_num),
                    egui::FontId::monospace(10.0),
                    TEXT_MUTED,
                );
                last_round_label_x = rx;
            }
            continue;
        }
        if !should_show_event(ev.kind, tl) {
            continue;
        }
        let px = ms_to_x(ev.video_offset_ms);
        let color = event_color(ev.kind);
        let is_hovered = hovered_marker.is_some_and(|h| h.video_offset_ms == ev.video_offset_ms && h.kind == ev.kind);
        if ev.kind == HighlightKind::Death {
            let h = if is_hovered { 10.0 } else { 6.0 };
            p.line_segment(
                [
                    Pos2::new(px, track_rect.top() - h),
                    Pos2::new(px, track_rect.top()),
                ],
                Stroke::new(if is_hovered { 2.5 } else { 1.5 }, color),
            );
        } else {
            let stem_top = rect.top() + 20.0;
            p.line_segment(
                [Pos2::new(px, stem_top + 4.0), Pos2::new(px, track_rect.top())],
                Stroke::new(if is_hovered { 2.0 } else { 1.2 }, color),
            );
            if matches!(ev.kind, HighlightKind::Ace | HighlightKind::Clutch) {
                let d = if is_hovered { 6.5 } else { 4.8 };
                let pts = vec![
                    Pos2::new(px, stem_top - d),
                    Pos2::new(px + d, stem_top),
                    Pos2::new(px, stem_top + d),
                    Pos2::new(px - d, stem_top),
                ];
                p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            } else {
                p.circle_filled(Pos2::new(px, stem_top), if is_hovered { 6.0 } else { 4.2 }, color);
            }
        }
    }

    draw_trim_handle(p, in_x, rect.top() + 4.0, rect.bottom() - 4.0, true);
    draw_trim_handle(p, out_x, rect.top() + 4.0, rect.bottom() - 4.0, false);

    p.line_segment(
        [Pos2::new(cur_x, rect.top() + 2.0), Pos2::new(cur_x, rect.bottom() - 2.0)],
        Stroke::new(1.5, TEXT_PRIMARY),
    );
    p.circle_filled(Pos2::new(cur_x, track_rect.center().y), 5.5, TEXT_PRIMARY);

    if resp.drag_started() || (resp.clicked() && tl.drag_target == DragTarget::None) {
        if let Some(pointer) = resp.interact_pointer_pos() {
            let dist_in = (pointer.x - in_x).abs();
            let dist_out = (pointer.x - out_x).abs();
            if dist_in <= 14.0 && dist_in <= dist_out {
                tl.drag_target = DragTarget::TrimIn;
                tl.previewing_trim = false;
            } else if dist_out <= 14.0 {
                tl.drag_target = DragTarget::TrimOut;
                tl.previewing_trim = false;
            } else if resp.clicked()
                && let Some(ev) = hovered_marker
            {
                tl.drag_target = DragTarget::None;
                tl.previewing_trim = false;
                let seek_to = (ev.video_offset_ms - 2_000).max(0);
                player.seek_ms(seek_to);
                tl.trim_in_ms = (ev.video_offset_ms - 2_500).max(0);
                tl.trim_out_ms = (ev.video_offset_ms + 1_500)
                    .min(duration_ms)
                    .max(tl.trim_in_ms + 500);
            } else {
                tl.drag_target = DragTarget::Playhead;
                tl.previewing_trim = false;
                player.seek_ms(x_to_ms(pointer.x));
            }
        }
    }

    if resp.dragged()
        && let Some(pointer) = resp.interact_pointer_pos()
    {
        let ms = x_to_ms(pointer.x);
        match tl.drag_target {
            DragTarget::TrimIn => {
                tl.trim_in_ms = ms.min(tl.trim_out_ms - 500).max(0);
                if player.is_playing() {
                    player.toggle_play_pause();
                }
                if tl
                    .last_drag_seek
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(45))
                {
                    player.seek_ms(tl.trim_in_ms);
                    tl.last_drag_seek = Some(Instant::now());
                }
            }
            DragTarget::TrimOut => {
                tl.trim_out_ms = ms.max(tl.trim_in_ms + 500).min(duration_ms);
                if player.is_playing() {
                    player.toggle_play_pause();
                }
                if tl
                    .last_drag_seek
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(45))
                {
                    player.seek_ms(tl.trim_out_ms);
                    tl.last_drag_seek = Some(Instant::now());
                }
            }
            DragTarget::Playhead => {
                player.seek_ms(ms);
            }
            DragTarget::None => {}
        }
    }

    if resp.drag_stopped() {
        match tl.drag_target {
            DragTarget::TrimIn => player.seek_ms(tl.trim_in_ms),
            DragTarget::TrimOut => player.seek_ms(tl.trim_out_ms),
            DragTarget::Playhead | DragTarget::None => {}
        }
        tl.drag_target = DragTarget::None;
    }

    if let Some(hover) = resp.hover_pos() {
        let hover_ms = x_to_ms(hover.x);
        if (hover.x - in_x).abs() <= 14.0 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            resp.on_hover_text(format!(
                "Drag to adjust Clip Start ({})",
                format_ms_tenths(tl.trim_in_ms)
            ));
        } else if (hover.x - out_x).abs() <= 14.0 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            resp.on_hover_text(format!(
                "Drag to adjust Clip End ({})",
                format_ms_tenths(tl.trim_out_ms)
            ));
        } else {
            let nearest = highlights
                .iter()
                .filter(|e| e.kind != HighlightKind::RoundStart && should_show_event(e.kind, tl))
                .min_by_key(|e| (e.video_offset_ms - hover_ms).abs());
            if let Some(ev) = nearest
                && (ms_to_x(ev.video_offset_ms) - hover.x).abs() < 10.0
            {
                resp.on_hover_text(format!(
                    "{} · {}\n{}",
                    ev.title,
                    format_ms(ev.video_offset_ms),
                    ev.detail
                ));
            }
        }
    }
}

fn draw_trim_handle(p: &egui::Painter, x: f32, top: f32, bottom: f32, is_in: bool) {
    let tab_w = 7.0;
    let rect = if is_in {
        Rect::from_min_max(Pos2::new(x - tab_w * 0.5, top), Pos2::new(x + tab_w * 0.5, bottom))
    } else {
        Rect::from_min_max(Pos2::new(x - tab_w * 0.5, top), Pos2::new(x + tab_w * 0.5, bottom))
    };
    p.rect_filled(rect, 2.0, ACCENT_CRIMSON);
    p.line_segment(
        [Pos2::new(x, top + 6.0), Pos2::new(x, bottom - 6.0)],
        Stroke::new(1.5, TEXT_PRIMARY),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_transport_and_export_bar(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
    highlights: &[HighlightEventRecord],
    match_db_id: Option<i64>,
    path: &PathBuf,
    pos_ms: i64,
    duration_ms: i64,
) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let play_icon = if player.is_playing() {
                    Icon::Pause
                } else {
                    Icon::Play
                };
                let play_tip = if player.is_playing() { "Pause" } else { "Play" };
                if icon_square_button(ui, play_icon, TEXT_PRIMARY, play_tip).clicked() {
                    tl.previewing_trim = false;
                    player.toggle_play_pause();
                }
                keycap(ui, "Space");
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{} / {}", format_ms(pos_ms), format_ms(duration_ms)))
                        .monospace()
                        .size(13.0)
                        .color(TEXT_PRIMARY),
                );

                ui.add_space(8.0);
                let muted = player.is_muted();
                let vol_icon = if muted || player.volume() == 0.0 {
                    Icon::VolumeOff
                } else {
                    Icon::VolumeOn
                };
                if icon_square_button(ui, vol_icon, TEXT_SECONDARY, "Mute / Unmute").clicked() {
                    player.set_muted(!muted);
                }
                let mut vol = player.volume();
                if ui
                    .add(egui::Slider::new(&mut vol, 0.0..=1.0).show_value(false))
                    .changed()
                {
                    player.set_volume(vol);
                }
                if let Some(audio_warn) = player.last_warning().map(str::to_string) {
                    ui.label(
                        RichText::new("Audio warn")
                            .size(11.0)
                            .color(PIN_GOLD),
                    )
                    .on_hover_text(audio_warn);
                }

                if let Some(m_id) = match_db_id
                    && small_chip_button(ui, "+ Bookmark", false)
                        .on_hover_text("Pin a bookmark at the current playhead")
                        .clicked()
                {
                    coord.add_bookmark_at_ms(m_id, pos_ms);
                }

                if !highlights.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        filter_pill(ui, &mut tl.show_deaths, "Deaths", ACCENT_CRIMSON);
                        filter_pill(ui, &mut tl.show_bookmarks, "Bookmarks", TEXT_PRIMARY);
                        filter_pill(ui, &mut tl.show_kills, "1K", SEMANTIC_POS);
                        filter_pill(ui, &mut tl.show_clutch, "Clutch", PIN_CYAN);
                        filter_pill(ui, &mut tl.show_multi, "Multi-kill", PIN_GOLD);
                    });
                }
            });

            ui.add_space(8.0);
            let div_w = ui.available_width();
            let (div_r, _) = ui.allocate_exact_size(vec2(div_w, 1.0), Sense::hover());
            ui.painter().rect_filled(div_r, 0.0, HAIRLINE);
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if small_chip_button(ui, "[ Start", false)
                    .on_hover_text("Set Clip Start at current playhead (I)")
                    .clicked()
                {
                    set_trim_start(tl, pos_ms, duration_ms);
                }
                keycap(ui, "I");
                if small_chip_button(ui, "-1s", false).clicked() {
                    tl.trim_in_ms = (tl.trim_in_ms - 1_000).max(0);
                    player.seek_ms(tl.trim_in_ms);
                }
                if small_chip_button(ui, &format_ms_tenths(tl.trim_in_ms), true)
                    .on_hover_text("Jump to Clip Start")
                    .clicked()
                {
                    player.seek_ms(tl.trim_in_ms);
                }
                if small_chip_button(ui, "+1s", false).clicked() {
                    tl.trim_in_ms = (tl.trim_in_ms + 1_000).min(tl.trim_out_ms - 500);
                    player.seek_ms(tl.trim_in_ms);
                }

                ui.label(RichText::new("—").color(TEXT_MUTED));

                if small_chip_button(ui, "-1s", false).clicked() {
                    tl.trim_out_ms = (tl.trim_out_ms - 1_000).max(tl.trim_in_ms + 500);
                    player.seek_ms(tl.trim_out_ms);
                }
                if small_chip_button(ui, &format_ms_tenths(tl.trim_out_ms), true)
                    .on_hover_text("Jump to Clip End")
                    .clicked()
                {
                    player.seek_ms(tl.trim_out_ms);
                }
                if small_chip_button(ui, "+1s", false).clicked() {
                    tl.trim_out_ms = (tl.trim_out_ms + 1_000).min(duration_ms);
                    player.seek_ms(tl.trim_out_ms);
                }
                keycap(ui, "O");
                if small_chip_button(ui, "Set End ]", false)
                    .on_hover_text("Set Clip End at current playhead (O)")
                    .clicked()
                {
                    set_trim_end(tl, pos_ms, duration_ms);
                }

                if small_chip_button(ui, "±5s", false)
                    .on_hover_text("Select 5s before and after playhead")
                    .clicked()
                {
                    tl.trim_in_ms = (pos_ms - 5_000).max(0);
                    tl.trim_out_ms = (pos_ms + 5_000).min(duration_ms).max(tl.trim_in_ms + 500);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let clip_len = (tl.trim_out_ms - tl.trim_in_ms).max(0);
                    status_pill(
                        ui,
                        None,
                        ACCENT_CRIMSON_SOFT,
                        ACCENT_CRIMSON,
                        &format!("Clip {}", format_ms_tenths(clip_len)),
                    );
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(
                    egui::TextEdit::singleline(&mut tl.clip_title)
                        .desired_width(180.0)
                        .hint_text("Clip title"),
                );

                let game_icon = if tl.export_game_audio {
                    Icon::VolumeOn
                } else {
                    Icon::VolumeOff
                };
                if icon_toggle_button(
                    ui,
                    game_icon,
                    "Game",
                    tl.export_game_audio,
                    SEMANTIC_POS,
                )
                .on_hover_text("Include Game audio track when exporting")
                .clicked()
                {
                    tl.export_game_audio = !tl.export_game_audio;
                }
                if icon_toggle_button(
                    ui,
                    Icon::VolumeOn,
                    "Discord",
                    tl.export_discord_audio,
                    PIN_CYAN,
                )
                .on_hover_text("Include Discord voice track (Game & Discord mode)")
                .clicked()
                {
                    tl.export_discord_audio = !tl.export_discord_audio;
                }
                if icon_toggle_button(
                    ui,
                    Icon::Monitor,
                    "Desktop",
                    tl.export_desktop_audio,
                    PIN_GOLD,
                )
                .on_hover_text("Include Desktop system audio track (All Desktop mode)")
                .clicked()
                {
                    tl.export_desktop_audio = !tl.export_desktop_audio;
                }
                if icon_toggle_button(ui, Icon::Mic, "Mic", tl.export_mic_audio, SEMANTIC_POS)
                    .on_hover_text("Include Microphone track when exporting")
                    .clicked()
                {
                    tl.export_mic_audio = !tl.export_mic_audio;
                }
                if icon_toggle_button(
                    ui,
                    Icon::VerticalFrame,
                    "9:16 Shorts",
                    tl.export_vertical_9_16,
                    ACCENT_CRIMSON,
                )
                .on_hover_text("Export vertical 9:16 video for TikTok / Shorts")
                .clicked()
                {
                    tl.export_vertical_9_16 = !tl.export_vertical_9_16;
                }
                if tl.export_vertical_9_16 {
                    if icon_toggle_button(
                        ui,
                        Icon::VerticalFrame,
                        "Blur",
                        tl.export_vertical_mode == media_manager::VerticalMode::BlurBackground,
                        ACCENT_CRIMSON,
                    )
                    .on_hover_text("Keep 16:9 frame centered with blurred vertical background")
                    .clicked()
                    {
                        tl.export_vertical_mode = media_manager::VerticalMode::BlurBackground;
                    }
                    if icon_toggle_button(
                        ui,
                        Icon::VerticalFrame,
                        "Zoom",
                        tl.export_vertical_mode == media_manager::VerticalMode::ZoomCrop,
                        ACCENT_CRIMSON,
                    )
                    .on_hover_text("Zoom & crop center of video to fill 9:16 frame")
                    .clicked()
                    {
                        tl.export_vertical_mode = media_manager::VerticalMode::ZoomCrop;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cut_label = if coord.clip_busy {
                        "Cutting..."
                    } else {
                        "Cut Clip"
                    };
                    if primary_button(ui, Some(Icon::Scissors), cut_label).clicked()
                        && !coord.clip_busy
                    {
                        let opts = media_manager::ClipExportOptions {
                            include_game_audio: tl.export_game_audio,
                            include_discord_audio: tl.export_discord_audio,
                            include_desktop_audio: tl.export_desktop_audio,
                            include_mic_audio: tl.export_mic_audio,
                            mic_gain: 1.0,
                            vertical_9_16: tl.export_vertical_9_16,
                            vertical_mode: tl.export_vertical_mode,
                            crossfade: coord.settings.storage.reel_crossfade,
                        };
                        coord.export_clip_with_options_async(
                            match_db_id,
                            path.clone(),
                            tl.clip_title.clone(),
                            tl.trim_in_ms,
                            tl.trim_out_ms,
                            opts,
                        );
                    }

                    let preview_label = if tl.previewing_trim { "Stop" } else { "Preview" };
                    if secondary_button(ui, Some(Icon::Play), preview_label)
                        .on_hover_text("Play selected clip segment")
                        .clicked()
                    {
                        if tl.previewing_trim {
                            if player.is_playing() {
                                player.toggle_play_pause();
                            }
                            tl.previewing_trim = false;
                        } else {
                            player.seek_ms(tl.trim_in_ms);
                            if !player.is_playing() {
                                player.toggle_play_pause();
                            }
                            tl.previewing_trim = true;
                        }
                    }
                });
            });
        });
}

fn set_trim_start(tl: &mut TimelineState, pos_ms: i64, duration_ms: i64) {
    let clamped = pos_ms.clamp(0, duration_ms);
    tl.trim_in_ms = clamped;
    if tl.trim_out_ms <= clamped + 500 {
        tl.trim_out_ms = (clamped + 10_000).min(duration_ms);
        if tl.trim_out_ms <= clamped + 500 {
            tl.trim_in_ms = (tl.trim_out_ms - 500).max(0);
        }
    }
}

fn set_trim_end(tl: &mut TimelineState, pos_ms: i64, duration_ms: i64) {
    let clamped = pos_ms.clamp(0, duration_ms);
    tl.trim_out_ms = clamped;
    if tl.trim_in_ms >= clamped - 500 {
        tl.trim_in_ms = (clamped - 10_000).max(0);
        if tl.trim_out_ms <= tl.trim_in_ms + 500 {
            tl.trim_out_ms = (tl.trim_in_ms + 500).min(duration_ms);
        }
    }
}

fn small_chip_button(ui: &mut Ui, label: &str, mono: bool) -> Response {
    let font = if mono {
        egui::FontId::monospace(11.5)
    } else {
        egui::FontId::proportional(12.0)
    };
    let fg = if mono { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 12.0, 24.0), Sense::click());
    let bg = if resp.hovered() { BG_HOVER } else { BG_RAISED };
    let stroke = if resp.hovered() {
        HAIRLINE_STRONG
    } else {
        HAIRLINE
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_TAG), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_TAG),
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    p.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    resp
}

fn format_ms_tenths(ms: i64) -> String {
    let clamped = ms.max(0);
    let total_sec = clamped / 1000;
    let tenths = (clamped % 1000) / 100;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    format!("{:02}:{:02}.{}", mins, secs, tenths)
}

fn draw_highlight_jump_strip(
    ui: &mut Ui,
    coord: &Coordinator,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
    highlights: &[HighlightEventRecord],
    title: &str,
    duration_ms: i64,
) {
    egui::ScrollArea::horizontal()
        .id_salt("highlight_jump_chips")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for ev in highlights {
                    if !should_show_event(ev.kind, tl) || ev.kind == HighlightKind::RoundStart {
                        continue;
                    }
                    let color = event_color(ev.kind);
                    let ev_icon = event_icon(ev.kind);
                    let title_galley = ui.painter().layout_no_wrap(
                        ev.title.clone(),
                        font_semibold(12.5),
                        TEXT_PRIMARY,
                    );
                    let time_galley = ui.painter().layout_no_wrap(
                        format_ms(ev.video_offset_ms),
                        egui::FontId::monospace(11.5),
                        TEXT_MUTED,
                    );
                    let card_w = 30.0 + title_galley.size().x + 8.0 + time_galley.size().x + 12.0;
                    let (rect, resp) = ui.allocate_exact_size(vec2(card_w, 32.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let bg = if resp.hovered() { BG_HOVER } else { BG_CARD };
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
                    p.rect_stroke(
                        rect,
                        CornerRadius::same(RADIUS_CONTROL),
                        Stroke::new(1.0, if resp.hovered() { HAIRLINE_STRONG } else { HAIRLINE }),
                        egui::StrokeKind::Inside,
                    );
                    let icon_box = Rect::from_center_size(
                        Pos2::new(rect.left() + 15.0, rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    paint_icon(p, icon_box, ev_icon, color);
                    let title_x = rect.left() + 28.0;
                    let time_x = title_x + title_galley.size().x + 8.0;
                    p.galley(
                        Pos2::new(title_x, rect.center().y - title_galley.size().y * 0.5),
                        title_galley,
                        TEXT_PRIMARY,
                    );
                    p.galley(
                        Pos2::new(time_x, rect.center().y - time_galley.size().y * 0.5),
                        time_galley,
                        TEXT_MUTED,
                    );

                    if resp.clicked() {
                        let lead =
                            (coord.settings.storage.highlight_lead_in_sec * 1000.0) as i64;
                        let out_lead =
                            (coord.settings.storage.highlight_lead_out_sec * 1000.0) as i64;
                        let mut trim_start = (ev.video_offset_ms - lead).max(0);
                        let mut trim_end = (ev.video_offset_ms + out_lead).min(duration_ms);
                        let seek_to = if ev.kind == HighlightKind::Death {
                            (ev.video_offset_ms - 2_000).max(0)
                        } else {
                            if let Some(prev_death) = highlights
                                .iter()
                                .filter(|h| h.kind == HighlightKind::Death)
                                .map(|h| h.video_offset_ms)
                                .filter(|&d| d >= trim_start && d <= ev.video_offset_ms - 400)
                                .max()
                            {
                                let after_respawn =
                                    (prev_death + 2_600).min((ev.video_offset_ms - 1_200).max(0));
                                trim_start = trim_start.max(after_respawn);
                            }
                            if let Some(next_death) = highlights
                                .iter()
                                .filter(|h| h.kind == HighlightKind::Death)
                                .map(|h| h.video_offset_ms)
                                .filter(|&d| d >= ev.video_offset_ms && d <= trim_end)
                                .min()
                            {
                                trim_end = trim_end.min(next_death + 900);
                            }
                            (ev.video_offset_ms - 2_200).max(trim_start)
                        };
                        tl.previewing_trim = false;
                        player.seek_ms(seek_to);
                        if !player.is_playing() {
                            player.toggle_play_pause();
                        }
                        tl.trim_in_ms = trim_start;
                        tl.trim_out_ms = trim_end.max(trim_start + 500).min(duration_ms);
                        tl.clip_title = format!("{} - {}", title, ev.title);
                    }
                    if !ev.detail.is_empty() {
                        resp.on_hover_text(&ev.detail);
                    }
                }
            });
        });
}

fn filter_pill(ui: &mut Ui, enabled: &mut bool, label: &str, dot_color: Color32) {
    let fg = if *enabled { TEXT_PRIMARY } else { TEXT_MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 34.0, 28.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *enabled = !*enabled;
    }
    let bg = if *enabled {
        BG_RAISED
    } else if resp.hovered() {
        BG_HOVER
    } else {
        BG_CARD
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_TAG), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_TAG),
        Stroke::new(1.0, if *enabled { HAIRLINE_STRONG } else { HAIRLINE }),
        egui::StrokeKind::Inside,
    );
    let box_rect = Rect::from_center_size(Pos2::new(rect.left() + 13.0, rect.center().y), vec2(12.0, 12.0));
    if *enabled {
        p.rect_filled(box_rect, CornerRadius::same(3), dot_color);
        let c = box_rect.center();
        p.line_segment(
            [Pos2::new(c.x - 3.0, c.y + 0.2), Pos2::new(c.x - 0.8, c.y + 2.6)],
            Stroke::new(1.6, BG_SIDEBAR),
        );
        p.line_segment(
            [Pos2::new(c.x - 0.8, c.y + 2.6), Pos2::new(c.x + 3.4, c.y - 2.4)],
            Stroke::new(1.6, BG_SIDEBAR),
        );
    } else {
        p.rect_stroke(
            box_rect,
            CornerRadius::same(3),
            Stroke::new(1.0, TEXT_MUTED),
            egui::StrokeKind::Inside,
        );
    }
    p.galley(
        Pos2::new(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

fn draw_readiness_slate(
    ui: &mut Ui,
    coord: &mut Coordinator,
    tl: &mut TimelineState,
    active_tab: &mut AppTab,
) {
    if !tl.hero_load_attempted {
        tl.hero_load_attempted = true;
        tl.hero_texture = load_blended_hero_texture(ui.ctx());
    }

    let enabled_modes = [
        coord.settings.modes.competitive,
        coord.settings.modes.premier,
        coord.settings.modes.unrated,
        coord.settings.modes.swiftplay,
        coord.settings.modes.spike_rush,
        coord.settings.modes.team_deathmatch,
        coord.settings.modes.deathmatch,
        coord.settings.modes.custom,
        coord.settings.modes.shooting_range,
    ]
    .into_iter()
    .filter(|v| *v)
    .count();

    let (w, h_res) = coord.settings.video.resolution.dimensions(1920, 1080);
    let video_summary = format!(
        "{}p {}fps · {}",
        h_res,
        coord.settings.video.fps,
        coord.settings.video.codec.label().replace("NVIDIA ", "")
    );
    let active_queues_summary = match coord.settings.capture_mode {
        CaptureMode::Manual => "Manual only".to_string(),
        _ => format!("{} queues active", enabled_modes),
    };

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CARD))
                    .inner_margin(20.0)
                    .show(ui, |ui| {
                        ui.set_max_width(780.0);

                        let bg_idx = ui.painter().add(egui::Shape::Noop);
                        let hero_resp = egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(12, 14))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height(180.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width(440.0);
                                    ui.horizontal(|ui| {
                                        let (dot_r, _) =
                                            ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                                        ui.painter().circle_filled(
                                            dot_r.center(),
                                            4.0,
                                            SEMANTIC_POS,
                                        );
                                        ui.label(
                                            RichText::new(
                                                "NVIDIA NVENC READY · ZERO FPS IMPACT",
                                            )
                                            .monospace()
                                            .size(11.0)
                                            .color(SEMANTIC_POS),
                                        );
                                    });
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("Automatic Valorant highlights")
                                            .font(font_semibold(24.0))
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "Captures matches in the background via WGC and pins every multi-kill, clutch, and ace directly onto your timeline.",
                                        )
                                        .size(13.5)
                                        .color(TEXT_SECONDARY),
                                    );
                                    ui.add_space(18.0);
                                    ui.horizontal(|ui| {
                                        let rec_label = if coord.is_recording() {
                                            "Stop Recording"
                                        } else {
                                            "Record Test Clip"
                                        };
                                        if primary_button(ui, Some(Icon::RecordDot), rec_label)
                                            .clicked()
                                            && let Err(err) = coord.toggle_manual_recording()
                                        {
                                            coord.banner_message =
                                                Some(format!("Record error: {}", err));
                                        }
                                        ui.add_space(4.0);
                                        if secondary_button(
                                            ui,
                                            Some(Icon::Monitor),
                                            "Video Settings",
                                        )
                                        .clicked()
                                        {
                                            *active_tab = AppTab::Settings;
                                        }
                                    });
                                });
                            });

                        if let Some(tex) = &tl.hero_texture {
                            let mut mesh = Mesh::with_texture(tex.id());
                            mesh.add_rect_with_uv(
                                hero_resp.response.rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            ui.painter().set(bg_idx, egui::Shape::mesh(mesh));
                        }

                        ui.add_space(14.0);
                        draw_timeline_preview_widget(ui, w, h_res, coord.settings.video.fps);

                        ui.add_space(14.0);
                        ui.columns(3, |cols| {
                            readiness_stat(
                                &mut cols[0],
                                "Valorant Status",
                                &coord.riot_status_text,
                            );
                            readiness_stat(&mut cols[1], "Output Pipeline", &video_summary);
                            readiness_stat(
                                &mut cols[2],
                                "Auto-Capture Queues",
                                &active_queues_summary,
                            );
                        });

                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(
                                    "Vanguard-safe Windows Graphics Capture · Hardware NVENC",
                                )
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("Record").size(12.0).color(TEXT_MUTED),
                                    );
                                    keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("Bookmark").size(12.0).color(TEXT_MUTED),
                                    );
                                    keycap(ui, &coord.settings.hotkeys.bookmark_key);
                                },
                            );
                        });
                    });
            });
        });
}

fn draw_timeline_preview_widget(ui: &mut Ui, width: u32, height: u32, fps: u32) {
    let w = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 96.0), Sense::hover());
    let p = ui.painter();

    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), BG_SIDEBAR);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );

    p.text(
        Pos2::new(rect.left() + 14.0, rect.top() + 10.0),
        egui::Align2::LEFT_TOP,
        format!("TIMELINE PREVIEW  ·  {}×{} {}FPS", width, height, fps),
        egui::FontId::monospace(10.5),
        TEXT_MUTED,
    );
    p.text(
        Pos2::new(rect.right() - 14.0, rect.top() + 10.0),
        egui::Align2::RIGHT_TOP,
        "ASCENT · COMPETITIVE · 13-9 · JETT 24/11/6",
        egui::FontId::monospace(11.0),
        SEMANTIC_POS,
    );

    let track_left = rect.left() + 14.0;
    let track_right = rect.right() - 14.0;
    let track_w = (track_right - track_left).max(1.0);
    let track_rect = Rect::from_min_max(
        Pos2::new(track_left, rect.bottom() - 20.0),
        Pos2::new(track_right, rect.bottom() - 14.0),
    );

    let wave_base_y = track_rect.top() - 4.0;
    let bar_count = 60usize;
    let bar_step = track_w / (bar_count as f32);
    for i in 0..bar_count {
        let ratio = (i as f32) / (bar_count as f32);
        let wave = ((i as f32 * 0.63).sin().abs() * 0.55
            + (i as f32 * 1.41).cos().abs() * 0.35
            + 0.1)
            .clamp(0.15, 1.0);
        let h = wave * 16.0;
        let x = track_left + (i as f32 + 0.5) * bar_step;
        let col = if (0.38..=0.56).contains(&ratio) {
            ACCENT_CRIMSON_BORDER
        } else {
            BG_HOVER
        };
        p.line_segment(
            [Pos2::new(x, wave_base_y - h), Pos2::new(x, wave_base_y)],
            Stroke::new(2.0, col),
        );
    }

    let in_x = track_left + track_w * 0.38;
    let out_x = track_left + track_w * 0.56;
    let trim_band = Rect::from_min_max(
        Pos2::new(in_x, rect.top() + 30.0),
        Pos2::new(out_x, rect.bottom() - 8.0),
    );
    p.rect_filled(trim_band, 2.0, ACCENT_CRIMSON_SOFT);
    p.line_segment(
        [Pos2::new(in_x, trim_band.top()), Pos2::new(out_x, trim_band.top())],
        Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
    );
    p.line_segment(
        [
            Pos2::new(in_x, trim_band.bottom()),
            Pos2::new(out_x, trim_band.bottom()),
        ],
        Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
    );

    p.rect_filled(track_rect, 3.0, BG_RAISED);
    let cur_x = track_left + track_w * 0.48;
    p.rect_filled(
        Rect::from_min_max(track_rect.min, Pos2::new(cur_x, track_rect.bottom())),
        3.0,
        ACCENT_CRIMSON,
    );

    for (pos_r, label) in [
        (0.06f32, "R1"),
        (0.28, "R5"),
        (0.49, "R9"),
        (0.71, "R15"),
        (0.89, "R20"),
    ] {
        let rx = track_left + track_w * pos_r;
        p.line_segment(
            [
                Pos2::new(rx, rect.top() + 30.0),
                Pos2::new(rx, rect.bottom() - 8.0),
            ],
            Stroke::new(1.0, HAIRLINE),
        );
        p.text(
            Pos2::new(rx + 3.0, rect.top() + 30.0),
            egui::Align2::LEFT_TOP,
            label,
            egui::FontId::monospace(9.5),
            TEXT_MUTED,
        );
    }

    let sample_pins = [
        (0.20f32, "2K", ACCENT_CRIMSON, false),
        (0.46, "ACE", PIN_GOLD, true),
        (0.73, "1v3 CLUTCH", PIN_CYAN, true),
        (0.90, "1K", SEMANTIC_POS, false),
    ];
    for (pos_r, label, color, diamond) in sample_pins {
        let px = track_left + track_w * pos_r;
        let stem_top = rect.top() + 45.0;
        p.line_segment(
            [Pos2::new(px, stem_top + 4.0), Pos2::new(px, track_rect.top())],
            Stroke::new(1.0, color),
        );
        if diamond {
            let d = 4.5;
            let pts = vec![
                Pos2::new(px, stem_top - d),
                Pos2::new(px + d, stem_top),
                Pos2::new(px, stem_top + d),
                Pos2::new(px - d, stem_top),
            ];
            p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        } else {
            p.circle_filled(Pos2::new(px, stem_top), 3.5, color);
        }
        p.text(
            Pos2::new(px + 6.0, stem_top),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::monospace(10.0),
            color,
        );
    }

    draw_trim_handle(p, in_x, trim_band.top(), trim_band.bottom(), true);
    draw_trim_handle(p, out_x, trim_band.top(), trim_band.bottom(), false);

    p.line_segment(
        [
            Pos2::new(cur_x, trim_band.top()),
            Pos2::new(cur_x, rect.bottom() - 6.0),
        ],
        Stroke::new(1.5, TEXT_PRIMARY),
    );
    p.circle_filled(Pos2::new(cur_x, track_rect.center().y), 4.5, TEXT_PRIMARY);
}

fn readiness_stat(ui: &mut Ui, label: &str, value: &str) {
    egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(label).size(12.0).color(TEXT_MUTED));
            ui.add_space(4.0);
            ui.label(
                RichText::new(value)
                    .font(font_semibold(13.5))
                    .color(TEXT_PRIMARY),
            );
        });
}

fn should_show_event(kind: HighlightKind, tl: &TimelineState) -> bool {
    match kind {
        HighlightKind::Kill => tl.show_kills,
        HighlightKind::MultiKill2
        | HighlightKind::MultiKill3
        | HighlightKind::MultiKill4
        | HighlightKind::Ace => tl.show_multi,
        HighlightKind::Clutch => tl.show_clutch,
        HighlightKind::Death => tl.show_deaths,
        HighlightKind::Bookmark => tl.show_bookmarks,
        HighlightKind::RoundStart => true,
    }
}

fn draw_highlight_confirm_modal(
    ui: &mut Ui,
    coord: &mut Coordinator,
    tl: &mut TimelineState,
) {
    let Some(match_id) = tl.highlight_modal_match_id else {
        return;
    };
    let mut open = true;
    let mut confirm = false;
    let mut cancel = false;

    egui::Window::new("Create Highlight Reel")
        .id(egui::Id::new("create_highlight_modal"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .fixed_size(vec2(380.0, 0.0))
        .frame(
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                .corner_radius(CornerRadius::same(RADIUS_CARD))
                .inner_margin(20.0),
        )
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new("Select audio tracks and format before compiling")
                    .size(13.0)
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(12.0);
            ui.checkbox(&mut tl.export_game_audio, "Include Game Audio");
            ui.add_space(4.0);
            ui.checkbox(&mut tl.export_discord_audio, "Include Discord Audio");
            ui.add_space(4.0);
            ui.checkbox(&mut tl.export_desktop_audio, "Include Desktop Audio");
            ui.add_space(4.0);
            ui.checkbox(&mut tl.export_mic_audio, "Include Microphone");
            ui.add_space(4.0);
            ui.checkbox(&mut tl.export_vertical_9_16, "Vertical 9:16 (TikTok / Shorts)");
            if tl.export_vertical_9_16 {
                ui.indent("vertical_mode_indent", |ui| {
                    ui.radio_value(
                        &mut tl.export_vertical_mode,
                        media_manager::VerticalMode::BlurBackground,
                        "Blur Background (16:9 centered)",
                    );
                    ui.radio_value(
                        &mut tl.export_vertical_mode,
                        media_manager::VerticalMode::ZoomCrop,
                        "Zoom to Fill 9:16 (Center Crop)",
                    );
                });
            }
            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut coord.settings.storage.reel_crossfade,
                    "Smooth Fade Transitions",
                )
                .changed()
            {
                let _ = coord.settings.save();
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, Some(Icon::Scissors), "Create Highlight").clicked() {
                        confirm = true;
                    }
                    if secondary_button(ui, None, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });

    if confirm {
        let opts = media_manager::ClipExportOptions {
            include_game_audio: tl.export_game_audio,
            include_discord_audio: tl.export_discord_audio,
            include_desktop_audio: tl.export_desktop_audio,
            include_mic_audio: tl.export_mic_audio,
            mic_gain: 1.0,
            vertical_9_16: tl.export_vertical_9_16,
            vertical_mode: tl.export_vertical_mode,
            crossfade: coord.settings.storage.reel_crossfade,
        };
        tl.highlight_modal_match_id = None;
        coord.compile_match_reel_with_options_async(match_id, opts);
    } else if cancel || !open {
        tl.highlight_modal_match_id = None;
    }
}

fn icon_toggle_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let fg = if active { TEXT_PRIMARY } else { TEXT_MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 38.0, 30.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let bg = if active {
        BG_RAISED
    } else if resp.hovered() {
        BG_HOVER
    } else {
        BG_CARD
    };
    let stroke = if active {
        accent.linear_multiply(0.55)
    } else {
        HAIRLINE
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL),
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        vec2(13.0, 13.0),
    );
    paint_icon(p, icon_rect, icon, if active { accent } else { TEXT_MUTED });
    p.galley(
        Pos2::new(rect.left() + 26.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp
}

fn event_icon(kind: HighlightKind) -> Icon {
    match kind {
        HighlightKind::Kill => Icon::Crosshair,
        HighlightKind::MultiKill2
        | HighlightKind::MultiKill3
        | HighlightKind::MultiKill4
        | HighlightKind::Ace => Icon::MultiBolt,
        HighlightKind::Clutch => Icon::Shield,
        HighlightKind::Death => Icon::DeathX,
        HighlightKind::Bookmark => Icon::BookmarkPin,
        HighlightKind::RoundStart => Icon::Play,
    }
}

fn event_color(kind: HighlightKind) -> Color32 {
    match kind {
        HighlightKind::Ace => PIN_GOLD,
        HighlightKind::MultiKill2 | HighlightKind::MultiKill3 | HighlightKind::MultiKill4 => {
            ACCENT_CRIMSON
        }
        HighlightKind::Clutch => PIN_CYAN,
        HighlightKind::Kill => SEMANTIC_POS,
        HighlightKind::Death => Color32::from_rgb(100, 108, 124),
        HighlightKind::Bookmark => TEXT_PRIMARY,
        HighlightKind::RoundStart => TEXT_MUTED,
    }
}
