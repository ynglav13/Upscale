use crate::coordinator::{Coordinator, format_ms, open_in_explorer};
use crate::i18n::tr;
use crate::player_view::VideoPlayerView;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, ACCENT_CRIMSON_SOFT, BG_CARD, BG_HOVER, BG_RAISED,
    BG_SIDEBAR, HAIRLINE, HAIRLINE_STRONG, PIN_CYAN, PIN_GOLD, PIN_GOLD_SOFT, RADIUS_CARD,
    RADIUS_CONTROL,
    RADIUS_TAG, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, font_semibold,
};
use crate::thumbnails::{STRIP_COLS, STRIP_FRAME_COUNT, STRIP_ROWS, ThumbnailCache};
use crate::ui::hero_art::load_blended_hero_texture;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    icon_square_button, keycap, primary_button, secondary_button, status_pill, toggle_switch,
};
use crate::ui::{AppTab, LibraryFilter, SelectedMedia};
use app_config::{CaptureMode, HighlightEventRecord, HighlightKind};
use egui::{
    Color32, CornerRadius, Key, Mesh, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragTarget {
    None,
    Playhead,
    TrimIn,
    TrimOut,
    TrimBand { grab_offset_ms: i64 },
    PendingMarker { press_pos: Pos2, offset_ms: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiscordFitPreset {
    #[default]
    Original,
    Discord10Mb,
    Discord25Mb,
}

impl DiscordFitPreset {
    pub fn target_mb(self) -> Option<f32> {
        match self {
            Self::Original => None,
            Self::Discord10Mb => Some(9.5),
            Self::Discord25Mb => Some(24.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Discord10Mb => "Discord 10MB",
            Self::Discord25Mb => "Discord 25MB",
        }
    }
}

pub struct TimelineState {
    pub show_kills: bool,
    pub show_multi: bool,
    pub show_clutch: bool,
    pub show_deaths: bool,
    pub show_bookmarks: bool,
    pub show_arrests: bool,
    pub show_evidence: bool,
    pub sidebar_collapsed: bool,
    pub skip_dead_time: bool,
    pub zoom_level: f32,
    pub zoom_center_ratio: f32,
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
    pub export_options_open: bool,
    pub export_fast_cut: bool,
    pub export_discord_fit: DiscordFitPreset,
    pub export_game_audio: bool,
    pub export_discord_audio: bool,
    pub export_desktop_audio: bool,
    pub export_mic_audio: bool,
    pub export_game_gain: f32,
    pub export_discord_gain: f32,
    pub export_desktop_gain: f32,
    pub export_mic_gain: f32,
    pub export_vertical_9_16: bool,
    pub export_vertical_mode: media_manager::VerticalMode,
    pub highlight_modal_match_id: Option<i64>,
    pub editing_highlight: Option<(i64, i64, String)>,
    apm_cache_key: (Option<SelectedMedia>, usize, i64, i64),
    apm_cache_vals: Vec<f32>,
    apm_cache_peak: f32,
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            show_kills: true,
            show_multi: true,
            show_clutch: true,
            show_deaths: true,
            show_bookmarks: true,
            show_arrests: true,
            show_evidence: true,
            sidebar_collapsed: false,
            skip_dead_time: false,
            zoom_level: 1.0,
            zoom_center_ratio: 0.5,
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
            export_options_open: false,
            export_fast_cut: true,
            export_discord_fit: DiscordFitPreset::Original,
            export_game_audio: true,
            export_discord_audio: true,
            export_desktop_audio: true,
            export_mic_audio: true,
            export_game_gain: 1.0,
            export_discord_gain: 1.0,
            export_desktop_gain: 1.0,
            export_mic_gain: 1.0,
            export_vertical_9_16: false,
            export_vertical_mode: media_manager::VerticalMode::BlurBackground,
            highlight_modal_match_id: None,
            editing_highlight: None,
            apm_cache_key: (None, 0, 0, 0),
            apm_cache_vals: Vec::new(),
            apm_cache_peak: 0.0,
        }
    }
}

impl TimelineState {
    pub fn clear_textures(&mut self) {
        self.hero_texture = None;
        self.hero_load_attempted = false;
    }

    pub fn visible_range_ms(&self, duration_ms: i64) -> (i64, i64) {
        let dur = duration_ms.max(1_000) as f32;
        let zoom = self.zoom_level.clamp(1.0, 8.0);
        if zoom <= 1.01 {
            return (0, duration_ms.max(1_000));
        }
        let span = dur / zoom;
        let half = span * 0.5;
        let center = (self.zoom_center_ratio * dur).clamp(half, (dur - half).max(half));
        let start = (center - half).max(0.0) as i64;
        let end = (center + half).min(dur) as i64;
        (start, end.max(start + 500))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_player_and_timeline(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    thumbs: &mut ThumbnailCache,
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
                if m.game_id == "valorant" {
                    let wait_text = if coord.riot_state == riot_detector::SessionLoopState::Offline {
                        "Open Riot Client to sync K/D/A & Build Reel"
                    } else {
                        "Waiting for Riot server to finish match…"
                    };
                    format!("{} · {} · {}", m.game_mode, m.agent_name, wait_text)
                } else {
                    format!("{} · {} · {}", m.game_name, m.game_mode, format_ms(m.duration_ms))
                }
            } else {
                format!(
                    "{} · {} · K/D/A {}/{}/{}",
                    m.game_mode, m.agent_name, m.kills, m.deaths, m.assists
                )
            };
            (
                m.game_id.clone(),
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
                "clip".to_string(),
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
        game_id,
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
        tl.editing_highlight = None;
        tl.drag_target = DragTarget::None;
        tl.previewing_trim = false;
        tl.last_drag_seek = None;
        tl.zoom_level = 1.0;
        tl.zoom_center_ratio = 0.5;
        tl.export_options_open = false;
        tl.trim_in_ms = 0;
        tl.trim_out_ms = db_duration_ms.max(1_000).min(20_000);
        tl.clip_title = title.clone();
    }

    draw_media_header(
        ui,
        coord,
        &sel,
        &game_id,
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
            "Finalizing MP4…"
        };
        let status_sub = if is_recording_this {
            "Stop recording to open in player."
        } else {
            "Waiting for FFmpeg conversion to finish."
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
                    RichText::new(format!("Failed to open video: {}", err))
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
                        && secondary_button(ui, None, "Repair Video").clicked()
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

    // Auto-Skip Dead Time: jump straight to next round when playhead enters a post-death wait
    if tl.skip_dead_time && !tl.previewing_trim && player.is_playing() {
        if let Some(next_round_ms) = find_dead_time_skip_target(&highlights, pos_ms) {
            player.seek_ms(next_round_ms);
        }
    }

    if !ui.ctx().egui_wants_keyboard_input() {
        ui.input(|i| {
            if i.key_pressed(Key::Space) || i.key_pressed(Key::K) {
                tl.previewing_trim = false;
                player.toggle_play_pause();
            }
            if i.key_pressed(Key::I) {
                set_trim_start(tl, pos_ms, duration_ms);
            }
            if i.key_pressed(Key::O) {
                set_trim_end(tl, pos_ms, duration_ms);
            }
            let seek_step = if i.modifiers.shift { 1_000 } else { 5_000 };
            if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::J) {
                tl.previewing_trim = false;
                player.seek_ms((pos_ms - seek_step).max(0));
            }
            if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::L) {
                tl.previewing_trim = false;
                player.seek_ms((pos_ms + seek_step).min(duration_ms));
            }
            if i.key_pressed(Key::Comma) {
                tl.previewing_trim = false;
                if player.is_playing() {
                    player.toggle_play_pause();
                }
                player.seek_ms((pos_ms - 33).max(0));
            }
            if i.key_pressed(Key::Period) {
                tl.previewing_trim = false;
                if player.is_playing() {
                    player.toggle_play_pause();
                }
                player.seek_ms((pos_ms + 33).min(duration_ms));
            }
            if i.key_pressed(Key::Home) {
                tl.previewing_trim = false;
                player.seek_ms(tl.trim_in_ms.clamp(0, duration_ms));
            }
            if i.key_pressed(Key::End) {
                tl.previewing_trim = false;
                player.seek_ms(tl.trim_out_ms.clamp(0, duration_ms));
            }
            if i.key_pressed(Key::M)
                && let Some(m_id) = match_db_id
            {
                coord.add_bookmark_at_ms(m_id, pos_ms);
            }
        });
    }

    let has_rounds = highlights.iter().any(|h| h.kind == HighlightKind::RoundStart);
    let avail = ui.available_size();
    let mut reserve_h = if highlights.is_empty() { 196.0 } else { 276.0 };
    if has_rounds {
        reserve_h += 40.0;
    }
    if tl.export_options_open {
        reserve_h += 82.0;
    }
    let video_h = (avail.y - reserve_h).clamp(180.0, 620.0);
    let video_w = avail.x.max(320.0);
    let ppp = ui.ctx().pixels_per_point();
    player.set_target_display_size((video_w * ppp) as u32, (video_h * ppp) as u32);

    let (video_rect, _) = ui.allocate_exact_size(vec2(video_w, video_h), Sense::hover());
    {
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
                video_rect.center() + vec2(0.0, 34.0),
                egui::Align2::CENTER_CENTER,
                "Preparing preview…",
                egui::FontId::proportional(13.0),
                TEXT_SECONDARY,
            );
        } else if !player.is_playing() {
            let play_center = video_rect.center() - vec2(0.0, 14.0);
            let badge_bg = Color32::from_rgba_unmultiplied(8, 9, 12, 210);
            p.circle_filled(play_center, 26.0, badge_bg);
            p.circle_stroke(play_center, 26.0, Stroke::new(1.0, HAIRLINE_STRONG));
            paint_icon(
                p,
                Rect::from_center_size(play_center, vec2(20.0, 20.0)),
                Icon::Play,
                TEXT_PRIMARY,
            );
        }

        if let Some(err) = player.last_error() {
            p.text(
                Pos2::new(video_rect.left() + 14.0, video_rect.bottom() - 64.0),
                egui::Align2::LEFT_BOTTOM,
                err,
                egui::FontId::proportional(12.0),
                SIGNAL_REC,
            );
        }
    }

    // Upper video region toggles Play/Pause on click
    let overlay_h = 58.0;
    let play_hit_rect = Rect::from_min_max(
        video_rect.min,
        Pos2::new(video_rect.right(), (video_rect.bottom() - overlay_h).max(video_rect.top())),
    );
    let play_resp = ui.interact(
        play_hit_rect,
        ui.make_persistent_id("video_play_surface"),
        Sense::click(),
    );
    if play_resp.clicked() {
        tl.previewing_trim = false;
        player.toggle_play_pause();
    }

    // Timeline 1: YouTube-style overlay bar docked inside the bottom of the video frame
    draw_youtube_video_overlay(
        ui,
        coord,
        player,
        thumbs,
        &path,
        tl,
        &highlights,
        match_db_id,
        video_rect,
        overlay_h,
        pos_ms,
        duration_ms,
    );

    ui.painter().rect_stroke(
        video_rect,
        CornerRadius::same(RADIUS_CARD),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );

    if let Some(err_text) = player.last_error().map(str::to_string) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Decode error: {}", err_text))
                    .size(12.0)
                    .color(SIGNAL_REC),
            );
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
    draw_custom_scrubber(ui, player, tl, &game_id, &highlights, pos_ms, duration_ms);

    if has_rounds {
        ui.add_space(6.0);
        draw_round_jump_strip(ui, player, tl, &highlights, pos_ms);
    }

    ui.add_space(8.0);
    draw_transport_and_export_bar(
        ui,
        coord,
        player,
        tl,
        &game_id,
        &highlights,
        match_db_id,
        &path,
        pos_ms,
        duration_ms,
    );

    if !highlights.is_empty() {
        ui.add_space(8.0);
        draw_highlight_jump_strip(ui, coord, player, tl, &game_id, &highlights, &title, duration_ms);
    }

    draw_highlight_confirm_modal(ui, coord, tl);
    draw_rename_highlight_modal(ui, coord, tl);
}

fn find_dead_time_skip_target(highlights: &[HighlightEventRecord], pos_ms: i64) -> Option<i64> {
    let last_death = highlights
        .iter()
        .filter(|e| e.kind == HighlightKind::Death && e.video_offset_ms <= pos_ms)
        .map(|e| e.video_offset_ms)
        .max()?;
    if pos_ms < last_death + 1_500 {
        return None;
    }
    let next_round = highlights
        .iter()
        .filter(|e| e.kind == HighlightKind::RoundStart && e.video_offset_ms > last_death)
        .map(|e| e.video_offset_ms)
        .min()?;
    if pos_ms < next_round - 600 {
        Some(next_round)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_media_header(
    ui: &mut Ui,
    coord: &mut Coordinator,
    sel: &SelectedMedia,
    game_id: &str,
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
        let sb_icon = if tl.sidebar_collapsed {
            Icon::ChevronRight
        } else {
            Icon::Library
        };
        let sb_tip = if tl.sidebar_collapsed {
            "Show Library sidebar"
        } else {
            "Hide Library sidebar"
        };
        if icon_square_button(ui, sb_icon, TEXT_SECONDARY, sb_tip).clicked() {
            tl.sidebar_collapsed = !tl.sidebar_collapsed;
        }
        ui.add_space(4.0);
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
        let sub_max_w = (ui.available_width() - 410.0).max(0.0);
        if sub_max_w > 60.0 {
            ui.allocate_ui_with_layout(
                vec2(sub_max_w, 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .monospace()
                                .size(12.5)
                                .color(TEXT_MUTED),
                        )
                        .truncate(),
                    );
                },
            );
        }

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
            status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Converting…");
        } else if is_compiling {
            status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Compiling…");
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let lang = coord.settings.language;
            let confirming = !is_busy_media && tl.pending_delete.as_ref() == Some(sel);
            if confirming {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr(lang, "Cancel", "Hủy"))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_RAISED),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    tl.pending_delete = None;
                }
                let recycle_clicked = ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr(lang, "Recycle Bin", "Thùng rác"))
                                .size(12.0)
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_RAISED)
                        .stroke(Stroke::new(1.0, HAIRLINE_STRONG)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                let perm_clicked = ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr(lang, "Delete Permanently", "Xóa vĩnh viễn"))
                                .size(12.0)
                                .color(Color32::WHITE),
                        )
                        .fill(ACCENT_CRIMSON),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
                if recycle_clicked || perm_clicked {
                    player.unload();
                    let use_recycle = recycle_clicked;
                    match sel {
                        SelectedMedia::Match(id) => {
                            coord.delete_media_batch(&[*id], &[], use_recycle);
                        }
                        SelectedMedia::Clip(id) => {
                            coord.delete_media_batch(&[], &[*id], use_recycle);
                        }
                    }
                    tl.pending_delete = None;
                    *selected = None;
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

            if icon_square_button(
                ui,
                Icon::Copy,
                TEXT_SECONDARY,
                "Copy video file to clipboard (Ctrl+V in Discord / Zalo / Messenger)",
            )
            .clicked()
            {
                match crate::coordinator::copy_file_to_clipboard(path) {
                    Ok(()) => {
                        coord.banner_message =
                            Some("Copied video file — press Ctrl+V in Discord, Zalo, or Messenger".to_string());
                    }
                    Err(e) => {
                        coord.banner_message = Some(format!("Copy failed: {}", e));
                    }
                }
            }

            if matches!(sel, SelectedMedia::Clip(_))
                && secondary_button(ui, Some(Icon::Share), "Discord")
                    .on_hover_text("Upload to Discord Webhook")
                    .clicked()
            {
                coord.share_clip_to_discord_async(path.to_path_buf(), title.to_string());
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
                    && game_id == "valorant"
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
                let lang = coord.settings.language;
                if let Some(reel) = existing_reel
                    && secondary_button(ui, Some(Icon::Play), tr(lang, "View Reel", "Xem Reel"))
                        .on_hover_text(tr(
                            lang,
                            "Open compiled Highlight Reel",
                            "Mở video Highlight Reel đã ghép",
                        ))
                        .clicked()
                {
                    player.unload();
                    *active_filter = LibraryFilter::Clips;
                    *selected = Some(SelectedMedia::Clip(reel.id));
                }
                if (!is_manual || !highlights.is_empty())
                    && ui
                        .add_enabled_ui(!coord.clip_busy && !is_busy_media, |ui| {
                            secondary_button(
                                ui,
                                Some(Icon::Scissors),
                                tr(lang, "Create Highlight", "Tạo Highlight"),
                            )
                            .on_hover_text(tr(
                                lang,
                                "Choose audio & export options to build a Highlight Reel",
                                "Chọn âm thanh & tùy chọn xuất để ghép Highlight Reel",
                            ))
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

#[allow(clippy::too_many_arguments)]
fn draw_youtube_video_overlay(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    thumbs: &mut ThumbnailCache,
    video_path: &Path,
    tl: &mut TimelineState,
    highlights: &[HighlightEventRecord],
    match_db_id: Option<i64>,
    video_rect: Rect,
    overlay_h: f32,
    pos_ms: i64,
    duration_ms: i64,
) {
    let has_dead_time = highlights.iter().any(|h| h.kind == HighlightKind::Death)
        && highlights.iter().any(|h| h.kind == HighlightKind::RoundStart);

    // Smooth dark bottom gradient scrim (YouTube-style)
    let scrim_h = overlay_h + 22.0;
    let scrim_top = (video_rect.bottom() - scrim_h).max(video_rect.top());
    let bands = 6usize;
    let band_h = (video_rect.bottom() - scrim_top) / bands as f32;
    for i in 0..bands {
        let t = (i + 1) as f32 / bands as f32;
        let alpha = (t * t * 218.0) as u8;
        let y0 = scrim_top + i as f32 * band_h;
        let y1 = if i + 1 == bands {
            video_rect.bottom()
        } else {
            y0 + band_h + 0.5
        };
        let rounding = if i + 1 == bands {
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: RADIUS_CARD,
                se: RADIUS_CARD,
            }
        } else {
            CornerRadius::ZERO
        };
        ui.painter().rect_filled(
            Rect::from_min_max(Pos2::new(video_rect.left(), y0), Pos2::new(video_rect.right(), y1)),
            rounding,
            Color32::from_rgba_unmultiplied(8, 10, 14, alpha),
        );
    }

    let overlay_rect = Rect::from_min_max(
        Pos2::new(video_rect.left() + 14.0, (video_rect.bottom() - overlay_h).max(video_rect.top())),
        Pos2::new(video_rect.right() - 14.0, video_rect.bottom() - 6.0),
    );

    ui.scope_builder(egui::UiBuilder::new().max_rect(overlay_rect), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;

            // YouTube-style thin progress bar (expands on hover)
            let bar_w = ui.available_width().max(100.0);
            let (bar_rect, bar_resp) =
                ui.allocate_exact_size(vec2(bar_w, 14.0), Sense::click_and_drag());
            let active = bar_resp.hovered() || bar_resp.dragged();
            if active {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let track_h = if active { 5.5 } else { 3.5 };
            let cy = bar_rect.center().y;
            let track_r = Rect::from_min_max(
                Pos2::new(bar_rect.left(), cy - track_h * 0.5),
                Pos2::new(bar_rect.right(), cy + track_h * 0.5),
            );
            let p = ui.painter();
            p.rect_filled(track_r, track_h * 0.5, Color32::from_white_alpha(60));

            let ratio = (pos_ms as f32 / duration_ms.max(1) as f32).clamp(0.0, 1.0);
            let cur_x = bar_rect.left() + ratio * bar_rect.width();
            p.rect_filled(
                Rect::from_min_max(track_r.min, Pos2::new(cur_x, track_r.bottom())),
                track_h * 0.5,
                ACCENT_CRIMSON,
            );
            if active {
                p.circle_filled(Pos2::new(cur_x, cy), 6.0, ACCENT_CRIMSON);
                p.circle_filled(Pos2::new(cur_x, cy), 2.5, Color32::WHITE);
            }

            if (bar_resp.clicked() || bar_resp.dragged())
                && let Some(ptr) = bar_resp.interact_pointer_pos()
            {
                let r = ((ptr.x - bar_rect.left()) / bar_rect.width().max(1.0)).clamp(0.0, 1.0);
                tl.previewing_trim = false;
                player.seek_ms((r * duration_ms as f32) as i64);
            }
            if let Some(hp) = bar_resp.hover_pos() {
                let r = ((hp.x - bar_rect.left()) / bar_rect.width().max(1.0)).clamp(0.0, 1.0);
                let hover_ms = (r * duration_ms as f32) as i64;
                let preview_w = 160.0_f32;
                let preview_h = 90.0_f32;
                let cx = hp
                    .x
                    .clamp(video_rect.left() + preview_w * 0.5 + 8.0, video_rect.right() - preview_w * 0.5 - 8.0);
                let bottom_y = bar_rect.top() - 10.0;
                if bottom_y - preview_h >= video_rect.top() + 4.0 {
                    let card_r = Rect::from_min_max(
                        Pos2::new(cx - preview_w * 0.5, bottom_y - preview_h),
                        Pos2::new(cx + preview_w * 0.5, bottom_y),
                    );
                    let fg = ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::unique("timeline_hover_preview"),
                    ));
                    fg.rect_filled(
                        card_r.expand(2.0),
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(10, 12, 16, 235),
                    );
                    if let Some(strip) = thumbs.hover_strip(video_path, duration_ms) {
                        let idx = ((r * STRIP_FRAME_COUNT as f32) as usize)
                            .min(STRIP_FRAME_COUNT - 1);
                        let col = idx % STRIP_COLS;
                        let row = idx / STRIP_COLS;
                        let u0 = col as f32 / STRIP_COLS as f32;
                        let u1 = (col + 1) as f32 / STRIP_COLS as f32;
                        let v0 = row as f32 / STRIP_ROWS as f32;
                        let v1 = (row + 1) as f32 / STRIP_ROWS as f32;
                        fg.image(
                            strip.id(),
                            card_r,
                            Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)),
                            Color32::WHITE,
                        );
                    } else {
                        fg.rect_filled(card_r, CornerRadius::same(6), BG_SIDEBAR);
                    }
                    fg.rect_stroke(
                        card_r.expand(2.0),
                        CornerRadius::same(8),
                        Stroke::new(1.0, Color32::from_white_alpha(48)),
                        egui::StrokeKind::Inside,
                    );
                    let ts_text = format_ms(hover_ms);
                    let galley = fg.layout_no_wrap(
                        ts_text,
                        egui::FontId::monospace(11.0),
                        Color32::WHITE,
                    );
                    let pill_w = galley.size().x + 12.0;
                    let pill_r = Rect::from_center_size(
                        Pos2::new(card_r.center().x, card_r.bottom() - 12.0),
                        vec2(pill_w, 18.0),
                    );
                    fg.rect_filled(
                        pill_r,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(8, 10, 14, 215),
                    );
                    fg.galley(
                        Pos2::new(
                            pill_r.center().x - galley.size().x * 0.5,
                            pill_r.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        Color32::WHITE,
                    );
                }
            }

            // Control row inside the video frame
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let play_icon = if player.is_playing() {
                    Icon::Pause
                } else {
                    Icon::Play
                };
                if overlay_icon_btn(ui, play_icon, Color32::WHITE, "Play / Pause (Space)").clicked()
                {
                    tl.previewing_trim = false;
                    player.toggle_play_pause();
                }

                let muted = player.is_muted();
                let vol_icon = if muted || player.volume() == 0.0 {
                    Icon::VolumeOff
                } else {
                    Icon::VolumeOn
                };
                let mute_tip = player.last_warning().unwrap_or("Mute");
                if overlay_icon_btn(ui, vol_icon, Color32::WHITE, mute_tip).clicked() {
                    player.set_muted(!muted);
                }

                let mut vol = player.volume();
                let (v_rect, v_resp) =
                    ui.allocate_exact_size(vec2(64.0, 20.0), Sense::click_and_drag());
                if v_resp.hovered() || v_resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if (v_resp.clicked() || v_resp.dragged())
                    && let Some(ptr) = v_resp.interact_pointer_pos()
                {
                    let new_vol = ((ptr.x - v_rect.left()) / v_rect.width()).clamp(0.0, 1.0);
                    if (new_vol - vol).abs() > 0.005 {
                        vol = new_vol;
                        player.set_volume(vol);
                    }
                }
                let vp = ui.painter();
                let track_h = 3.0;
                let cy = v_rect.center().y;
                let track_r = Rect::from_min_max(
                    Pos2::new(v_rect.left(), cy - track_h * 0.5),
                    Pos2::new(v_rect.right(), cy + track_h * 0.5),
                );
                vp.rect_filled(track_r, 1.5, Color32::from_white_alpha(64));
                let fill_x = v_rect.left() + v_rect.width() * vol.clamp(0.0, 1.0);
                vp.rect_filled(
                    Rect::from_min_max(track_r.min, Pos2::new(fill_x, track_r.max.y)),
                    1.5,
                    Color32::WHITE,
                );
                let thumb_r = if v_resp.hovered() || v_resp.dragged() { 5.0 } else { 4.0 };
                vp.circle_filled(Pos2::new(fill_x, cy), thumb_r, Color32::WHITE);

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{} / {}", format_ms(pos_ms), format_ms(duration_ms)))
                        .monospace()
                        .size(12.5)
                        .color(Color32::from_rgb(240, 242, 246)),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(m_id) = match_db_id
                        && overlay_icon_btn(
                            ui,
                            Icon::BookmarkPin,
                            Color32::WHITE,
                            "Bookmark (M)",
                        )
                        .clicked()
                    {
                        coord.add_bookmark_at_ms(m_id, pos_ms);
                    }

                    // Playback speed pill (click cycles 0.25x -> 0.5x -> 1x -> 1.5x -> 2x; right-click resets to 1x)
                    let cur_speed = player.speed();
                    let speed_label = if (cur_speed - 1.0).abs() < 0.01 {
                        "1x".to_string()
                    } else if (cur_speed - 0.25).abs() < 0.01 {
                        "0.25x".to_string()
                    } else if (cur_speed - 0.5).abs() < 0.01 {
                        "0.5x".to_string()
                    } else if (cur_speed - 1.5).abs() < 0.01 {
                        "1.5x".to_string()
                    } else {
                        "2x".to_string()
                    };
                    let speed_active = (cur_speed - 1.0).abs() >= 0.01;
                    let (sp_r, sp_resp) =
                        ui.allocate_exact_size(vec2(42.0, 22.0), Sense::click());
                    if sp_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let sp_bg = if speed_active {
                        ACCENT_CRIMSON_SOFT
                    } else if sp_resp.hovered() {
                        Color32::from_white_alpha(28)
                    } else {
                        Color32::from_white_alpha(14)
                    };
                    let sp_fg = if speed_active { ACCENT_CRIMSON } else { Color32::WHITE };
                    let sp_p = ui.painter();
                    sp_p.rect_filled(sp_r, CornerRadius::same(4), sp_bg);
                    let sp_g = sp_p.layout_no_wrap(speed_label, egui::FontId::monospace(11.5), sp_fg);
                    sp_p.galley(
                        Pos2::new(
                            sp_r.center().x - sp_g.size().x * 0.5,
                            sp_r.center().y - sp_g.size().y * 0.5,
                        ),
                        sp_g,
                        sp_fg,
                    );
                    if sp_resp.secondary_clicked() {
                        player.set_speed(1.0);
                    } else if sp_resp.clicked() {
                        let next = if cur_speed < 0.4 {
                            0.5
                        } else if cur_speed < 0.8 {
                            1.0
                        } else if cur_speed < 1.3 {
                            1.5
                        } else if cur_speed < 1.8 {
                            2.0
                        } else {
                            0.25
                        };
                        player.set_speed(next);
                    }
                    sp_resp.on_hover_text("Playback speed (click to cycle, right-click for 1x)");

                    if has_dead_time
                        && icon_toggle_button(
                            ui,
                            Icon::MultiBolt,
                            "Skip Dead",
                            tl.skip_dead_time,
                            PIN_GOLD,
                        )
                        .on_hover_text("Auto-skip dead time & jump to next round")
                        .clicked()
                    {
                        tl.skip_dead_time = !tl.skip_dead_time;
                    }
                });
            });
        });
    });
}

fn overlay_icon_btn(ui: &mut Ui, icon: Icon, tint: Color32, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            Color32::from_white_alpha(28),
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(15.0, 15.0)),
        icon,
        tint,
    );
    resp.on_hover_text(tip)
}

/// Computes smoothed Actions-Per-Minute intensity across `bins` buckets covering `[view_start, view_end]`.
fn compute_apm_curve(
    highlights: &[HighlightEventRecord],
    view_start_ms: i64,
    view_end_ms: i64,
    bins: usize,
) -> (Vec<f32>, f32) {
    let mut vals = vec![0.0f32; bins];
    let span = (view_end_ms - view_start_ms).max(1_000) as f32;
    let sigma_ms = (span * 0.032).clamp(6_000.0, 24_000.0);
    let inv_2sigma2 = 1.0 / (2.0 * sigma_ms * sigma_ms);
    // Scale Gaussian peak into approximate actions-per-minute units
    let apm_scale = 60_000.0 / (sigma_ms * 2.5066);

    for ev in highlights {
        let weight = match ev.kind {
            HighlightKind::Ace => 5.0,
            HighlightKind::MultiKill4 => 4.0,
            HighlightKind::MultiKill3 => 3.0,
            HighlightKind::MultiKill2 => 2.0,
            HighlightKind::Clutch => 3.2,
            HighlightKind::Kill => 1.2,
            HighlightKind::Bookmark => 1.0,
            HighlightKind::Death => 0.65,
            HighlightKind::RoundStart => 0.0,
        };
        if weight <= 0.0 {
            continue;
        }
        let ev_ms = ev.video_offset_ms as f32;
        if ev_ms < (view_start_ms as f32 - sigma_ms * 3.0)
            || ev_ms > (view_end_ms as f32 + sigma_ms * 3.0)
        {
            continue;
        }
        for (i, slot) in vals.iter_mut().enumerate() {
            let t = (i as f32 + 0.5) / (bins as f32);
            let sample_ms = view_start_ms as f32 + t * span;
            let d = sample_ms - ev_ms;
            *slot += weight * (-d * d * inv_2sigma2).exp() * apm_scale;
        }
    }

    let peak = vals.iter().copied().fold(0.0f32, f32::max);
    (vals, peak)
}

fn draw_custom_scrubber(
    ui: &mut Ui,
    player: &VideoPlayerView,
    tl: &mut TimelineState,
    game_id: &str,
    highlights: &[HighlightEventRecord],
    pos_ms: i64,
    duration_ms: i64,
) {
    let w = ui.available_width().max(240.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 96.0), Sense::click_and_drag());
    let p = ui.painter();

    let pad_x = 14.0;
    let track_left = rect.left() + pad_x;
    let track_right = rect.right() - pad_x;
    let track_w = (track_right - track_left).max(1.0);

    // Scroll-wheel / pinch zoom (1x..8x) anchored to cursor position, plus Shift+scroll / horizontal pan
    if resp.hovered() {
        let (scroll_delta, pinch_zoom, shift_held) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers.shift,
            )
        });

        let dur = duration_ms.max(1_000) as f32;
        if tl.zoom_level > 1.01 && (shift_held || scroll_delta.x.abs() > 0.5) {
            let pan_px = if scroll_delta.x.abs() > 0.5 {
                scroll_delta.x
            } else {
                scroll_delta.y
            };
            let span_ratio = 1.0 / tl.zoom_level.clamp(1.0, 8.0);
            let delta_ratio = -(pan_px / track_w) * span_ratio * 0.9;
            let half = span_ratio * 0.5;
            tl.zoom_center_ratio = (tl.zoom_center_ratio + delta_ratio).clamp(half, (1.0 - half).max(half));
        } else {
            let factor = if (pinch_zoom - 1.0).abs() > 0.002 {
                pinch_zoom.clamp(0.80, 1.25)
            } else if scroll_delta.y.abs() > 0.25 {
                (scroll_delta.y * 0.0045).exp().clamp(0.78, 1.28)
            } else {
                1.0
            };
            if (factor - 1.0).abs() > 0.001 {
                let old_zoom = tl.zoom_level.clamp(1.0, 8.0);
                let raw_new_zoom = (old_zoom * factor).clamp(1.0, 8.0);
                let new_zoom = if factor < 1.0 && raw_new_zoom < 1.03 {
                    1.0
                } else {
                    raw_new_zoom
                };
                if (new_zoom - old_zoom).abs() > 0.0005 {
                    if let Some(hp) = resp.hover_pos() {
                        let (vs, ve) = tl.visible_range_ms(duration_ms);
                        let ratio = ((hp.x - track_left) / track_w).clamp(0.0, 1.0);
                        let focus_ms = vs as f32 + ratio * (ve - vs) as f32;
                        let new_span = dur / new_zoom;
                        let half = new_span * 0.5;
                        let new_center = (focus_ms + (0.5 - ratio) * new_span)
                            .clamp(half, (dur - half).max(half));
                        tl.zoom_center_ratio = (new_center / dur).clamp(0.0, 1.0);
                    }
                    tl.zoom_level = new_zoom;
                }
            }
        }
    }

    let (view_start_ms, view_end_ms) = tl.visible_range_ms(duration_ms);
    let view_span_ms = (view_end_ms - view_start_ms).max(500) as f32;

    let ms_to_x = |ms: i64| -> f32 {
        let ratio = (ms - view_start_ms) as f32 / view_span_ms;
        track_left + ratio * track_w
    };
    let x_to_ms = |x: f32| -> i64 {
        let ratio = ((x - track_left) / track_w).clamp(0.0, 1.0);
        (view_start_ms as f32 + ratio * view_span_ms)
            .clamp(0.0, duration_ms as f32) as i64
    };

    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), BG_CARD);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );

    let track_rect = Rect::from_min_max(
        Pos2::new(track_left, rect.bottom() - 14.0),
        Pos2::new(track_right, rect.bottom() - 9.0),
    );
    p.rect_filled(track_rect, 2.5, BG_RAISED);

    // APM (Action Per Minute) smooth area chart behind markers
    let bins = 72usize;
    let apm_key = (
        tl.initialized_for.clone(),
        highlights.len(),
        view_start_ms,
        view_end_ms,
    );
    if tl.apm_cache_key != apm_key || tl.apm_cache_vals.len() != bins {
        let (vals, peak) = compute_apm_curve(highlights, view_start_ms, view_end_ms, bins);
        tl.apm_cache_key = apm_key;
        tl.apm_cache_vals = vals;
        tl.apm_cache_peak = peak;
    }
    let apm_vals = &tl.apm_cache_vals;
    let apm_peak = tl.apm_cache_peak;
    let chart_bottom = track_rect.top() - 2.0;
    let chart_top = rect.top() + 24.0;
    let chart_h = (chart_bottom - chart_top).max(16.0);
    if apm_peak > 0.01 {
        let step_w = track_w / (bins as f32);
        let mut curve_pts: Vec<Pos2> = Vec::with_capacity(bins + 2);
        for (i, &val) in apm_vals.iter().enumerate() {
            let norm = (val / apm_peak).clamp(0.0, 1.0);
            let h_bar = norm * chart_h;
            let x0 = track_left + i as f32 * step_w;
            let x_mid = x0 + step_w * 0.5;
            let y_top = chart_bottom - h_bar;
            curve_pts.push(Pos2::new(x_mid, y_top));
            if h_bar > 1.0 {
                let fill_col = if norm > 0.72 {
                    Color32::from_rgba_unmultiplied(245, 187, 68, 42)
                } else {
                    Color32::from_rgba_unmultiplied(255, 70, 85, 34)
                };
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, y_top), Pos2::new(x0 + step_w + 0.5, chart_bottom)),
                    0.0,
                    fill_col,
                );
            }
        }
        if curve_pts.len() >= 2 {
            p.add(egui::Shape::line(
                curve_pts,
                Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 92, 106, 175)),
            ));
        }
    }

    let in_x = ms_to_x(tl.trim_in_ms);
    let out_x = ms_to_x(tl.trim_out_ms).max(in_x + 4.0);
    let vis_in_x = in_x.clamp(track_left, track_right);
    let vis_out_x = out_x.clamp(track_left, track_right);
    let dim_fill = Color32::from_rgba_premultiplied(0, 0, 0, 68);
    if vis_in_x > track_left + 1.0 {
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(track_left, rect.top() + 4.0),
                Pos2::new(vis_in_x, rect.bottom() - 4.0),
            ),
            2.0,
            dim_fill,
        );
    }
    if vis_out_x < track_right - 1.0 {
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(vis_out_x, rect.top() + 4.0),
                Pos2::new(track_right, rect.bottom() - 4.0),
            ),
            2.0,
            dim_fill,
        );
    }

    if vis_out_x > vis_in_x {
        let trim_band = Rect::from_min_max(
            Pos2::new(vis_in_x, rect.top() + 4.0),
            Pos2::new(vis_out_x, rect.bottom() - 4.0),
        );
        p.rect_filled(trim_band, 2.0, ACCENT_CRIMSON_SOFT);
        p.line_segment(
            [Pos2::new(vis_in_x, trim_band.top()), Pos2::new(vis_out_x, trim_band.top())],
            Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
        );
        p.line_segment(
            [Pos2::new(vis_in_x, trim_band.bottom()), Pos2::new(vis_out_x, trim_band.bottom())],
            Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
        );
    }

    let cur_x = ms_to_x(pos_ms);
    let vis_cur_x = cur_x.clamp(track_left, track_right);
    if cur_x > track_left {
        let played_rect = Rect::from_min_max(
            track_rect.min,
            Pos2::new(vis_cur_x, track_rect.bottom()),
        );
        p.rect_filled(played_rect, 2.5, ACCENT_CRIMSON);
    }

    let pin_geom = |kind: HighlightKind| -> (f32, f32) {
        match kind {
            HighlightKind::Ace => (rect.top() + 29.0, 10.5),
            HighlightKind::MultiKill2
            | HighlightKind::MultiKill3
            | HighlightKind::MultiKill4
            | HighlightKind::Clutch => (rect.top() + 30.0, 9.5),
            HighlightKind::Death => (track_rect.top() - 10.5, 7.5),
            HighlightKind::Kill | HighlightKind::Bookmark | HighlightKind::RoundStart => {
                (rect.top() + 34.0, 8.5)
            }
        }
    };

    // Compact zoom controls in top-right: [ - ] [ 1.0x ] [ + ]
    let zoom_bar_y = rect.top() + 4.0;
    let zoom_btn_h = 18.0;
    let zoom_in_rect = Rect::from_min_size(Pos2::new(rect.right() - 24.0, zoom_bar_y), vec2(18.0, zoom_btn_h));
    let zoom_reset_rect = Rect::from_min_size(Pos2::new(zoom_in_rect.left() - 38.0, zoom_bar_y), vec2(36.0, zoom_btn_h));
    let zoom_out_rect = Rect::from_min_size(Pos2::new(zoom_reset_rect.left() - 20.0, zoom_bar_y), vec2(18.0, zoom_btn_h));
    let zoom_controls_rect = Rect::from_min_max(zoom_out_rect.min, zoom_in_rect.max);

    let find_marker_at = |pos: Pos2| -> Option<&HighlightEventRecord> {
        if zoom_controls_rect.expand(2.0).contains(pos) {
            return None;
        }
        highlights
            .iter()
            .filter(|e| {
                e.kind != HighlightKind::RoundStart
                    && should_show_event(e, game_id, tl)
                    && e.video_offset_ms >= view_start_ms
                    && e.video_offset_ms <= view_end_ms
            })
            .filter_map(|e| {
                let px = ms_to_x(e.video_offset_ms);
                let (pin_y, base_r) = pin_geom(e.kind);
                let dist_2d = (pos.x - px).hypot(pos.y - pin_y);
                let on_pin = dist_2d <= base_r + 8.5;
                let on_stem = (pos.x - px).abs() <= 11.0
                    && pos.y >= pin_y - base_r
                    && pos.y <= track_rect.top() + 2.0;
                if on_pin || on_stem {
                    // Prioritize direct pin hits over stem hits, then closest 2D distance
                    let score = if on_pin { dist_2d } else { dist_2d + 20.0 };
                    Some((e, score))
                } else {
                    None
                }
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(e, _)| e)
    };

    let hover_pos = resp.hover_pos();
    let hovered_marker = hover_pos.and_then(find_marker_at);

    let mut last_round_label_x = track_left + 108.0;
    for ev in highlights {
        if ev.kind != HighlightKind::RoundStart
            || ev.video_offset_ms < view_start_ms
            || ev.video_offset_ms > view_end_ms
        {
            continue;
        }
        let rx = ms_to_x(ev.video_offset_ms);
        p.line_segment(
            [
                Pos2::new(rx, rect.top() + 18.0),
                Pos2::new(rx, rect.bottom() - 5.0),
            ],
            Stroke::new(1.0, HAIRLINE),
        );
        if rx - last_round_label_x > 30.0 && rx < zoom_controls_rect.left() - 24.0 {
            p.text(
                Pos2::new(rx + 3.0, rect.top() + 5.0),
                egui::Align2::LEFT_TOP,
                format!("R{}", ev.round_num),
                egui::FontId::monospace(9.5),
                TEXT_MUTED,
            );
            last_round_label_x = rx;
        }
    }

    let ordered_events = highlights.iter().filter(|e| {
        e.kind != HighlightKind::RoundStart
            && should_show_event(e, game_id, tl)
            && e.video_offset_ms >= view_start_ms
            && e.video_offset_ms <= view_end_ms
    });
    for pass in 0..2 {
        for ev in ordered_events.clone() {
            let is_priority = matches!(
                ev.kind,
                HighlightKind::Ace
                    | HighlightKind::Clutch
                    | HighlightKind::MultiKill4
                    | HighlightKind::MultiKill3
                    | HighlightKind::MultiKill2
                    | HighlightKind::Bookmark
            );
            if (pass == 0 && is_priority) || (pass == 1 && !is_priority) {
                continue;
            }
            let px = ms_to_x(ev.video_offset_ms);
            let color = event_color_for(ev, game_id);
            let icon = event_icon_for(ev, game_id);
            let is_hovered = hovered_marker
                .is_some_and(|h| h.video_offset_ms == ev.video_offset_ms && h.kind == ev.kind);

            let (pin_y, base_r) = pin_geom(ev.kind);
            let r = if is_hovered { base_r + 2.0 } else { base_r };
            let center = Pos2::new(px, pin_y);

            if pin_y + r < track_rect.top() {
                p.line_segment(
                    [Pos2::new(px, pin_y + r), Pos2::new(px, track_rect.top())],
                    Stroke::new(
                        if is_hovered { 1.8 } else { 1.1 },
                        color.linear_multiply(0.75),
                    ),
                );
            }

            let fill = if is_hovered { BG_HOVER } else { BG_SIDEBAR };
            p.circle_filled(center, r, fill);
            p.circle_stroke(
                center,
                r,
                Stroke::new(if is_hovered { 1.8 } else { 1.2 }, color),
            );
            let icon_size = (r * 1.18).max(8.0);
            paint_icon(
                p,
                Rect::from_center_size(center, vec2(icon_size, icon_size)),
                icon,
                color,
            );
        }
    }

    if in_x >= track_left - 2.0 && in_x <= track_right + 2.0 {
        draw_trim_handle(p, in_x, rect.top() + 4.0, rect.bottom() - 4.0);
    }
    if out_x >= track_left - 2.0 && out_x <= track_right + 2.0 {
        draw_trim_handle(p, out_x, rect.top() + 4.0, rect.bottom() - 4.0);
    }

    if cur_x >= track_left - 2.0 && cur_x <= track_right + 2.0 {
        p.line_segment(
            [Pos2::new(cur_x, rect.top() + 2.0), Pos2::new(cur_x, rect.bottom() - 2.0)],
            Stroke::new(1.5, TEXT_PRIMARY),
        );
        p.circle_filled(Pos2::new(cur_x, track_rect.center().y), 5.5, TEXT_PRIMARY);
    }

    // Paint APM Peak badge above trim band/handles so trim at 00:00 never clips the text
    let apm_label = if apm_peak > 0.01 {
        format!("APM · Peak {:.1}/m", apm_peak)
    } else {
        "APM TIMELINE".to_string()
    };
    let apm_galley = p.layout_no_wrap(apm_label, egui::FontId::monospace(9.5), TEXT_SECONDARY);
    let apm_pill = Rect::from_min_size(
        Pos2::new(track_left, rect.top() + 4.0),
        vec2(apm_galley.size().x + 10.0, 16.0),
    );
    p.rect_filled(
        apm_pill,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(16, 16, 20, 215),
    );
    p.galley(
        Pos2::new(apm_pill.left() + 5.0, apm_pill.center().y - apm_galley.size().y * 0.5),
        apm_galley,
        TEXT_SECONDARY,
    );

    // Paint compact zoom controls in top-right
    let is_zoomed = tl.zoom_level > 1.02;
    let draw_zoom_btn = |r: Rect, label: &str, active: bool, enabled: bool| {
        let hovered = enabled && hover_pos.is_some_and(|hp| r.contains(hp));
        let bg = if hovered { BG_HOVER } else { BG_RAISED };
        let fg = if !enabled {
            TEXT_MUTED.linear_multiply(0.5)
        } else if active {
            PIN_GOLD
        } else if hovered {
            TEXT_PRIMARY
        } else {
            TEXT_SECONDARY
        };
        p.rect_filled(r, CornerRadius::same(4), bg);
        p.rect_stroke(
            r,
            CornerRadius::same(4),
            Stroke::new(1.0, if hovered { HAIRLINE_STRONG } else { HAIRLINE }),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(10.0),
            fg,
        );
    };
    draw_zoom_btn(zoom_out_rect, "-", false, is_zoomed);
    draw_zoom_btn(
        zoom_reset_rect,
        &format!("{:.1}x", tl.zoom_level),
        is_zoomed,
        is_zoomed,
    );
    draw_zoom_btn(zoom_in_rect, "+", false, tl.zoom_level < 7.95);

    let apply_button_zoom = |tl: &mut TimelineState, new_zoom: f32| {
        let clamped = if new_zoom < 1.05 { 1.0 } else { new_zoom.clamp(1.0, 8.0) };
        if clamped <= 1.01 {
            tl.zoom_level = 1.0;
            tl.zoom_center_ratio = 0.5;
        } else {
            let dur = duration_ms.max(1_000) as f32;
            let focus_ratio = (pos_ms as f32 / dur).clamp(0.0, 1.0);
            if tl.zoom_level <= 1.01 {
                tl.zoom_center_ratio = focus_ratio;
            }
            let half = 0.5 / clamped;
            tl.zoom_center_ratio = tl.zoom_center_ratio.clamp(half, (1.0 - half).max(half));
            tl.zoom_level = clamped;
        }
    };

    let jump_to_marker = |tl: &mut TimelineState, player: &VideoPlayerView, offset_ms: i64| {
        tl.drag_target = DragTarget::None;
        tl.previewing_trim = false;
        let seek_to = (offset_ms - 2_000).max(0);
        player.seek_ms(seek_to);
        tl.trim_in_ms = (offset_ms - 2_500).max(0);
        tl.trim_out_ms = (offset_ms + 1_500)
            .min(duration_ms)
            .max(tl.trim_in_ms + 500);
    };

    if resp.drag_started() || (resp.clicked() && tl.drag_target == DragTarget::None) {
        if let Some(pointer) = resp.interact_pointer_pos() {
            if zoom_controls_rect.contains(pointer) {
                if resp.clicked() {
                    if zoom_out_rect.contains(pointer) {
                        apply_button_zoom(tl, tl.zoom_level / 1.5);
                    } else if zoom_in_rect.contains(pointer) {
                        apply_button_zoom(tl, tl.zoom_level * 1.5);
                    } else if zoom_reset_rect.contains(pointer) {
                        apply_button_zoom(tl, 1.0);
                    }
                }
                return;
            }

            let hit_marker = find_marker_at(pointer);
            let dist_in = (pointer.x - in_x).abs();
            let dist_out = (pointer.x - out_x).abs();

            if let Some(ev) = hit_marker {
                if resp.clicked() {
                    jump_to_marker(tl, player, ev.video_offset_ms);
                } else {
                    // Wait to see if this is a jittery click (< 8px) or a deliberate drag
                    tl.drag_target = DragTarget::PendingMarker {
                        press_pos: pointer,
                        offset_ms: ev.video_offset_ms,
                    };
                    tl.previewing_trim = false;
                }
            } else if dist_in <= 12.0 && dist_in <= dist_out {
                tl.drag_target = DragTarget::TrimIn;
                tl.previewing_trim = false;
            } else if dist_out <= 12.0 {
                tl.drag_target = DragTarget::TrimOut;
                tl.previewing_trim = false;
            } else if resp.drag_started()
                && pointer.x > in_x + 12.0
                && pointer.x < out_x - 12.0
            {
                tl.drag_target = DragTarget::TrimBand {
                    grab_offset_ms: x_to_ms(pointer.x) - tl.trim_in_ms,
                };
                tl.previewing_trim = false;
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
            DragTarget::PendingMarker { press_pos, .. } => {
                if pointer.distance(press_pos) >= 8.0 {
                    tl.drag_target = DragTarget::Playhead;
                    player.seek_ms(ms);
                }
            }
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
            DragTarget::TrimBand { grab_offset_ms } => {
                let len = (tl.trim_out_ms - tl.trim_in_ms).max(500);
                let new_in = (ms - grab_offset_ms).clamp(0, (duration_ms - len).max(0));
                tl.trim_in_ms = new_in;
                tl.trim_out_ms = (new_in + len).min(duration_ms);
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
            DragTarget::Playhead => {
                player.seek_ms(ms);
            }
            DragTarget::None => {}
        }
    }

    if resp.drag_stopped() {
        match tl.drag_target {
            DragTarget::PendingMarker { offset_ms, .. } => {
                jump_to_marker(tl, player, offset_ms);
            }
            DragTarget::TrimIn | DragTarget::TrimBand { .. } => player.seek_ms(tl.trim_in_ms),
            DragTarget::TrimOut => player.seek_ms(tl.trim_out_ms),
            DragTarget::Playhead | DragTarget::None => {}
        }
        tl.drag_target = DragTarget::None;
    }

    if matches!(tl.drag_target, DragTarget::TrimBand { .. }) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if let Some(hover) = resp.hover_pos() {
        if zoom_out_rect.contains(hover) && is_zoomed {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text("Zoom out (Scroll down)");
        } else if zoom_in_rect.contains(hover) && tl.zoom_level < 7.95 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text("Zoom in (Scroll up · Shift+Scroll to pan)");
        } else if zoom_reset_rect.contains(hover) && is_zoomed {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text("Reset zoom (1.0x)");
        } else if let Some(ev) = hovered_marker {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            let tip = if ev.detail.is_empty() {
                format!("{} · {}", ev.title, format_ms(ev.video_offset_ms))
            } else {
                format!("{} · {}\n{}", ev.title, format_ms(ev.video_offset_ms), ev.detail)
            };
            resp.on_hover_text(tip);
        } else if (hover.x - in_x).abs() <= 12.0 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            resp.on_hover_text(format!("In · {}", format_ms_tenths(tl.trim_in_ms)));
        } else if (hover.x - out_x).abs() <= 12.0 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            resp.on_hover_text(format!("Out · {}", format_ms_tenths(tl.trim_out_ms)));
        } else if hover.x > in_x + 12.0 && hover.x < out_x - 12.0 {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            resp.on_hover_text(format!(
                "Drag to move clip ({} – {})",
                format_ms_tenths(tl.trim_in_ms),
                format_ms_tenths(tl.trim_out_ms)
            ));
        }
    }
}

fn draw_trim_handle(p: &egui::Painter, x: f32, top: f32, bottom: f32) {
    let rect = Rect::from_min_max(Pos2::new(x - 3.5, top), Pos2::new(x + 3.5, bottom));
    p.rect_filled(rect, 2.0, ACCENT_CRIMSON);
    p.line_segment(
        [Pos2::new(x, top + 6.0), Pos2::new(x, bottom - 6.0)],
        Stroke::new(1.5, TEXT_PRIMARY),
    );
}

fn draw_round_jump_strip(
    ui: &mut Ui,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
    highlights: &[HighlightEventRecord],
    pos_ms: i64,
) {
    let mut rounds: Vec<(i32, i64)> = highlights
        .iter()
        .filter(|e| e.kind == HighlightKind::RoundStart)
        .map(|e| (e.round_num, e.video_offset_ms))
        .collect();
    rounds.sort_by_key(|(r, _)| *r);
    rounds.dedup_by_key(|(r, _)| *r);
    if rounds.is_empty() {
        return;
    }

    let current_round = rounds
        .iter()
        .rev()
        .find(|(_, ms)| *ms <= pos_ms)
        .map(|(r, _)| *r);

    let scroll_out = egui::ScrollArea::horizontal()
        .id_salt("round_jump_strip")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (r_num, r_ms) in rounds {
                    let is_cur = current_round == Some(r_num);
                    // Highlight badge dot for rounds with Ace / Multi / Clutch / Kill
                    let badge_col = highlights
                        .iter()
                        .filter(|e| e.round_num == r_num && e.kind != HighlightKind::RoundStart)
                        .fold(None::<Color32>, |acc, e| match e.kind {
                            HighlightKind::Ace => Some(PIN_GOLD),
                            HighlightKind::MultiKill4
                            | HighlightKind::MultiKill3
                            | HighlightKind::MultiKill2 => {
                                if acc == Some(PIN_GOLD) {
                                    acc
                                } else {
                                    Some(ACCENT_CRIMSON)
                                }
                            }
                            HighlightKind::Clutch => acc.or(Some(PIN_CYAN)),
                            HighlightKind::Kill => acc.or(Some(SEMANTIC_POS)),
                            _ => acc,
                        });

                    let label = format!("R{}", r_num);
                    let fg = if is_cur { TEXT_PRIMARY } else { TEXT_SECONDARY };
                    let galley = ui
                        .painter()
                        .layout_no_wrap(label, egui::FontId::monospace(11.0), fg);
                    let dot_w = if badge_col.is_some() { 8.0 } else { 0.0 };
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(galley.size().x + 14.0 + dot_w, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let bg = if is_cur {
                        BG_RAISED
                    } else if resp.hovered() {
                        BG_HOVER
                    } else {
                        BG_CARD
                    };
                    let stroke = if is_cur {
                        ACCENT_CRIMSON_BORDER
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
                    let content_w = galley.size().x + dot_w;
                    let start_x = rect.center().x - content_w * 0.5;
                    p.galley(
                        Pos2::new(start_x, rect.center().y - galley.size().y * 0.5),
                        galley,
                        fg,
                    );
                    if let Some(dc) = badge_col {
                        p.circle_filled(
                            Pos2::new(start_x + content_w - 2.5, rect.center().y),
                            2.5,
                            dc,
                        );
                    }
                    if resp.clicked() {
                        tl.previewing_trim = false;
                        player.seek_ms(r_ms);
                    }
                }
            });
        });

    let max_scroll = (scroll_out.content_size.x - scroll_out.inner_rect.width()).max(0.0);
    if max_scroll > 4.0 && scroll_out.state.clamped_offset().x < max_scroll - 2.0 {
        let fade_w = 34.0;
        let r = scroll_out.inner_rect;
        let fade_rect = Rect::from_min_max(Pos2::new(r.right() - fade_w, r.top()), r.max);
        let mut mesh = Mesh::default();
        let c_trans = Color32::from_rgba_unmultiplied(BG_SIDEBAR.r(), BG_SIDEBAR.g(), BG_SIDEBAR.b(), 0);
        let c_solid = Color32::from_rgba_unmultiplied(BG_SIDEBAR.r(), BG_SIDEBAR.g(), BG_SIDEBAR.b(), 235);
        mesh.colored_vertex(fade_rect.left_top(), c_trans);
        mesh.colored_vertex(fade_rect.right_top(), c_solid);
        mesh.colored_vertex(fade_rect.right_bottom(), c_solid);
        mesh.colored_vertex(fade_rect.left_bottom(), c_trans);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_transport_and_export_bar(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
    game_id: &str,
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
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            // Clip trim, title, Options drawer, Preview & Cut Clip
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if small_chip_button(ui, &format!("In {}", format_ms_tenths(tl.trim_in_ms)), true)
                    .on_hover_text("Set Clip Start at playhead (I)")
                    .clicked()
                {
                    set_trim_start(tl, pos_ms, duration_ms);
                }
                ui.label(RichText::new("—").color(TEXT_MUTED));
                if small_chip_button(
                    ui,
                    &format!("Out {}", format_ms_tenths(tl.trim_out_ms)),
                    true,
                )
                .on_hover_text("Set Clip End at playhead (O)")
                .clicked()
                {
                    set_trim_end(tl, pos_ms, duration_ms);
                }

                let clip_len = (tl.trim_out_ms - tl.trim_in_ms).max(0);
                status_pill(
                    ui,
                    None,
                    ACCENT_CRIMSON_SOFT,
                    ACCENT_CRIMSON,
                    &format_ms_tenths(clip_len),
                );

                ui.add_space(4.0);
                let lang = coord.settings.language;
                ui.add(
                    egui::TextEdit::singleline(&mut tl.clip_title)
                        .desired_width(156.0)
                        .hint_text(tr(lang, "Clip title", "Tên clip")),
                );

                let opts_badge = if tl.export_vertical_9_16 {
                    "9:16"
                } else if tl.export_discord_fit != DiscordFitPreset::Original {
                    tl.export_discord_fit.label()
                } else {
                    tr(lang, "Options", "Tùy chọn")
                };
                if icon_toggle_button(
                    ui,
                    Icon::Sliders,
                    opts_badge,
                    tl.export_options_open
                        || tl.export_vertical_9_16
                        || tl.export_discord_fit != DiscordFitPreset::Original,
                    ACCENT_CRIMSON,
                )
                .on_hover_text(tr(
                    lang,
                    "Audio tracks, Fast Cut, 9:16 & Discord size",
                    "Kênh âm thanh, Cắt nhanh, 9:16 & kích thước Discord",
                ))
                .clicked()
                {
                    tl.export_options_open = !tl.export_options_open;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cut_label = if coord.clip_busy {
                        tr(lang, "Cutting…", "Đang cắt…")
                    } else {
                        tr(lang, "Cut Clip", "Cắt Clip")
                    };
                    if primary_button(ui, Some(Icon::Scissors), cut_label).clicked()
                        && !coord.clip_busy
                    {
                        let opts = media_manager::ClipExportOptions {
                            include_game_audio: tl.export_game_audio,
                            include_discord_audio: tl.export_discord_audio,
                            include_desktop_audio: tl.export_desktop_audio,
                            include_mic_audio: tl.export_mic_audio,
                            game_gain: tl.export_game_gain,
                            discord_gain: tl.export_discord_gain,
                            desktop_gain: tl.export_desktop_gain,
                            mic_gain: tl.export_mic_gain,
                            vertical_9_16: tl.export_vertical_9_16,
                            vertical_mode: tl.export_vertical_mode,
                            crossfade: coord.settings.storage.reel_crossfade,
                            fast_cut: tl.export_fast_cut,
                            target_size_mb: tl.export_discord_fit.target_mb(),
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

                    ui.add_space(4.0);
                    let preview_label = if tl.previewing_trim {
                        tr(lang, "Stop", "Dừng")
                    } else {
                        tr(lang, "Preview", "Xem thử")
                    };
                    if secondary_button(ui, Some(Icon::Play), preview_label)
                        .on_hover_text(tr(
                            lang,
                            "Play selected clip segment",
                            "Phát thử đoạn clip đã chọn",
                        ))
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

            if !highlights.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if game_id == "ready_or_not" {
                        filter_pill(ui, &mut tl.show_kills, Icon::Crosshair, "Suspect Down", SEMANTIC_POS);
                        filter_pill(ui, &mut tl.show_arrests, Icon::Shield, "Arrested", PIN_GOLD);
                        filter_pill(ui, &mut tl.show_evidence, Icon::StarFilled, "Evidence", PIN_CYAN);
                        filter_pill(
                            ui,
                            &mut tl.show_clutch,
                            Icon::Crown,
                            "Objectives",
                            Color32::from_rgb(168, 130, 255),
                        );
                        filter_pill(
                            ui,
                            &mut tl.show_bookmarks,
                            Icon::BookmarkPin,
                            "Marks",
                            TEXT_PRIMARY,
                        );
                        filter_pill(
                            ui,
                            &mut tl.show_deaths,
                            Icon::DeathX,
                            "Officer Down",
                            Color32::from_rgb(138, 146, 166),
                        );
                    } else if game_id == "league_of_legends" || game_id == "dota2" {
                        filter_pill(ui, &mut tl.show_multi, Icon::MultiBolt, "Multi", PIN_GOLD);
                        filter_pill(ui, &mut tl.show_clutch, Icon::Crown, "Objectives", PIN_CYAN);
                        filter_pill(ui, &mut tl.show_kills, Icon::Crosshair, "Kills", SEMANTIC_POS);
                        filter_pill(
                            ui,
                            &mut tl.show_bookmarks,
                            Icon::BookmarkPin,
                            "Marks",
                            TEXT_PRIMARY,
                        );
                        filter_pill(
                            ui,
                            &mut tl.show_deaths,
                            Icon::DeathX,
                            "Deaths",
                            Color32::from_rgb(138, 146, 166),
                        );
                    } else {
                        filter_pill(ui, &mut tl.show_multi, Icon::MultiBolt, "Multi", PIN_GOLD);
                        filter_pill(ui, &mut tl.show_clutch, Icon::Shield, "Clutch", PIN_CYAN);
                        filter_pill(ui, &mut tl.show_kills, Icon::Crosshair, "Kills", SEMANTIC_POS);
                        filter_pill(
                            ui,
                            &mut tl.show_bookmarks,
                            Icon::BookmarkPin,
                            "Marks",
                            TEXT_PRIMARY,
                        );
                        filter_pill(
                            ui,
                            &mut tl.show_deaths,
                            Icon::DeathX,
                            "Deaths",
                            Color32::from_rgb(138, 146, 166),
                        );
                    }
                });
            }

            // Collapsible Export Options drawer
            if tl.export_options_open {
                ui.add_space(10.0);
                egui::Frame::NONE
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if icon_toggle_button(
                                ui,
                                Icon::VolumeOn,
                                "Game",
                                tl.export_game_audio,
                                SEMANTIC_POS,
                            )
                            .clicked()
                            {
                                tl.export_game_audio = !tl.export_game_audio;
                            }
                            if tl.export_game_audio {
                                ui.scope(|ui| {
                                    ui.spacing_mut().slider_width = 48.0;
                                    ui.add(
                                        egui::Slider::new(&mut tl.export_game_gain, 0.2..=1.5)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!(
                                        "Game Volume {:.0}%",
                                        tl.export_game_gain * 100.0
                                    ));
                                });
                            }
                            if icon_toggle_button(
                                ui,
                                Icon::VolumeOn,
                                "Discord",
                                tl.export_discord_audio,
                                PIN_CYAN,
                            )
                            .clicked()
                            {
                                tl.export_discord_audio = !tl.export_discord_audio;
                            }
                            if tl.export_discord_audio {
                                ui.scope(|ui| {
                                    ui.spacing_mut().slider_width = 48.0;
                                    ui.add(
                                        egui::Slider::new(&mut tl.export_discord_gain, 0.2..=1.5)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!(
                                        "Discord Volume {:.0}%",
                                        tl.export_discord_gain * 100.0
                                    ));
                                });
                            }
                            if icon_toggle_button(
                                ui,
                                Icon::Monitor,
                                "Desktop",
                                tl.export_desktop_audio,
                                PIN_GOLD,
                            )
                            .clicked()
                            {
                                tl.export_desktop_audio = !tl.export_desktop_audio;
                            }
                            if tl.export_desktop_audio {
                                ui.scope(|ui| {
                                    ui.spacing_mut().slider_width = 48.0;
                                    ui.add(
                                        egui::Slider::new(&mut tl.export_desktop_gain, 0.2..=1.5)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!(
                                        "Desktop Volume {:.0}%",
                                        tl.export_desktop_gain * 100.0
                                    ));
                                });
                            }
                            if icon_toggle_button(
                                ui,
                                Icon::Mic,
                                "Mic",
                                tl.export_mic_audio,
                                SEMANTIC_POS,
                            )
                            .clicked()
                            {
                                tl.export_mic_audio = !tl.export_mic_audio;
                            }
                            if tl.export_mic_audio {
                                ui.scope(|ui| {
                                    ui.spacing_mut().slider_width = 52.0;
                                    ui.add(
                                        egui::Slider::new(&mut tl.export_mic_gain, 0.2..=2.0)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!(
                                        "Mic Volume {:.0}%",
                                        tl.export_mic_gain * 100.0
                                    ));
                                });
                            }
                        });

                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if icon_toggle_button(
                                ui,
                                Icon::MultiBolt,
                                "Fast Cut",
                                tl.export_fast_cut
                                    && !tl.export_vertical_9_16
                                    && tl.export_discord_fit == DiscordFitPreset::Original,
                                SEMANTIC_POS,
                            )
                            .on_hover_text("Instant stream-copy cut (<1s, no re-encode)")
                            .clicked()
                            {
                                tl.export_fast_cut = !tl.export_fast_cut;
                            }

                            for preset in [
                                DiscordFitPreset::Original,
                                DiscordFitPreset::Discord10Mb,
                                DiscordFitPreset::Discord25Mb,
                            ] {
                                let active = tl.export_discord_fit == preset;
                                if small_chip_button(ui, preset.label(), active)
                                    .on_hover_text("Auto-fit target file size")
                                    .clicked()
                                {
                                    tl.export_discord_fit = preset;
                                }
                            }

                            if icon_toggle_button(
                                ui,
                                Icon::VerticalFrame,
                                "9:16",
                                tl.export_vertical_9_16,
                                ACCENT_CRIMSON,
                            )
                            .clicked()
                            {
                                tl.export_vertical_9_16 = !tl.export_vertical_9_16;
                            }
                            if tl.export_vertical_9_16 {
                                if small_chip_button(
                                    ui,
                                    "Blur",
                                    tl.export_vertical_mode
                                        == media_manager::VerticalMode::BlurBackground,
                                )
                                .clicked()
                                {
                                    tl.export_vertical_mode =
                                        media_manager::VerticalMode::BlurBackground;
                                }
                                if small_chip_button(
                                    ui,
                                    "Zoom",
                                    tl.export_vertical_mode
                                        == media_manager::VerticalMode::ZoomCrop,
                                )
                                .clicked()
                                {
                                    tl.export_vertical_mode =
                                        media_manager::VerticalMode::ZoomCrop;
                                }
                            }
                        });
                    });
            }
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

#[allow(clippy::too_many_arguments)]
fn draw_highlight_jump_strip(
    ui: &mut Ui,
    coord: &Coordinator,
    player: &mut VideoPlayerView,
    tl: &mut TimelineState,
    game_id: &str,
    highlights: &[HighlightEventRecord],
    title: &str,
    duration_ms: i64,
) {
    let scroll_out = egui::ScrollArea::horizontal()
        .id_salt("highlight_jump_chips")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for ev in highlights {
                    if !should_show_event(ev, game_id, tl) || ev.kind == HighlightKind::RoundStart {
                        continue;
                    }
                    let color = event_color_for(ev, game_id);
                    let ev_icon = event_icon_for(ev, game_id);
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

                    let tip = if ev.detail.is_empty() {
                        format!("{} · {} (Double-click to rename)", ev.title, format_ms(ev.video_offset_ms))
                    } else {
                        format!("{}\nClick to jump · Double-click to rename", ev.detail)
                    };
                    let resp = resp.on_hover_text(tip);

                    if resp.double_clicked() && ev.id > 0 {
                        tl.editing_highlight = Some((ev.match_db_id, ev.id, ev.title.clone()));
                    } else if resp.clicked() {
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
                }
            });
        });

    let max_scroll = (scroll_out.content_size.x - scroll_out.inner_rect.width()).max(0.0);
    if max_scroll > 4.0 && scroll_out.state.clamped_offset().x < max_scroll - 2.0 {
        let fade_w = 34.0;
        let r = scroll_out.inner_rect;
        let fade_rect = Rect::from_min_max(Pos2::new(r.right() - fade_w, r.top()), r.max);
        let mut mesh = Mesh::default();
        let c_trans = Color32::from_rgba_unmultiplied(BG_SIDEBAR.r(), BG_SIDEBAR.g(), BG_SIDEBAR.b(), 0);
        let c_solid = Color32::from_rgba_unmultiplied(BG_SIDEBAR.r(), BG_SIDEBAR.g(), BG_SIDEBAR.b(), 235);
        mesh.colored_vertex(fade_rect.left_top(), c_trans);
        mesh.colored_vertex(fade_rect.right_top(), c_solid);
        mesh.colored_vertex(fade_rect.right_bottom(), c_solid);
        mesh.colored_vertex(fade_rect.left_bottom(), c_trans);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}

fn filter_pill(ui: &mut Ui, enabled: &mut bool, icon: Icon, label: &str, accent: Color32) {
    let fg = if *enabled { TEXT_PRIMARY } else { TEXT_MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_semibold(12.0), fg);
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
    let stroke = if *enabled {
        accent.linear_multiply(0.55)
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
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 13.0, rect.center().y),
        vec2(12.0, 12.0),
    );
    paint_icon(p, icon_rect, icon, if *enabled { accent } else { TEXT_MUTED });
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

    let (_, h_res) = coord.settings.video.resolution.dimensions(1920, 1080);
    let video_summary = format!(
        "{}p {}fps · {}",
        h_res,
        coord.settings.video.fps,
        coord.settings.video.codec.label().replace("NVIDIA ", "")
    );
    let queues_summary = match coord.settings.capture_mode {
        CaptureMode::Manual => "Manual".to_string(),
        _ => format!("{} queues", enabled_modes),
    };

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CARD))
                    .inner_margin(24.0)
                    .show(ui, |ui| {
                        ui.set_max_width(720.0);

                        let bg_idx = ui.painter().add(egui::Shape::Noop);
                        let lang = coord.settings.language;
                        let hero_resp = egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(8, 16))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.set_min_height(156.0);
                                ui.vertical(|ui| {
                                    status_pill(
                                        ui,
                                        Some(SEMANTIC_POS),
                                        BG_SIDEBAR,
                                        TEXT_PRIMARY,
                                        &coord.riot_status_text,
                                    );
                                    ui.add_space(12.0);
                                    ui.label(
                                        RichText::new(tr(
                                            lang,
                                            "Ready to capture",
                                            "Sẵn sàng ghi hình",
                                        ))
                                        .font(font_semibold(24.0))
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.add_space(16.0);
                                    ui.horizontal(|ui| {
                                        let rec_label = if coord.is_recording() {
                                            tr(lang, "Stop", "Dừng")
                                        } else {
                                            tr(lang, "Record", "Quay")
                                        };
                                        if primary_button(ui, Some(Icon::RecordDot), rec_label)
                                            .clicked()
                                            && let Err(err) = coord.toggle_manual_recording()
                                        {
                                            coord.banner_message =
                                                Some(format!("Record error: {}", err));
                                        }
                                        ui.add_space(6.0);
                                        if secondary_button(
                                            ui,
                                            Some(Icon::Sliders),
                                            tr(lang, "Settings", "Cài đặt"),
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

                        ui.add_space(16.0);
                        ui.columns(3, |cols| {
                            readiness_stat(&mut cols[0], Icon::Monitor, "Video", &video_summary);
                            readiness_stat(
                                &mut cols[1],
                                Icon::Crosshair,
                                tr(lang, "Auto-Capture", "Tự động quay"),
                                &queues_summary,
                            );
                            readiness_stat(
                                &mut cols[2],
                                Icon::HardDrive,
                                tr(lang, "Storage Limit", "Giới hạn lưu trữ"),
                                &format!("{:.0} GB", coord.settings.storage.max_storage_gb),
                            );
                        });

                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
                            ui.label(
                                RichText::new(tr(lang, "Record", "Quay"))
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(14.0);
                            keycap(ui, &coord.settings.hotkeys.bookmark_key);
                            ui.label(
                                RichText::new(tr(lang, "Bookmark", "Ghim mốc"))
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(14.0);
                            keycap(ui, &coord.settings.hotkeys.toggle_tracker_key);
                            ui.label(RichText::new("Tracker").size(12.0).color(TEXT_MUTED));
                        });
                    });
            });
        });
}

fn readiness_stat(ui: &mut Ui, icon: Icon, label: &str, value: &str) {
    egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(ui.painter(), ir, icon, TEXT_MUTED);
                ui.add_space(4.0);
                ui.label(RichText::new(label).size(12.0).color(TEXT_MUTED));
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(value)
                    .font(font_semibold(13.5))
                    .color(TEXT_PRIMARY),
            );
        });
}

fn should_show_event(ev: &HighlightEventRecord, game_id: &str, tl: &TimelineState) -> bool {
    if game_id == "ready_or_not" && ev.kind == HighlightKind::Bookmark {
        if ev.title.eq_ignore_ascii_case("Arrested") {
            return tl.show_arrests;
        }
        if ev.title.eq_ignore_ascii_case("Evidence") {
            return tl.show_evidence;
        }
    }
    match ev.kind {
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

fn draw_rename_highlight_modal(ui: &mut Ui, coord: &mut Coordinator, tl: &mut TimelineState) {
    let Some((match_db_id, highlight_id, mut draft)) = tl.editing_highlight.clone() else {
        return;
    };
    let lang = coord.settings.language;
    let mut open = true;
    let mut save = false;
    let mut cancel = false;

    egui::Window::new(tr(lang, "Rename Bookmark", "Đổi tên dấu trang"))
        .id(egui::Id::unique("rename_highlight_modal"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .fixed_size(vec2(340.0, 0.0))
        .frame(
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                .corner_radius(CornerRadius::same(RADIUS_CARD))
                .inner_margin(20.0),
        )
        .show(ui.ctx(), |ui| {
            ui.label(
                RichText::new(tr(
                    lang,
                    "Label shown on timeline and highlight chips",
                    "Nhãn hiển thị trên timeline và thẻ highlight",
                ))
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(8.0);
            let te = ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(lang, "e.g. Insane 1v3 clutch", "VD: Pha 1v3 cực cháy")),
            );
            if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                save = true;
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, None, tr(lang, "Save", "Lưu")).clicked() {
                        save = true;
                    }
                    ui.add_space(6.0);
                    if secondary_button(ui, None, tr(lang, "Cancel", "Hủy")).clicked() {
                        cancel = true;
                    }
                });
            });
        });

    if save {
        coord.rename_highlight(match_db_id, highlight_id, draft);
        tl.editing_highlight = None;
    } else if cancel || !open {
        tl.editing_highlight = None;
    } else {
        tl.editing_highlight = Some((match_db_id, highlight_id, draft));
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
    let lang = coord.settings.language;
    let mut open = true;
    let mut confirm = false;
    let mut cancel = false;

    egui::Window::new(tr(lang, "Create Highlight Reel", "Tạo Highlight Reel"))
        .id(egui::Id::unique("create_highlight_modal"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .fixed_size(vec2(360.0, 0.0))
        .frame(
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                .corner_radius(CornerRadius::same(RADIUS_CARD))
                .inner_margin(20.0),
        )
        .show(ui.ctx(), |ui| {
            modal_toggle_row(
                ui,
                tr(lang, "Game Audio", "Âm thanh Game"),
                &mut tl.export_game_audio,
            );
            modal_toggle_row(
                ui,
                tr(lang, "Discord Audio", "Âm thanh Discord"),
                &mut tl.export_discord_audio,
            );
            modal_toggle_row(
                ui,
                tr(lang, "Desktop Audio", "Âm thanh Desktop"),
                &mut tl.export_desktop_audio,
            );
            modal_toggle_row(
                ui,
                tr(lang, "Microphone", "Micro"),
                &mut tl.export_mic_audio,
            );
            ui.add_space(6.0);
            modal_toggle_row(
                ui,
                tr(lang, "Vertical 9:16", "Video dọc 9:16"),
                &mut tl.export_vertical_9_16,
            );
            if tl.export_vertical_9_16 {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.radio_value(
                        &mut tl.export_vertical_mode,
                        media_manager::VerticalMode::BlurBackground,
                        tr(lang, "Blur", "Nền mờ"),
                    );
                    ui.add_space(12.0);
                    ui.radio_value(
                        &mut tl.export_vertical_mode,
                        media_manager::VerticalMode::ZoomCrop,
                        tr(lang, "Zoom Crop", "Cắt phóng to"),
                    );
                });
            }
            ui.add_space(4.0);
            if modal_toggle_row(
                ui,
                tr(lang, "Fade Transitions", "Chuyển cảnh mờ"),
                &mut coord.settings.storage.reel_crossfade,
            ) {
                let _ = coord.settings.save();
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(
                        ui,
                        Some(Icon::Scissors),
                        tr(lang, "Create Reel", "Tạo Reel"),
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    ui.add_space(6.0);
                    if secondary_button(ui, None, tr(lang, "Cancel", "Hủy")).clicked() {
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
            game_gain: tl.export_game_gain,
            discord_gain: tl.export_discord_gain,
            desktop_gain: tl.export_desktop_gain,
            mic_gain: tl.export_mic_gain,
            vertical_9_16: tl.export_vertical_9_16,
            vertical_mode: tl.export_vertical_mode,
            crossfade: coord.settings.storage.reel_crossfade,
            fast_cut: false,
            target_size_mb: tl.export_discord_fit.target_mb(),
        };
        tl.highlight_modal_match_id = None;
        coord.compile_match_reel_with_options_async(match_id, opts);
    } else if cancel || !open {
        tl.highlight_modal_match_id = None;
    }
}

fn modal_toggle_row(ui: &mut Ui, label: &str, val: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(font_semibold(13.0))
                .color(TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, val).changed() {
                changed = true;
            }
        });
    });
    ui.add_space(6.0);
    changed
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

fn event_icon_for(ev: &HighlightEventRecord, game_id: &str) -> Icon {
    if game_id == "ready_or_not" {
        if ev.kind == HighlightKind::Bookmark {
            if ev.title.eq_ignore_ascii_case("Arrested") {
                return Icon::Shield;
            }
            if ev.title.eq_ignore_ascii_case("Evidence") {
                return Icon::StarFilled;
            }
        }
        if ev.kind == HighlightKind::Clutch {
            return Icon::Crown;
        }
    } else if (game_id == "league_of_legends" || game_id == "dota2")
        && ev.kind == HighlightKind::Clutch
    {
        return Icon::Crown;
    }
    match ev.kind {
        HighlightKind::Ace => Icon::Crown,
        HighlightKind::MultiKill2 | HighlightKind::MultiKill3 | HighlightKind::MultiKill4 => {
            Icon::MultiBolt
        }
        HighlightKind::Clutch => Icon::Shield,
        HighlightKind::Kill => Icon::Crosshair,
        HighlightKind::Death => Icon::DeathX,
        HighlightKind::Bookmark => Icon::BookmarkPin,
        HighlightKind::RoundStart => Icon::Play,
    }
}

fn event_color_for(ev: &HighlightEventRecord, game_id: &str) -> Color32 {
    if game_id == "ready_or_not" {
        if ev.kind == HighlightKind::Bookmark {
            if ev.title.eq_ignore_ascii_case("Arrested") {
                return PIN_GOLD;
            }
            if ev.title.eq_ignore_ascii_case("Evidence") {
                return PIN_CYAN;
            }
        }
        if ev.kind == HighlightKind::Clutch {
            return Color32::from_rgb(168, 130, 255);
        }
    }
    match ev.kind {
        HighlightKind::Ace => PIN_GOLD,
        HighlightKind::MultiKill2 | HighlightKind::MultiKill3 | HighlightKind::MultiKill4 => {
            ACCENT_CRIMSON
        }
        HighlightKind::Clutch => PIN_CYAN,
        HighlightKind::Kill => SEMANTIC_POS,
        HighlightKind::Death => Color32::from_rgb(138, 146, 166),
        HighlightKind::Bookmark => TEXT_PRIMARY,
        HighlightKind::RoundStart => TEXT_MUTED,
    }
}
