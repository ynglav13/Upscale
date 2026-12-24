use crate::coordinator::{Coordinator, format_ms};
use crate::theme::{
    ACCENT_CRIMSON, BG_CARD, BG_HOVER, BG_RAISED, BG_SIDEBAR, HAIRLINE, HAIRLINE_STRONG, PIN_GOLD,
    RADIUS_CONTROL, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    font_semibold, friendly_encoder_name,
};
use crate::ui::AppTab;
use crate::ui::icons::Icon;
use crate::ui::widgets::{
    danger_stop_button, keycap, primary_button, status_pill,
};
use crate::updater::APP_VERSION;
use chrono::Utc;
use egui::{CornerRadius, Pos2, RichText, Sense, Stroke, Ui, vec2};
use riot_detector::SessionLoopState;

pub fn draw_top_bar(ui: &mut Ui, coord: &mut Coordinator, active_tab: &mut AppTab) {
    egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_min_height(32.0);
            ui.horizontal(|ui| {
                draw_brand_mark(ui);
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Upscale")
                        .font(font_semibold(17.0))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("v{}", APP_VERSION))
                        .monospace()
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(16.0);

                draw_nav_tab(ui, active_tab, AppTab::Library, "Library");
                let tracker_lbl = if coord.live_tracker.is_some() {
                    "Tracker ●"
                } else {
                    "Tracker"
                };
                draw_nav_tab(ui, active_tab, AppTab::Tracker, tracker_lbl);
                draw_nav_tab(ui, active_tab, AppTab::Settings, "Settings");

                ui.add_space(12.0);
                let (sep_rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                ui.painter().rect_filled(sep_rect, 0.0, HAIRLINE);
                ui.add_space(12.0);

                let status_color = match coord.riot_state {
                    SessionLoopState::InGame => SIGNAL_REC,
                    SessionLoopState::Pregame => PIN_GOLD,
                    SessionLoopState::Menus | SessionLoopState::ClientIdle => SEMANTIC_POS,
                    SessionLoopState::Offline => TEXT_MUTED,
                };
                status_pill(
                    ui,
                    Some(status_color),
                    BG_CARD,
                    TEXT_SECONDARY,
                    &coord.riot_status_text,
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

                    keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
                    ui.add_space(8.0);

                    if let Some(session) = coord.active_session() {
                        let elapsed =
                            (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
                        ui.label(
                            RichText::new(format!(
                                "REC {} · {}",
                                format_ms(elapsed),
                                friendly_encoder_name(&session.encoder_id)
                            ))
                            .monospace()
                            .size(12.5)
                            .color(SIGNAL_REC),
                        );
                    } else {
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
                        ui.add_space(4.0);
                        let codec_label = coord.settings.video.codec.label().replace("NVIDIA ", "");
                        status_pill(ui, Some(SEMANTIC_POS), BG_CARD, TEXT_SECONDARY, &codec_label);
                    }
                });
            });

            if let Some(msg) = coord.banner_message.clone() {
                ui.add_space(8.0);
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&msg).size(12.5).color(TEXT_SECONDARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Dismiss").size(12.0).color(TEXT_MUTED),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    coord.banner_message = None;
                                }
                            });
                        });
                    });
            }
        });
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

fn draw_nav_tab(ui: &mut Ui, current: &mut AppTab, target: AppTab, label: &str) {
    let active = *current == target;
    let fg = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_semibold(13.5), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 24.0, 32.0), Sense::click());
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
                Pos2::new(rect.left() + 8.0, rect.bottom() - 1.5),
                Pos2::new(rect.right() - 8.0, rect.bottom() - 1.5),
            ],
            Stroke::new(2.0, ACCENT_CRIMSON),
        );
    }
    p.galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
}
