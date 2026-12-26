use crate::coordinator::{Coordinator, format_ms};
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, ACCENT_CRIMSON_SOFT, BG_CARD, BG_HOVER, BG_RAISED,
    BG_SIDEBAR, HAIRLINE, PIN_GOLD, PIN_GOLD_SOFT, RADIUS_CARD, RADIUS_CONTROL, SEMANTIC_POS,
    SEMANTIC_POS_SOFT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, font_semibold, map_accent_color,
};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::status_pill;
use crate::ui::{LibraryFilter, SelectedMedia};
use app_config::HighlightKind;
use chrono::{Local, TimeZone};
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};

pub fn draw_library_panel(
    ui: &mut Ui,
    coord: &mut Coordinator,
    filter: &mut LibraryFilter,
    search: &mut String,
    selected: &mut Option<SelectedMedia>,
    on_select_changed: &mut bool,
) {
    draw_segmented_filter(ui, filter);
    ui.add_space(8.0);

    draw_search_box(ui, search);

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

    if distinct_games.len() > 1 && *filter != LibraryFilter::Clips {
        ui.add_space(8.0);
        egui::ScrollArea::horizontal()
            .id_salt("library_game_filter_strip")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if game_filter_chip(ui, "All Games", selected_game.is_empty()) {
                        selected_game.clear();
                    }
                    for (gid, gname) in &distinct_games {
                        if game_filter_chip(ui, gname, selected_game == *gid) {
                            selected_game = gid.clone();
                        }
                    }
                });
            });
        ui.ctx().data_mut(|d| {
            d.insert_temp(game_filter_id, selected_game.clone());
        });
    }
    ui.add_space(10.0);

    let q = search.trim().to_ascii_lowercase();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match *filter {
            LibraryFilter::Matches | LibraryFilter::Starred => {
                let matches = coord.matches.clone();
                let mut shown = 0usize;
                for m in matches {
                    if *filter == LibraryFilter::Starred && !m.starred {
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
                    let fill = if is_selected { BG_RAISED } else { BG_CARD };
                    let stroke = if is_selected {
                        Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
                    } else {
                        Stroke::new(1.0, HAIRLINE)
                    };

                    let frame_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(RADIUS_CARD))
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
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
                                ui.label(
                                    RichText::new(&m.map_name)
                                        .font(font_semibold(14.5))
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(&m.game_mode)
                                        .size(12.5)
                                        .color(TEXT_MUTED),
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

                                    if coord.converting_match_ids.contains(&m.id) {
                                        status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, "Converting MP4…");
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
                                            "Riot Offline"
                                        } else if coord.is_match_waiting_on_server(m.id) {
                                            "Live on Server"
                                        } else {
                                            "Syncing…"
                                        };
                                        status_pill(ui, None, PIN_GOLD_SOFT, PIN_GOLD, label);
                                    }
                                });
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let meta = if m.is_manual {
                                    format!("{} · {}", m.agent_name, format_ms(m.duration_ms))
                                } else if m.score_display.is_empty() && m.duration_ms > 0 {
                                    let status = if coord.riot_state == riot_detector::SessionLoopState::Offline {
                                        "Offline"
                                    } else {
                                        "Syncing"
                                    };
                                    format!(
                                        "{} · {} · {}",
                                        m.agent_name,
                                        status,
                                        format_ms(m.duration_ms)
                                    )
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
                                ui.label(
                                    RichText::new(meta)
                                        .monospace()
                                        .size(12.5)
                                        .color(TEXT_SECONDARY),
                                );
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format_timestamp(m.started_at_ms))
                                        .monospace()
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let has_reel = coord
                                        .clips
                                        .iter()
                                        .any(|c| c.match_db_id == Some(m.id) && c.title.contains("Highlight Reel"));
                                    if has_reel {
                                        status_pill(
                                            ui,
                                            Some(SEMANTIC_POS),
                                            SEMANTIC_POS_SOFT,
                                            SEMANTIC_POS,
                                            "Reel",
                                        );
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
                                                .size(12.0)
                                                .color(TEXT_SECONDARY),
                                        );
                                    }
                                });
                            });
                        })
                        .response;

                    let card_interact = frame_resp.interact(Sense::click());
                    if card_interact.hovered() && !is_selected {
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

                    if is_selected {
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
                        let _ = coord.db.set_starred(m.id, !m.starred);
                        coord.refresh_library();
                    } else if card_interact.clicked() {
                        *selected = Some(SelectedMedia::Match(m.id));
                        *on_select_changed = true;
                    }
                    ui.add_space(10.0);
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
                let clips = coord.clips.clone();
                let mut shown = 0usize;
                for c in clips {
                    if !q.is_empty() && !c.title.to_ascii_lowercase().contains(&q) {
                        continue;
                    }
                    shown += 1;
                    let is_selected = matches!(
                        selected,
                        Some(SelectedMedia::Clip(id)) if *id == c.id
                    );
                    let fill = if is_selected { BG_RAISED } else { BG_CARD };
                    let stroke = if is_selected {
                        Stroke::new(1.0, ACCENT_CRIMSON_BORDER)
                    } else {
                        Stroke::new(1.0, HAIRLINE)
                    };

                    let frame_resp = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(RADIUS_CARD))
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(&c.title)
                                    .font(font_semibold(14.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            let len_ms = (c.end_ms - c.start_ms).max(0);
                            let mb = (c.file_size_bytes as f64) / (1024.0 * 1024.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{} · {:.1} MB", format_ms(len_ms), mb))
                                        .monospace()
                                        .size(12.5)
                                        .color(TEXT_SECONDARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .small_button("Copy")
                                        .on_hover_text("Copy clip (Ctrl+V in Discord)")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        if let Err(e) = crate::share::copy_file_to_clipboard(
                                            std::path::Path::new(&c.file_path),
                                        ) {
                                            coord.banner_message = Some(format!("Copy failed: {}", e));
                                        } else {
                                            coord.banner_message =
                                                Some("Copied to clipboard".to_string());
                                        }
                                    }
                                    ui.label(
                                        RichText::new(format_timestamp(c.created_at_ms))
                                            .monospace()
                                            .size(12.0)
                                            .color(TEXT_MUTED),
                                    );
                                });
                            });
                        })
                        .response;

                    let card_interact = frame_resp.interact(Sense::click());
                    if card_interact.hovered() && !is_selected {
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

                    if is_selected {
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
                        *selected = Some(SelectedMedia::Clip(c.id));
                        *on_select_changed = true;
                    }
                    ui.add_space(10.0);
                }

                if shown == 0 {
                    draw_sidebar_empty(ui, "No clips yet");
                }
            }
        });
}

fn draw_segmented_filter(ui: &mut Ui, filter: &mut LibraryFilter) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(4.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let items = [
                (LibraryFilter::Matches, "Matches"),
                (LibraryFilter::Clips, "Clips"),
                (LibraryFilter::Starred, "Favorites"),
            ];
            let total_w = ui.available_width();
            let item_w = ((total_w - 8.0) / 3.0).max(64.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (val, label) in items {
                    let active = *filter == val;
                    let (rect, resp) = ui.allocate_exact_size(vec2(item_w, 30.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        *filter = val;
                    }
                    let bg = if active {
                        BG_RAISED
                    } else if resp.hovered() {
                        BG_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                    }
                    if active {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, ACCENT_CRIMSON_BORDER),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let fg = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
                    let galley = ui
                        .painter()
                        .layout_no_wrap(label.to_string(), font_semibold(13.0), fg);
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

fn draw_search_box(ui: &mut Ui, search: &mut String) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_min_height(26.0);
            ui.horizontal(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, Icon::Search, TEXT_MUTED);
                ui.add(
                    egui::TextEdit::singleline(search)
                        .frame(egui::Frame::NONE)
                        .hint_text("Search game, map, mode…")
                        .desired_width(f32::INFINITY),
                );
            });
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

fn format_timestamp(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%m/%d %H:%M").to_string())
        .unwrap_or_default()
}
