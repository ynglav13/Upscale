use crate::coordinator::{Coordinator, format_ms};
use crate::i18n::tr;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, ACCENT_CRIMSON_SOFT, BG_CARD, BG_HOVER, BG_RAISED,
    BG_SIDEBAR, HAIRLINE, PIN_GOLD, PIN_GOLD_SOFT, RADIUS_CARD, RADIUS_CONTROL, SEMANTIC_POS,
    SEMANTIC_POS_SOFT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, font_semibold, map_accent_color,
};
use crate::thumbnails::ThumbnailCache;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::status_pill;
use crate::ui::{LibraryFilter, SelectedMedia};
use app_config::HighlightKind;
use chrono::{Local, TimeZone};
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};
use std::path::Path;

#[derive(Default, Clone)]
struct LibraryMultiSelect {
    active: bool,
    match_ids: Vec<i64>,
    clip_ids: Vec<i64>,
    confirm_modal: bool,
}

impl LibraryMultiSelect {
    fn total_selected(&self) -> usize {
        self.match_ids.len() + self.clip_ids.len()
    }
    fn has_match(&self, id: i64) -> bool {
        self.match_ids.contains(&id)
    }
    fn has_clip(&self, id: i64) -> bool {
        self.clip_ids.contains(&id)
    }
    fn toggle_match(&mut self, id: i64) {
        if let Some(pos) = self.match_ids.iter().position(|&x| x == id) {
            self.match_ids.remove(pos);
        } else {
            self.match_ids.push(id);
        }
    }
    fn toggle_clip(&mut self, id: i64) {
        if let Some(pos) = self.clip_ids.iter().position(|&x| x == id) {
            self.clip_ids.remove(pos);
        } else {
            self.clip_ids.push(id);
        }
    }
    fn clear(&mut self) {
        self.match_ids.clear();
        self.clip_ids.clear();
        self.confirm_modal = false;
    }
}

pub fn draw_library_panel(
    ui: &mut Ui,
    coord: &mut Coordinator,
    player: &mut crate::player_view::VideoPlayerView,
    thumbs: &mut ThumbnailCache,
    filter: &mut LibraryFilter,
    search: &mut String,
    selected: &mut Option<SelectedMedia>,
    on_select_changed: &mut bool,
) {
    let ms_id = egui::Id::unique("library_multi_select_state");
    let mut ms: LibraryMultiSelect = ui
        .ctx()
        .data(|d| d.get_temp::<LibraryMultiSelect>(ms_id))
        .unwrap_or_default();

    let lang = coord.settings.language;
    draw_segmented_filter(ui, filter, lang);
    ui.add_space(8.0);

    // Search box + compact multi-select toggle aligned on an exact 34px row
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 34.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let search_w = (ui.available_width() - 42.0).max(120.0);
            ui.allocate_ui_with_layout(
                vec2(search_w, 34.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    draw_search_box(ui, search, lang);
                },
            );
            let (sel_rect, sel_resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
            if sel_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let sel_bg = if ms.active {
                ACCENT_CRIMSON_SOFT
            } else if sel_resp.hovered() {
                BG_HOVER
            } else {
                BG_CARD
            };
            let sel_stroke = if ms.active {
                ACCENT_CRIMSON_BORDER
            } else {
                HAIRLINE
            };
            let p = ui.painter();
            p.rect_filled(sel_rect, CornerRadius::same(RADIUS_CONTROL), sel_bg);
            p.rect_stroke(
                sel_rect,
                CornerRadius::same(RADIUS_CONTROL),
                Stroke::new(1.0, sel_stroke),
                egui::StrokeKind::Inside,
            );
            paint_icon(
                p,
                Rect::from_center_size(sel_rect.center(), vec2(15.0, 15.0)),
                Icon::Trash,
                if ms.active { ACCENT_CRIMSON } else { TEXT_SECONDARY },
            );
            if sel_resp
                .on_hover_text(if ms.active {
                    "Exit multi-select"
                } else {
                    "Select multiple to delete (or Ctrl+Click)"
                })
                .clicked()
            {
                ms.active = !ms.active;
                if !ms.active {
                    ms.clear();
                }
            }
        },
    );

    // Dynamic Game Filter bar (shown automatically whenever recordings from >1 game exist)
    let mut distinct_games: Vec<(String, String)> = Vec::new();
    for m in &coord.matches {
        if !distinct_games.iter().any(|(id, _)| id == &m.game_id) {
            distinct_games.push((m.game_id.clone(), m.game_name.clone()));
        }
    }
    let game_filter_id = egui::Id::unique("library_selected_game_filter");
    let mut selected_game: String = ui
        .ctx()
        .data(|d| d.get_temp::<String>(game_filter_id))
        .unwrap_or_default();
    let hl_filter_id = egui::Id::unique("library_only_highlights_filter");
    let mut only_highlights: bool = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(hl_filter_id))
        .unwrap_or(false);

    if *filter != LibraryFilter::Clips && !coord.matches.is_empty() {
        ui.add_space(8.0);
        egui::ScrollArea::horizontal()
            .id_salt("library_game_filter_strip")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if game_filter_chip(ui, "Highlights", only_highlights) {
                        only_highlights = !only_highlights;
                    }
                    if distinct_games.len() > 1 {
                        if game_filter_chip(ui, "All Games", selected_game.is_empty()) {
                            selected_game.clear();
                        }
                        for (gid, gname) in &distinct_games {
                            if game_filter_chip(ui, gname, selected_game == *gid) {
                                selected_game = gid.clone();
                            }
                        }
                    }
                });
            });
        ui.ctx().data_mut(|d| {
            d.insert_temp(game_filter_id, selected_game.clone());
            d.insert_temp(hl_filter_id, only_highlights);
        });
    }

    let q = search.trim().to_ascii_lowercase();

    // Pre-collect visible IDs only when multi-select is active (avoids per-frame Vec + lowercase allocs)
    let visible_match_ids: Vec<i64> = if ms.active && *filter != LibraryFilter::Clips {
        coord
            .matches
            .iter()
            .filter(|m| {
                if *filter == LibraryFilter::Starred && !m.starred {
                    return false;
                }
                if only_highlights && coord.highlights_for(m.id).is_empty() {
                    return false;
                }
                if !selected_game.is_empty() && m.game_id != selected_game {
                    return false;
                }
                if !q.is_empty()
                    && !m.map_name.to_ascii_lowercase().contains(&q)
                    && !m.game_name.to_ascii_lowercase().contains(&q)
                    && !m.game_mode.to_ascii_lowercase().contains(&q)
                    && !m.agent_name.to_ascii_lowercase().contains(&q)
                {
                    return false;
                }
                true
            })
            .map(|m| m.id)
            .collect()
    } else {
        Vec::new()
    };
    let visible_clip_ids: Vec<i64> = if ms.active && *filter == LibraryFilter::Clips {
        coord
            .clips
            .iter()
            .filter(|c| q.is_empty() || c.title.to_ascii_lowercase().contains(&q))
            .map(|c| c.id)
            .collect()
    } else {
        Vec::new()
    };

    // Compact Multi-Select Action Bar
    if ms.active {
        if !ms.confirm_modal && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ms.active = false;
            ms.clear();
        }
    }
    if ms.active {
        ui.add_space(8.0);
        egui::Frame::NONE
            .fill(BG_RAISED)
            .stroke(Stroke::new(1.0, HAIRLINE))
            .corner_radius(CornerRadius::same(RADIUS_CONTROL))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let lang = coord.settings.language;
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let count = ms.total_selected();
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            count,
                            tr(lang, "selected", "đã chọn")
                        ))
                        .monospace()
                        .size(12.0)
                        .color(if count > 0 { TEXT_PRIMARY } else { TEXT_MUTED }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let del_enabled = count > 0;
                        if ui
                            .add_enabled(
                                del_enabled,
                                egui::Button::new(
                                    RichText::new(tr(lang, "Delete", "Xóa"))
                                        .size(12.0)
                                        .color(Color32::WHITE),
                                )
                                .fill(if del_enabled { ACCENT_CRIMSON } else { BG_CARD }),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ms.confirm_modal = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(lang, "All", "Tất cả"))
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                )
                                .fill(BG_CARD),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            if *filter == LibraryFilter::Clips {
                                ms.clip_ids = visible_clip_ids.clone();
                            } else {
                                ms.match_ids = visible_match_ids.clone();
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(lang, "Cancel", "Hủy"))
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                )
                                .fill(Color32::TRANSPARENT),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ms.active = false;
                            ms.clear();
                        }
                    });
                });
            });
    }

    ui.add_space(10.0);

    let ctrl_held = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);

    let mut star_toggle: Option<(i64, bool)> = None;
    let mut clip_banner_update: Option<String> = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match *filter {
            LibraryFilter::Matches | LibraryFilter::Starred => {
                let reel_match_ids: std::collections::HashSet<i64> = coord
                    .clips
                    .iter()
                    .filter(|c| c.title.contains("Highlight Reel"))
                    .filter_map(|c| c.match_db_id)
                    .collect();
                let mut shown = 0usize;
                for m in &coord.matches {
                    if *filter == LibraryFilter::Starred && !m.starred {
                        continue;
                    }
                    if only_highlights && coord.highlights_for(m.id).is_empty() {
                        continue;
                    }
                    if !selected_game.is_empty() && m.game_id != selected_game {
                        continue;
                    }
                    if !q.is_empty()
                        && !m.map_name.to_ascii_lowercase().contains(&q)
                        && !m.game_name.to_ascii_lowercase().contains(&q)
                        && !m.game_mode.to_ascii_lowercase().contains(&q)
                        && !m.agent_name.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    shown += 1;
                    let is_checked = ms.active && ms.has_match(m.id);
                    let is_selected = matches!(
                        selected,
                        Some(SelectedMedia::Match(id)) if *id == m.id
                    );
                    let highlights = coord.highlights_for(m.id);
                    let ace_count = highlights
                        .iter()
                        .filter(|h| h.kind == HighlightKind::Ace)
                        .count();
                    let highlight_count = highlights
                        .iter()
                        .filter(|h| {
                            matches!(
                                h.kind,
                                HighlightKind::MultiKill2
                                    | HighlightKind::MultiKill3
                                    | HighlightKind::MultiKill4
                                    | HighlightKind::Ace
                                    | HighlightKind::Clutch
                            )
                        })
                        .count();

                    let mut star_clicked = false;
                    let sel_t = ui.ctx().animate_bool_with_time(
                        egui::Id::unique(("lib_card_sel", m.id)),
                        is_checked || is_selected,
                        0.14,
                    );
                    let fill = crate::ui::widgets::lerp_color(BG_CARD, BG_RAISED, sel_t);
                    let stroke_col =
                        crate::ui::widgets::lerp_color(HAIRLINE, ACCENT_CRIMSON_BORDER, sel_t);
                    let stroke = Stroke::new(1.0, stroke_col);

                    let frame_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(RADIUS_CARD))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                draw_card_thumbnail(
                                    ui,
                                    thumbs,
                                    Path::new(&m.video_path),
                                    m.duration_ms,
                                    vec2(56.0, 34.0),
                                );
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());

                            // Row 1: Full-width Title + right-anchored Star icon (zero pill collision!)
                            let total_w = ui.available_width();
                            let left_icon_w = if ms.active { 24.0 } else { 14.0 };
                            let title_max_w = (total_w - 26.0 - left_icon_w).max(110.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ms.active {
                                    draw_checkbox(ui, is_checked);
                                } else {
                                    let (dot_r, _) =
                                        ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                                    let dot_col = if m.game_id == "ready_or_not" {
                                        Color32::from_rgb(96, 165, 250)
                                    } else if m.game_id != "valorant" {
                                        PIN_GOLD
                                    } else {
                                        map_accent_color(&m.map_name)
                                    };
                                    ui.painter().circle_filled(dot_r.center(), 3.5, dot_col);
                                }

                                ui.allocate_ui_with_layout(
                                    vec2(title_max_w, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&m.map_name)
                                                    .font(font_semibold(13.5))
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (star_rect, s_resp) =
                                        ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                                    if s_resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    let star_icon = if m.starred {
                                        Icon::StarFilled
                                    } else {
                                        Icon::StarOutline
                                    };
                                    let star_color = if m.starred {
                                        PIN_GOLD
                                    } else if s_resp.hovered() {
                                        TEXT_PRIMARY
                                    } else {
                                        TEXT_MUTED
                                    };
                                    paint_icon(
                                        ui.painter(),
                                        Rect::from_center_size(star_rect.center(), vec2(14.0, 14.0)),
                                        star_icon,
                                        star_color,
                                    );
                                    if s_resp.clicked() {
                                        star_clicked = true;
                                    }
                                    if reel_match_ids.contains(&m.id) {
                                        status_pill(
                                            ui,
                                            Some(SEMANTIC_POS),
                                            SEMANTIC_POS_SOFT,
                                            SEMANTIC_POS,
                                            "Reel",
                                        );
                                    }
                                });
                            });

                            // Row 2: Clean concise metadata (Game/Mode · Agent/KDA · Duration)
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                let is_encoder_agent = m.agent_name.starts_with("NVENC")
                                    || m.agent_name.starts_with("CPU")
                                    || m.agent_name.starts_with("x264");
                                let meta = if m.is_manual || (m.score_display.is_empty() && m.duration_ms > 0) {
                                    let prefix = if !m.game_mode.is_empty() {
                                        m.game_mode.as_str()
                                    } else if !is_encoder_agent && !m.agent_name.is_empty() {
                                        m.agent_name.as_str()
                                    } else {
                                        m.game_name.as_str()
                                    };
                                    format!("{} · {}", prefix, format_ms(m.duration_ms))
                                } else {
                                    format!(
                                        "{} · {}/{}/{} · {}",
                                        m.agent_name,
                                        m.kills,
                                        m.deaths,
                                        m.assists,
                                        format_ms(m.duration_ms)
                                    )
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(meta)
                                            .monospace()
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });

                            // Row 3: Timestamp + Score / Status / Plays badges
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format_timestamp(m.started_at_ms))
                                        .monospace()
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if coord.converting_match_ids.contains(&m.id) {
                                        status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Converting…");
                                    } else if coord.compiling_reel_match_ids.contains(&m.id) {
                                        status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Compiling…");
                                    } else if !m.score_display.is_empty() {
                                        let (bg_t, fg_t) = match m.won {
                                            Some(true) => (SEMANTIC_POS_SOFT, SEMANTIC_POS),
                                            Some(false) => (ACCENT_CRIMSON_SOFT, ACCENT_CRIMSON),
                                            None => (BG_SIDEBAR, TEXT_SECONDARY),
                                        };
                                        status_pill(ui, None, bg_t, fg_t, &m.score_display);
                                    } else if !m.is_manual && m.game_id == "valorant" && m.duration_ms > 0 {
                                        let label = if coord.riot_state == riot_detector::SessionLoopState::Offline {
                                            "Offline"
                                        } else if coord.is_match_waiting_on_server(m.id) {
                                            "Live"
                                        } else {
                                            "Syncing…"
                                        };
                                        status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, label);
                                    }
                                    if ace_count > 0 {
                                        status_pill(
                                            ui,
                                            None,
                                            PIN_GOLD_SOFT,
                                            PIN_GOLD,
                                            &format!("ACE x{}", ace_count),
                                        );
                                    } else if highlight_count > 0 {
                                        ui.label(
                                            RichText::new(format!("{} plays", highlight_count))
                                                .size(11.0)
                                                .color(TEXT_SECONDARY),
                                        );
                                    }
                                });
                            });
                                });
                            });
                        })
                        .response;

                    let card_interact = frame_resp.interact(Sense::click());
                    if card_interact.hovered() && !is_selected && !is_checked {
                        ui.painter().rect_stroke(
                            frame_resp.rect,
                            CornerRadius::same(RADIUS_CARD),
                            Stroke::new(1.0, Color32::from_white_alpha(44)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if card_interact.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }

                    if is_selected && !ms.active {
                        let r = frame_resp.rect;
                        ui.painter().line_segment(
                            [
                                Pos2::new(r.left() + 1.5, r.top() + 10.0),
                                Pos2::new(r.left() + 1.5, r.bottom() - 10.0),
                            ],
                            Stroke::new(3.0, ACCENT_CRIMSON),
                        );
                    }

                    if star_clicked {
                        star_toggle = Some((m.id, !m.starred));
                    } else if card_interact.clicked() {
                        if ms.active || ctrl_held {
                            ms.active = true;
                            ms.toggle_match(m.id);
                        } else {
                            *selected = Some(SelectedMedia::Match(m.id));
                            *on_select_changed = true;
                        }
                    }
                    ui.add_space(8.0);
                }

                if shown == 0 {
                    draw_sidebar_empty(
                        ui,
                        if *filter == LibraryFilter::Starred {
                            "No favorites"
                        } else {
                            "No matches yet"
                        },
                    );
                }
            }
            LibraryFilter::Clips => {
                let mut shown = 0usize;
                for c in &coord.clips {
                    if !q.is_empty() && !c.title.to_ascii_lowercase().contains(&q) {
                        continue;
                    }
                    shown += 1;
                    let is_checked = ms.active && ms.has_clip(c.id);
                    let is_selected = matches!(
                        selected,
                        Some(SelectedMedia::Clip(id)) if *id == c.id
                    );
                    let fill = if is_checked || is_selected {
                        BG_RAISED
                    } else {
                        BG_CARD
                    };
                    let stroke = if is_checked || is_selected {
                        Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
                    } else {
                        Stroke::new(1.0, HAIRLINE)
                    };

                    let len_ms = (c.end_ms - c.start_ms).max(0);
                    let frame_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(RADIUS_CARD))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                draw_card_thumbnail(
                                    ui,
                                    thumbs,
                                    Path::new(&c.file_path),
                                    len_ms,
                                    vec2(56.0, 34.0),
                                );
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if ms.active {
                                            draw_checkbox(ui, is_checked);
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&c.title)
                                                    .font(font_semibold(13.5))
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .truncate(),
                                        );
                                    });
                                    ui.add_space(4.0);
                                    let mb = (c.file_size_bytes as f64) / (1024.0 * 1024.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{} · {:.1} MB", format_ms(len_ms), mb))
                                                .monospace()
                                                .size(11.5)
                                                .color(TEXT_SECONDARY),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if !ms.active
                                                && ui
                                                    .small_button("Copy")
                                                    .on_hover_text("Copy clip (Ctrl+V in Discord)")
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .clicked()
                                            {
                                                if let Err(e) = crate::share::copy_file_to_clipboard(
                                                    std::path::Path::new(&c.file_path),
                                                ) {
                                                    clip_banner_update = Some(format!("Copy failed: {}", e));
                                                } else {
                                                    clip_banner_update =
                                                        Some("Copied to clipboard".to_string());
                                                }
                                            }
                                            ui.label(
                                                RichText::new(format_timestamp(c.created_at_ms))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                    });
                                });
                            });
                        })
                        .response;

                    let card_interact = frame_resp.interact(Sense::click());
                    if card_interact.hovered() && !is_selected && !is_checked {
                        ui.painter().rect_stroke(
                            frame_resp.rect,
                            CornerRadius::same(RADIUS_CARD),
                            Stroke::new(1.0, Color32::from_white_alpha(44)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if card_interact.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }

                    if is_selected && !ms.active {
                        let r = frame_resp.rect;
                        ui.painter().line_segment(
                            [
                                Pos2::new(r.left() + 1.5, r.top() + 10.0),
                                Pos2::new(r.left() + 1.5, r.bottom() - 10.0),
                            ],
                            Stroke::new(3.0, ACCENT_CRIMSON),
                        );
                    }

                    if card_interact.clicked() {
                        if ms.active || ctrl_held {
                            ms.active = true;
                            ms.toggle_clip(c.id);
                        } else {
                            *selected = Some(SelectedMedia::Clip(c.id));
                            *on_select_changed = true;
                        }
                    }
                    ui.add_space(8.0);
                }

                if shown == 0 {
                    draw_sidebar_empty(ui, "No clips yet");
                }
            }
        });

    if let Some((mid, new_starred)) = star_toggle {
        let _ = coord.db.set_starred(mid, new_starred);
        coord.refresh_library();
    }
    if let Some(msg) = clip_banner_update {
        coord.banner_message = Some(msg);
    }

    // Clean, unslopped Bulk Delete Modal: Recycle Bin vs Delete Permanently
    if ms.confirm_modal {
        let count = ms.total_selected();
        let noun = if count == 1 { "video" } else { "videos" };
        let mut open = true;
        let mut action: Option<bool> = None; // Some(true) = recycle bin, Some(false) = permanent
        let mut cancel_clicked = false;

        egui::Window::new(format!("Delete {} {}", count, noun))
            .id(egui::Id::unique("bulk_delete_confirm_modal"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(380.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(32)))
                    .corner_radius(CornerRadius::same(RADIUS_CARD))
                    .inner_margin(20.0),
            )
            .show(ui.ctx(), |ui| {
                let lang = coord.settings.language;
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(
                            lang,
                            "Choose whether to move selected files to the Windows Recycle Bin or permanently remove them from disk.",
                            "Chọn chuyển các tệp đã chọn vào Thùng rác Windows hoặc xóa vĩnh viễn khỏi ổ đĩa.",
                        ))
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                    )
                    .wrap(),
                );
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(lang, "Cancel", "Hủy"))
                                    .size(12.5)
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_RAISED),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(lang, "Delete Permanently", "Xóa vĩnh viễn"))
                                        .size(12.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(ACCENT_CRIMSON),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action = Some(false);
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(lang, "Recycle Bin", "Thùng rác"))
                                        .size(12.5)
                                        .color(TEXT_PRIMARY),
                                )
                                .fill(BG_RAISED)
                                .stroke(Stroke::new(1.0, Color32::from_white_alpha(38))),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            action = Some(true);
                        }
                    });
                });
            });

        if let Some(use_recycle) = action {
            // Unload currently open player if its video is in the batch
            let clear_active = match selected {
                Some(SelectedMedia::Match(id)) => ms.has_match(*id),
                Some(SelectedMedia::Clip(id)) => ms.has_clip(*id),
                None => false,
            };
            if clear_active {
                player.unload();
                *selected = None;
                *on_select_changed = true;
            }
            coord.delete_media_batch(&ms.match_ids, &ms.clip_ids, use_recycle);
            ms.clear();
            ms.active = false;
        } else if cancel_clicked || !open {
            ms.confirm_modal = false;
        }
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(ms_id, ms);
    });
}

fn draw_checkbox(ui: &mut Ui, checked: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    let p = ui.painter();
    let bg = if checked { ACCENT_CRIMSON } else { BG_SIDEBAR };
    let border = if checked {
        ACCENT_CRIMSON
    } else {
        Color32::from_white_alpha(52)
    };
    p.rect_filled(rect, CornerRadius::same(4), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.2, border),
        egui::StrokeKind::Inside,
    );
    if checked {
        let c = rect.center();
        p.line_segment(
            [Pos2::new(c.x - 3.5, c.y + 0.2), Pos2::new(c.x - 1.0, c.y + 2.8)],
            Stroke::new(1.8, Color32::WHITE),
        );
        p.line_segment(
            [Pos2::new(c.x - 1.0, c.y + 2.8), Pos2::new(c.x + 3.8, c.y - 2.6)],
            Stroke::new(1.8, Color32::WHITE),
        );
    }
}

fn draw_segmented_filter(ui: &mut Ui, filter: &mut LibraryFilter, lang: app_config::AppLanguage) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(4.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let items = [
                (LibraryFilter::Matches, crate::i18n::tr(lang, "Matches", "Trận đấu")),
                (LibraryFilter::Clips, crate::i18n::tr(lang, "Clips", "Clip")),
                (LibraryFilter::Starred, crate::i18n::tr(lang, "Favorites", "Yêu thích")),
            ];
            let target_idx = match *filter {
                LibraryFilter::Matches => 0.0f32,
                LibraryFilter::Clips => 1.0,
                LibraryFilter::Starred => 2.0,
            };
            let slide_idx = ui.ctx().animate_value_with_time(
                egui::Id::unique("lib_seg_slide_idx"),
                target_idx,
                0.16,
            );
            let total_w = ui.available_width();
            let gap = 4.0;
            let item_w = ((total_w - gap * 2.0) / 3.0).max(64.0);
            let row_origin = ui.cursor().min;

            // Paint the smoothly sliding active indicator underneath the labels
            let pill_x = row_origin.x + slide_idx * (item_w + gap);
            let pill_rect = Rect::from_min_size(Pos2::new(pill_x, row_origin.y), vec2(item_w, 30.0));
            ui.painter()
                .rect_filled(pill_rect, CornerRadius::same(6), BG_RAISED);
            ui.painter().rect_stroke(
                pill_rect,
                CornerRadius::same(6),
                Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
                egui::StrokeKind::Inside,
            );

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (idx, (val, label)) in items.iter().enumerate() {
                    let active = *filter == *val;
                    let (rect, resp) = ui.allocate_exact_size(vec2(item_w, 30.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        *filter = *val;
                    }
                    let hov_t = ui.ctx().animate_bool_with_time(
                        egui::Id::unique(("lib_seg_hov", idx)),
                        resp.hovered() && !active,
                        0.12,
                    );
                    if hov_t > 0.01 {
                        let hov_bg = crate::ui::widgets::lerp_color(
                            Color32::TRANSPARENT,
                            BG_HOVER,
                            hov_t,
                        );
                        ui.painter().rect_filled(rect, CornerRadius::same(6), hov_bg);
                    }
                    let act_t = (1.0 - (slide_idx - idx as f32).abs()).clamp(0.0, 1.0);
                    let fg = crate::ui::widgets::lerp_color(
                        TEXT_SECONDARY,
                        TEXT_PRIMARY,
                        act_t.max(hov_t * 0.5),
                    );
                    let galley = ui
                        .painter()
                        .layout_no_wrap((*label).to_string(), font_semibold(13.0), fg);
                    ui.painter().galley(
                        Pos2::new(
                            rect.center().x - galley.size().x * 0.5,
                            rect.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        fg,
                    );
                }
            });
        });
}

fn draw_search_box(ui: &mut Ui, search: &mut String, lang: app_config::AppLanguage) {
    let w = ui.available_width();
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2((w - 20.0).max(80.0), 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::Search, TEXT_MUTED);
                    ui.add(
                        egui::TextEdit::singleline(search)
                            .frame(egui::Frame::NONE)
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text(crate::i18n::tr(
                                lang,
                                "Search game, map, mode…",
                                "Tìm game, map, chế độ…",
                            ))
                            .desired_width(f32::INFINITY),
                    );
                },
            );
        });
}

fn game_filter_chip(ui: &mut Ui, label: &str, active: bool) -> bool {
    let fg = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), egui::FontId::proportional(11.5), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let bg = if active {
        ACCENT_CRIMSON_SOFT
    } else if resp.hovered() {
        BG_HOVER
    } else {
        BG_CARD
    };
    let stroke = if active {
        ACCENT_CRIMSON_BORDER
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
    p.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    resp.clicked()
}

fn draw_sidebar_empty(ui: &mut Ui, text: &str) {
    ui.add_space(16.0);
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.0).color(TEXT_MUTED));
        });
}

fn draw_card_thumbnail(
    ui: &mut Ui,
    thumbs: &mut ThumbnailCache,
    video_path: &Path,
    duration_ms: i64,
    size: egui::Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    let rounding = CornerRadius::same(RADIUS_CONTROL);
    p.rect_filled(rect, rounding, BG_SIDEBAR);
    if let Some(tex) = thumbs.card_thumb(video_path, duration_ms) {
        p.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_icon(
            p,
            Rect::from_center_size(rect.center(), vec2(14.0, 14.0)),
            Icon::Play,
            TEXT_MUTED,
        );
    }
    p.rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0, Color32::from_white_alpha(20)),
        egui::StrokeKind::Inside,
    );
}

fn format_timestamp(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%m/%d %H:%M").to_string())
        .unwrap_or_default()
}
