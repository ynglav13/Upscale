use crate::coordinator::{Coordinator, format_ms};
use crate::i18n::tr;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, BG_CARD, BG_HOVER, BG_RAISED, BG_SIDEBAR, HAIRLINE,
    HAIRLINE_STRONG, PIN_GOLD, RADIUS_CONTROL, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY, font_semibold,
};
use crate::ui::AppTab;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::widgets::{
    danger_stop_button, icon_square_button, keycap, primary_button, status_pill, toggle_switch,
};
use crate::updater::APP_VERSION;
use chrono::Utc;
use egui::{CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, vec2};

pub fn draw_top_bar(ui: &mut Ui, coord: &mut Coordinator, active_tab: &mut AppTab) {
    let lang = coord.settings.language;
    let frame_resp = egui::Frame::NONE
        .fill(BG_SIDEBAR)
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_min_height(32.0);
            ui.horizontal(|ui| {
                draw_brand_mark(ui);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Upscale")
                        .font(font_semibold(16.0))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("v{}", APP_VERSION))
                        .monospace()
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(16.0);

                draw_nav_tab(
                    ui,
                    active_tab,
                    AppTab::Library,
                    Icon::Library,
                    tr(lang, "Library", "Thư viện"),
                    false,
                );
                ui.add_space(4.0);
                draw_nav_tab(
                    ui,
                    active_tab,
                    AppTab::Tracker,
                    Icon::Radar,
                    "Tracker",
                    coord.settings.valorant_tracker_enabled && coord.live_tracker.is_some(),
                );
                ui.add_space(4.0);
                draw_nav_tab(
                    ui,
                    active_tab,
                    AppTab::Settings,
                    Icon::Sliders,
                    tr(lang, "Settings", "Cài đặt"),
                    false,
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(secs) = coord.screen_countdown_secs_left() {
                        let lbl = format!("{} ({}s)", tr(lang, "Cancel", "Hủy"), secs);
                        if danger_stop_button(ui, &lbl).clicked() {
                            coord.cancel_screen_countdown();
                        }
                    } else if coord.is_recording() {
                        if danger_stop_button(ui, tr(lang, "Stop", "Dừng")).clicked()
                            && let Err(err) = coord.toggle_manual_recording()
                        {
                            coord.banner_message = Some(format!("Stop error: {}", err));
                        }
                    } else {
                        let yt_on = coord.settings.youtube_stream.enabled;
                        let rec_label = match (
                            yt_on,
                            coord.settings.manual_capture_screen,
                            coord.settings.capture_mode == app_config::CaptureMode::InstantReplay,
                        ) {
                            (true, true, _) => tr(lang, "Go Live Screen", "Live màn hình"),
                            (true, false, _) => tr(lang, "Go Live", "Phát Live"),
                            (false, true, true) => tr(lang, "Replay Screen", "Replay màn hình"),
                            (false, true, false) => tr(lang, "Record Screen", "Quay màn hình"),
                            (false, false, _) => tr(lang, "Record", "Quay"),
                        };
                        if primary_button(ui, Some(Icon::RecordDot), rec_label).clicked()
                            && let Err(err) = coord.toggle_manual_recording()
                        {
                            coord.banner_message = Some(format!("Record error: {}", err));
                        }
                        ui.add_space(8.0);
                        let yt_tip = if yt_on {
                            tr(
                                lang,
                                "YouTube Live (0 GB disk): ON · Click to switch back to local recording",
                                "YouTube Live (0 GB ổ cứng): BẬT · Bấm để quay về lưu trên máy",
                            )
                        } else {
                            tr(
                                lang,
                                "YouTube Live (0 GB disk): OFF · Click to stream directly to YouTube RTMP",
                                "YouTube Live (0 GB ổ cứng): TẮT · Bấm để phát thẳng lên YouTube",
                            )
                        };
                        if icon_square_button(
                            ui,
                            Icon::Radar,
                            if yt_on { ACCENT_CRIMSON } else { TEXT_SECONDARY },
                            yt_tip,
                        )
                        .clicked()
                        {
                            let ready = coord.settings.youtube_stream.is_oauth_connected()
                                || !coord.settings.youtube_stream.stream_key.trim().is_empty();
                            if !yt_on && !ready {
                                coord.settings.youtube_stream.enabled = true;
                                let _ = coord.settings.save();
                                *active_tab = AppTab::Settings;
                                coord.banner_message = Some(
                                    tr(
                                        lang,
                                        "Sign in with Google or paste a Stream Key in Settings -> YouTube Live",
                                        "Đăng nhập Google hoặc dán Stream Key trong Cài đặt -> YouTube Live",
                                    )
                                    .to_string(),
                                );
                            } else {
                                coord.settings.youtube_stream.enabled = !yt_on;
                                let _ = coord.settings.save();
                            }
                        }
                        ui.add_space(6.0);
                        let screen_on = coord.settings.manual_capture_screen;
                        let screen_tip = if screen_on {
                            tr(
                                lang,
                                "Manual mode: Full Screen · Click to switch to Active Game / Window",
                                "Chế độ quay tay: Toàn màn hình · Bấm để chuyển sang Cửa sổ Game",
                            )
                        } else {
                            tr(
                                lang,
                                "Manual mode: Active Game / Window · Click to record Full Screen",
                                "Chế độ quay tay: Cửa sổ Game · Bấm để chuyển sang Toàn màn hình",
                            )
                        };
                        if icon_square_button(
                            ui,
                            Icon::Monitor,
                            if screen_on { ACCENT_CRIMSON } else { TEXT_SECONDARY },
                            screen_tip,
                        )
                        .clicked()
                        {
                            coord.settings.manual_capture_screen = !screen_on;
                            if coord.settings.manual_capture_screen {
                                coord.capabilities.monitors = recorder_core::list_monitors();
                            }
                            let _ = coord.settings.save();
                        }
                        if coord.settings.manual_capture_screen
                            && coord.capabilities.monitors.len() > 1
                        {
                            ui.add_space(6.0);
                            let selected_short = coord
                                .settings
                                .manual_capture_monitor_id
                                .as_deref()
                                .and_then(|id| {
                                    coord
                                        .capabilities
                                        .monitors
                                        .iter()
                                        .find(|m| m.id == id)
                                        .map(|m| m.short_label.clone())
                                })
                                .unwrap_or_else(|| "Primary".to_string());
                            egui::ComboBox::from_id_salt("topbar_screen_combo")
                                .width(116.0)
                                .selected_text(selected_short)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            coord.settings.manual_capture_monitor_id.is_none(),
                                            "Primary (Auto)",
                                        )
                                        .clicked()
                                    {
                                        coord.settings.manual_capture_monitor_id = None;
                                        let _ = coord.settings.save();
                                    }
                                    for mon in &coord.capabilities.monitors {
                                        let is_sel = coord
                                            .settings
                                            .manual_capture_monitor_id
                                            .as_deref()
                                            == Some(mon.id.as_str());
                                        if ui.selectable_label(is_sel, &mon.label).clicked() {
                                            coord.settings.manual_capture_monitor_id =
                                                Some(mon.id.clone());
                                            let _ = coord.settings.save();
                                        }
                                    }
                                });
                        }
                    }

                    ui.add_space(12.0);
                    let tip = if coord.settings.auto_record_enabled {
                        tr(
                            lang,
                            "Auto-Record is ON · Toggle to pause automatic recording",
                            "Tự động quay đang BẬT · Bấm để tạm dừng tự động quay",
                        )
                    } else {
                        tr(
                            lang,
                            "Auto-Record is OFF · Toggle to enable automatic recording",
                            "Tự động quay đang TẮT · Bấm để bật tự động quay khi vào game",
                        )
                    };
                    let sw_resp = toggle_switch(ui, &mut coord.settings.auto_record_enabled)
                        .on_hover_text(tip);
                    if sw_resp.changed() {
                        let _ = coord.settings.save();
                        coord.sync_discord_rpc_now();
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr(lang, "Auto Record", "Tự động quay"))
                            .font(font_semibold(12.0))
                            .color(if coord.settings.auto_record_enabled {
                                TEXT_PRIMARY
                            } else {
                                TEXT_MUTED
                            }),
                    )
                    .on_hover_text(tip);

                    ui.add_space(8.0);
                    keycap(ui, &coord.settings.hotkeys.manual_toggle_key);
                    ui.add_space(12.0);

                    if let Some(session) = coord.active_session() {
                        let elapsed =
                            (Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
                        if session.is_livestream {
                            let (dot_col, label) = if coord.live_reconnecting {
                                (
                                    PIN_GOLD,
                                    format!("LIVE · Reconnecting ({})", format_ms(elapsed)),
                                )
                            } else if let Some(mbps) = coord.live_bitrate_mbps {
                                if coord.live_drop_pct >= 5.0 {
                                    (
                                        PIN_GOLD,
                                        format!(
                                            "LIVE · {} · {:.1} Mbps ({:.0}% drop)",
                                            format_ms(elapsed),
                                            mbps,
                                            coord.live_drop_pct
                                        ),
                                    )
                                } else {
                                    (
                                        SIGNAL_REC,
                                        format!("LIVE · {} · {:.1} Mbps", format_ms(elapsed), mbps),
                                    )
                                }
                            } else {
                                (SIGNAL_REC, format!("LIVE · {}", format_ms(elapsed)))
                            };
                            status_pill(ui, Some(dot_col), BG_CARD, dot_col, &label);
                        } else {
                            status_pill(
                                ui,
                                Some(SIGNAL_REC),
                                BG_CARD,
                                SIGNAL_REC,
                                &format!(
                                    "{} · {}",
                                    tr(lang, "Recording", "Đang quay"),
                                    format_ms(elapsed)
                                ),
                            );
                        }
                    } else if coord.is_replay_active() {
                        status_pill(
                            ui,
                            Some(PIN_GOLD),
                            BG_CARD,
                            PIN_GOLD,
                            tr(lang, "Replay Ready", "Replay sẵn sàng"),
                        );
                    }
                });
            });

            let banner_vis = ui.ctx().animate_bool_with_time(
                egui::Id::unique("topbar_banner_fade"),
                coord.banner_message.is_some(),
                0.16,
            );
            if let Some(msg) = coord.banner_message.clone() {
                ui.add_space(10.0);
                ui.scope(|ui| {
                    ui.set_opacity(banner_vis.max(0.05));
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
                                                RichText::new(tr(lang, "Dismiss", "Đóng"))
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
                });
            }

            let vod_vis = ui.ctx().animate_bool_with_time(
                egui::Id::unique("topbar_yt_vod_fade"),
                coord.last_youtube_vod.is_some(),
                0.16,
            );
            if let Some((yt_title, yt_url)) = coord.last_youtube_vod.clone() {
                ui.add_space(8.0);
                ui.scope(|ui| {
                    ui.set_opacity(vod_vis.max(0.05));
                    egui::Frame::NONE
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0, ACCENT_CRIMSON_BORDER))
                        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("YouTube VOD:")
                                        .font(font_semibold(12.5))
                                        .color(ACCENT_CRIMSON),
                                );
                                ui.label(
                                    RichText::new(format!("{} · {}", yt_title, yt_url))
                                        .size(12.5)
                                        .color(TEXT_PRIMARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(tr(lang, "Dismiss", "Đóng"))
                                                    .font(font_semibold(12.0))
                                                    .color(TEXT_MUTED),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        coord.last_youtube_vod = None;
                                    }
                                    ui.add_space(10.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(tr(
                                                    lang,
                                                    "Open on YouTube",
                                                    "Mở trên YouTube",
                                                ))
                                                .font(font_semibold(12.0))
                                                .color(TEXT_PRIMARY),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        ui.ctx().open_url(egui::OpenUrl::new_tab(&yt_url));
                                    }
                                    ui.add_space(10.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(tr(
                                                    lang,
                                                    "Copy Link",
                                                    "Sao chép link",
                                                ))
                                                .font(font_semibold(12.0))
                                                .color(ACCENT_CRIMSON),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(yt_url.clone());
                                        coord.banner_message =
                                            Some(format!("Copied YouTube link: {}", yt_url));
                                    }
                                });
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

    let active_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("tab_act"), active, 0.16);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("tab_hov"), resp.hovered(), 0.12);
    let hover_bg = crate::ui::widgets::lerp_color(egui::Color32::TRANSPARENT, BG_HOVER, hover_t);
    let bg = crate::ui::widgets::lerp_color(hover_bg, BG_RAISED, active_t);
    let p = ui.painter();
    if bg.a() > 0 {
        p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    }
    if active_t > 0.01 {
        let border = crate::ui::widgets::lerp_color(
            egui::Color32::TRANSPARENT,
            HAIRLINE_STRONG,
            active_t,
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let half_w = ((rect.width() - 20.0) * 0.5).max(0.0) * active_t;
        let cx = rect.center().x;
        p.line_segment(
            [
                Pos2::new(cx - half_w, rect.bottom() - 1.5),
                Pos2::new(cx + half_w, rect.bottom() - 1.5),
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
