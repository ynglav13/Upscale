use crate::coordinator::{Coordinator, format_ms};
use crate::theme::{
    ACCENT_CRIMSON, BG_CARD, BG_HOVER, BG_RAISED, BG_SIDEBAR, HAIRLINE, HAIRLINE_STRONG, PIN_GOLD,
    RADIUS_CONTROL, SEMANTIC_POS, SEMANTIC_POS_SOFT, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY, font_semibold,
};
use crate::ui::AppTab;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    danger_stop_button, keycap, primary_button, status_pill,
};
use crate::updater::APP_VERSION;
use chrono::Utc;
use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};
use riot_detector::SessionLoopState;

pub fn draw_top_bar(ui: &mut Ui, coord: &mut Coordinator, active_tab: &mut AppTab) {
    let avail_w = ui.available_width();
    let frame_resp = egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .inner_margin(egui::Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.set_min_height(34.0);
            ui.horizontal(|ui| {
                draw_brand_mark(ui);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Upscale")
                        .font(font_semibold(17.5))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("v{}", APP_VERSION))
                        .monospace()
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(18.0);

                draw_nav_tab(ui, active_tab, AppTab::Library, Icon::Library, "Library", false);
                if coord.settings.valorant_tracker_enabled {
                    ui.add_space(2.0);
                    draw_nav_tab(
                        ui,
                        active_tab,
                        AppTab::Tracker,
                        Icon::Radar,
                        "Tracker",
                        coord.live_tracker.is_some(),
                    );
                }
                ui.add_space(2.0);
                draw_nav_tab(
                    ui,
                    active_tab,
                    AppTab::Settings,
                    Icon::Sliders,
                    "Settings",
                    false,
                );

                ui.add_space(12.0);
                let (sep_rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                ui.painter().rect_filled(sep_rect, 0.0, HAIRLINE);
                ui.add_space(12.0);

                let (status_color, status_label) =
                    if let Some((ref gid, ref gname, _)) = coord.active_game {
                        let col = if coord.is_recording() {
                            SIGNAL_REC
                        } else {
                            SEMANTIC_POS
                        };
                        let label = if gid == "ready_or_not"
                            && let Some(ref ron) = coord.ron_live_state
                        {
                            if ron.phase == "mission" && !ron.map_name.is_empty() {
                                format!("RoN · {}", ron.map_name)
                            } else if ron.phase == "lobby" {
                                "RoN · Police Station".to_string()
                            } else {
                                gname.clone()
                            }
                        } else {
                            gname.clone()
                        };
                        (col, label)
                    } else {
                        let col = match coord.riot_state {
                            SessionLoopState::InGame => SIGNAL_REC,
                            SessionLoopState::Pregame => PIN_GOLD,
                            SessionLoopState::Menus | SessionLoopState::ClientIdle => SEMANTIC_POS,
                            SessionLoopState::Offline => TEXT_MUTED,
                        };
                        (col, coord.riot_status_text.clone())
                    };
                status_pill(
                    ui,
                    Some(status_color),
                    BG_CARD,
                    TEXT_SECONDARY,
                    &status_label,
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if coord.is_recording() {
                        if danger_stop_button(ui, "Stop").clicked()
                            && let Err(err) = coord.toggle_manual_recording()
                        {
                            coord.banner_message = Some(format!("Stop error: {}", err));
                        }
                    } else if primary_button(ui, Some(Icon::RecordDot), "Record").clicked()
                        && let Err(err) = coord.toggle_manual_recording()
                    {
                        coord.banner_message = Some(format!("Record error: {}", err));
                    }

                    // Compact Auto-Record toggle right next to the red Record button
                    ui.add_space(8.0);
                    let auto_on = coord.settings.auto_record_enabled;
                    let auto_lbl = if auto_on { "Auto" } else { "Auto Off" };
                    let auto_bg = if auto_on { SEMANTIC_POS_SOFT } else { BG_CARD };
                    let auto_fg = if auto_on { SEMANTIC_POS } else { TEXT_MUTED };
                    let auto_stroke = if auto_on {
                        egui::Color32::from_rgba_unmultiplied(
                            SEMANTIC_POS.r(),
                            SEMANTIC_POS.g(),
                            SEMANTIC_POS.b(),
                            95,
                        )
                    } else {
                        HAIRLINE_STRONG
                    };
                    let galley = ui
                        .painter()
                        .layout_no_wrap(auto_lbl.to_string(), font_semibold(12.0), auto_fg);
                    let btn_w = galley.size().x + 28.0;
                    let (auto_r, auto_resp) =
                        ui.allocate_exact_size(vec2(btn_w, 32.0), Sense::click());
                    if auto_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let p = ui.painter();
                    p.rect_filled(auto_r, CornerRadius::same(RADIUS_CONTROL), auto_bg);
                    p.rect_stroke(
                        auto_r,
                        CornerRadius::same(RADIUS_CONTROL),
                        Stroke::new(1.0, auto_stroke),
                        egui::StrokeKind::Inside,
                    );
                    p.circle_filled(
                        Pos2::new(auto_r.left() + 11.0, auto_r.center().y),
                        3.5,
                        auto_fg,
                    );
                    p.galley(
                        Pos2::new(
                            auto_r.left() + 19.0,
                            auto_r.center().y - galley.size().y * 0.5,
                        ),
                        galley,
                        auto_fg,
                    );
                    if auto_resp.clicked() {
                        coord.settings.auto_record_enabled = !coord.settings.auto_record_enabled;
                        let _ = coord.settings.save();
                        coord.sync_discord_rpc_now();
                    }
                    auto_resp.on_hover_text(if auto_on {
                        "Auto-Record is ON · Click to pause automatic recording"
                    } else {
                        "Auto-Record is OFF · Click to enable automatic recording"
                    });

                    ui.add_space(6.0);
                    keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
                    ui.add_space(10.0);

                    if let Some(session) = coord.active_session() {
                        let elapsed =
                            (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
                        status_pill(
                            ui,
                            Some(SIGNAL_REC),
                            BG_CARD,
                            SIGNAL_REC,
                            &format!("Recording · {}", format_ms(elapsed)),
                        );
                    } else if coord.is_replay_active() {
                        status_pill(
                            ui,
                            Some(PIN_GOLD),
                            BG_CARD,
                            PIN_GOLD,
                            "Replay Ready",
                        );
                    } else {
                        if avail_w >= 1120.0 {
                            let used_gb =
                                (coord.used_storage_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
                            ui.label(
                                RichText::new(format!(
                                    "{:.1} / {:.0} GB",
                                    used_gb, coord.settings.storage.max_storage_gb
                                ))
                                .monospace()
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                        }
                        if avail_w >= 960.0 {
                            let (dot_col, state_txt) = if !coord.settings.auto_record_enabled {
                                (TEXT_MUTED, "Auto Paused")
                            } else if coord.active_game.is_some()
                                || coord.riot_state != SessionLoopState::Offline
                            {
                                (SEMANTIC_POS, "Ready")
                            } else {
                                (SEMANTIC_POS, "Idle · Ready")
                            };
                            status_pill(
                                ui,
                                Some(dot_col),
                                BG_CARD,
                                TEXT_SECONDARY,
                                state_txt,
                            );
                        }
                    }
                });
            });

            if let Some(msg) = coord.banner_message.clone() {
                ui.add_space(10.0);
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                    .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&msg).size(13.0).color(TEXT_PRIMARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Dismiss")
                                                .font(font_semibold(12.5))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    coord.banner_message = None;
                                }
                            });
                        });
                    });
            }
        });

    let rect = frame_resp.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, HAIRLINE),
    );
}

fn draw_brand_mark(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let s = 6.5;
    let st = Stroke::new(1.5, TEXT_PRIMARY);
    p.line_segment([Pos2::new(c.x - s, c.y - 2.0), Pos2::new(c.x - s, c.y - s)], st);
    p.line_segment([Pos2::new(c.x - s, c.y - s), Pos2::new(c.x - 2.0, c.y - s)], st);
    p.line_segment([Pos2::new(c.x + 2.0, c.y - s), Pos2::new(c.x + s, c.y - s)], st);
    p.line_segment([Pos2::new(c.x + s, c.y - s), Pos2::new(c.x + s, c.y - 2.0)], st);
    p.line_segment([Pos2::new(c.x - s, c.y + 2.0), Pos2::new(c.x - s, c.y + s)], st);
    p.line_segment([Pos2::new(c.x - s, c.y + s), Pos2::new(c.x - 2.0, c.y + s)], st);
    p.line_segment([Pos2::new(c.x + 2.0, c.y + s), Pos2::new(c.x + s, c.y + s)], st);
    p.line_segment([Pos2::new(c.x + s, c.y + s), Pos2::new(c.x + s, c.y + 2.0)], st);
    p.circle_filled(c, 2.2, ACCENT_CRIMSON);
}

fn draw_nav_tab(
    ui: &mut Ui,
    current: &mut AppTab,
    target: AppTab,
    icon: Icon,
    label: &str,
    live_dot: bool,
) {
    let active = *current == target;
    let fg = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let icon_col = if active { ACCENT_CRIMSON } else { TEXT_MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_semibold(13.5), fg);
    let icon_w = 14.0;
    let gap = 7.0;
    let dot_extra = if live_dot { 12.0 } else { 0.0 };
    let content_w = icon_w + gap + galley.size().x + dot_extra;
    let (rect, resp) = ui.allocate_exact_size(vec2(content_w + 26.0, 34.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *current = target;
    }

    let bg = if active {
        BG_RAISED
    } else if resp.hovered() {
        BG_HOVER
    } else {
        egui::Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg != egui::Color32::TRANSPARENT {
        p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    }
    if active {
        p.rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL),
            Stroke::new(1.0, HAIRLINE_STRONG),
            egui::StrokeKind::Inside,
        );
        p.line_segment(
            [
                Pos2::new(rect.left() + 10.0, rect.bottom() - 1.5),
                Pos2::new(rect.right() - 10.0, rect.bottom() - 1.5),
            ],
            Stroke::new(2.0, ACCENT_CRIMSON),
        );
    }
    let start_x = rect.center().x - content_w * 0.5;
    let icon_rect = Rect::from_center_size(
        Pos2::new(start_x + icon_w * 0.5, rect.center().y),
        vec2(icon_w, icon_w),
    );
    paint_icon(p, icon_rect, icon, icon_col);
    p.galley(
        Pos2::new(start_x + icon_w + gap, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    if live_dot {
        p.circle_filled(
            Pos2::new(start_x + content_w - 3.5, rect.center().y),
            3.5,
            SIGNAL_REC,
        );
    }
}
