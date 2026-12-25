use crate::coordinator::Coordinator;
use crate::theme::{
    ACCENT_CRIMSON, BG_CARD, BG_PAGE, BG_RAISED, HAIRLINE, HAIRLINE_STRONG, PIN_GOLD, RADIUS_CARD,
    RADIUS_CONTROL, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    font_semibold,
};
use crate::ui::widgets::{keycap, primary_button, secondary_button, status_pill, toggle_switch};
use egui::{Color32, CornerRadius, Pos2, RichText, Stroke, Ui, pos2, vec2};
use riot_detector::{
    LiveMatchPhase, LiveRoundOutcome, LiveTrackerPlayer, LiveTrackerSnapshot, RoundEndReason,
    rank_tier_name, rank_tier_rgb, rank_tier_short,
};

pub fn draw_tracker_panel(ui: &mut Ui, coord: &mut Coordinator) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_PAGE).inner_margin(28.0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_max_width(1080.0);

                // Top header & overlay controls
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Live Match Tracker")
                                .font(font_semibold(22.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "In-game Hold-TAB round timeline and Alt+T lobby ranks, RR & Peak stats.",
                            )
                            .size(13.5)
                            .color(TEXT_SECONDARY),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let tab_preview_label = if coord.tracker_tab_preview {
                            "Stop TAB Preview"
                        } else {
                            "Preview TAB Bar"
                        };
                        if primary_button(ui, None, tab_preview_label).clicked() {
                            coord.toggle_tracker_tab_preview();
                        }

                        ui.add_space(8.0);
                        let full_preview_label = if coord.tracker_preview_mode
                            && coord.tracker_overlay_visible
                        {
                            "Hide Alt+T Preview"
                        } else {
                            "Preview Alt+T Ranks"
                        };
                        if secondary_button(ui, None, full_preview_label).clicked() {
                            coord.toggle_tracker_preview();
                        }

                        if coord.live_tracker.is_some() {
                            ui.add_space(8.0);
                            let overlay_btn_label = if coord.tracker_overlay_visible {
                                "Hide Overlay"
                            } else {
                                "Show Overlay"
                            };
                            if secondary_button(ui, None, overlay_btn_label).clicked() {
                                coord.toggle_tracker_overlay();
                            }
                        }
                    });
                });

                ui.add_space(16.0);

                // Quick settings bar with crisp toggle switches
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CARD))
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            let mut changed = false;
                            changed |= inline_toggle(
                                ui,
                                &mut coord.settings.tracker_overlay_enabled,
                                "In-Game Overlay",
                            );
                            ui.add_space(18.0);
                            changed |= inline_toggle(
                                ui,
                                &mut coord.settings.tracker_hold_tab,
                                "Hold TAB Timeline",
                            );
                            ui.add_space(18.0);
                            changed |= inline_toggle(
                                ui,
                                &mut coord.settings.tracker_auto_show,
                                "Auto-show in Agent Select",
                            );
                            if changed {
                                if !coord.settings.tracker_overlay_enabled {
                                    coord.tracker_overlay_visible = false;
                                    coord.tracker_tab_preview = false;
                                }
                                let _ = coord.settings.save();
                                coord.sync_tracker_overlay_now();
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    keycap(ui, &coord.settings.hotkeys.toggle_tracker_key);
                                    ui.add_space(6.0);
                                    keycap(ui, "Hold TAB");
                                },
                            );
                        });
                    });

                ui.add_space(20.0);

                if let Some(snap) = coord.active_tracker_snapshot() {
                    draw_snapshot_view(
                        ui,
                        &snap,
                        coord.tracker_preview_mode || coord.tracker_tab_preview,
                    );
                } else {
                    draw_idle_tracker_card(ui, coord);
                }
            });
        });
}

fn inline_toggle(ui: &mut Ui, val: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if toggle_switch(ui, val).changed() {
            changed = true;
        }
        ui.label(
            RichText::new(label)
                .font(font_semibold(13.0))
                .color(if *val { TEXT_PRIMARY } else { TEXT_SECONDARY }),
        );
    });
    changed
}

fn draw_idle_tracker_card(ui: &mut Ui, coord: &mut Coordinator) {
    // Status banner
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(22, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                status_pill(ui, Some(PIN_GOLD), BG_RAISED, TEXT_PRIMARY, "IDLE");
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Waiting for Agent Select or Live Match")
                            .font(font_semibold(16.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(
                            "Automatically activates when you queue into Valorant. Use Borderless Windowed mode so overlays appear smoothly on top of the game.",
                        )
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                    );
                });
            });
        });

    ui.add_space(14.0);

    // Two-column feature overview with aligned actions
    let hotkey = coord.settings.hotkeys.toggle_tracker_key.clone();
    ui.columns(2, |cols| {
        // Left: Hold TAB Round Timeline Bar
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, HAIRLINE))
            .corner_radius(CornerRadius::same(RADIUS_CARD))
            .inner_margin(20.0)
            .show(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    keycap(ui, "Hold TAB");
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Match Round Timeline Bar")
                            .font(font_semibold(15.0))
                            .color(TEXT_PRIMARY),
                    );
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Docks cleanly beneath Valorant's scoreboard while holding TAB. Shows live score, Attack/Defense side, half splits, win/loss streaks, and round-by-round icons (1–24 + Overtime).",
                    )
                    .size(13.0)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(16.0);
                if primary_button(ui, None, "Preview TAB Timeline").clicked() {
                    coord.toggle_tracker_tab_preview();
                }
            });

        // Right: Alt+T Full Lobby Ranks
        egui::Frame::NONE
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0, HAIRLINE))
            .corner_radius(CornerRadius::same(RADIUS_CARD))
            .inner_margin(20.0)
            .show(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    keycap(ui, &hotkey);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Full 10-Player Lobby Ranks")
                            .font(font_semibold(15.0))
                            .color(TEXT_PRIMARY),
                    );
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Toggle anytime (or auto-show during Agent Select) to inspect every player's Current Rank, RR, last match delta, Peak Rank, Act Win%, and quick Tracker.gg profile links.",
                    )
                    .size(13.0)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(16.0);
                if secondary_button(ui, None, "Preview Alt+T Ranks").clicked() {
                    coord.toggle_tracker_preview();
                }
            });
    });
}

fn draw_snapshot_view(ui: &mut Ui, snap: &LiveTrackerSnapshot, is_preview: bool) {
    // Match header summary
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let phase_color = match snap.phase {
                    LiveMatchPhase::Pregame => PIN_GOLD,
                    LiveMatchPhase::InGame => SIGNAL_REC,
                };
                status_pill(
                    ui,
                    Some(phase_color),
                    BG_RAISED,
                    TEXT_PRIMARY,
                    snap.phase.label(),
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!("{} · {}", snap.map_name, snap.queue_mode))
                        .font(font_semibold(16.0))
                        .color(TEXT_PRIMARY),
                );
                if snap.phase == LiveMatchPhase::InGame {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(format!("{}", snap.ally_score))
                            .font(font_semibold(16.0))
                            .color(SEMANTIC_POS),
                    );
                    ui.label(
                        RichText::new(":")
                            .font(font_semibold(15.0))
                            .color(TEXT_MUTED),
                    );
                    ui.label(
                        RichText::new(format!("{}", snap.enemy_score))
                            .font(font_semibold(16.0))
                            .color(SIGNAL_REC),
                    );
                }
                if is_preview {
                    ui.add_space(8.0);
                    status_pill(ui, Some(PIN_GOLD), BG_RAISED, PIN_GOLD, "DEMO PREVIEW");
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !snap.mmr_loaded {
                        ui.add(egui::Spinner::new().size(15.0).color(ACCENT_CRIMSON));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Fetching player ranks...")
                                .size(12.5)
                                .color(PIN_GOLD),
                        );
                    } else {
                        let total = snap.allies.len() + snap.enemies.len();
                        ui.label(
                            RichText::new(format!("{} Players Synced", total))
                                .size(12.5)
                                .color(SEMANTIC_POS),
                        );
                    }
                });
            });
        });

    if snap.phase == LiveMatchPhase::InGame {
        ui.add_space(14.0);
        draw_round_timeline_card(ui, snap);
    }

    ui.add_space(14.0);

    let ally_avg = snap.team_avg_tier(true);
    draw_team_card(
        ui,
        "MY TEAM",
        SEMANTIC_POS,
        ally_avg,
        &snap.allies,
        snap.mmr_loaded,
    );

    if !snap.enemies.is_empty() {
        ui.add_space(14.0);
        let enemy_avg = snap.team_avg_tier(false);
        draw_team_card(
            ui,
            "ENEMY TEAM",
            SIGNAL_REC,
            enemy_avg,
            &snap.enemies,
            snap.mmr_loaded,
        );
    }
}

fn draw_round_timeline_card(ui: &mut Ui, snap: &LiveTrackerSnapshot) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            let cur_round = snap.current_round();
            let max_round = snap.max_display_round();
            let (h1_a, h1_e) = snap.first_half_score();
            let (h2_a, h2_e) = snap.second_half_score();
            let (ot_a, ot_e) = snap.overtime_score();

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("MATCH ROUND TIMELINE")
                        .font(font_semibold(12.5))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                let rd_txt = if cur_round > 24 {
                    format!("OT Round {}", cur_round)
                } else {
                    format!("Round {}", cur_round)
                };
                status_pill(ui, Some(PIN_GOLD), BG_RAISED, TEXT_PRIMARY, &rd_txt);

                if let Some(is_atk) = snap.is_ally_attacking_round(cur_round) {
                    ui.add_space(6.0);
                    let (side_txt, side_col) = if is_atk {
                        ("ATTACK", SIGNAL_REC)
                    } else {
                        ("DEFENSE", SEMANTIC_POS)
                    };
                    status_pill(ui, Some(side_col), BG_RAISED, side_col, side_txt);
                }

                ui.add_space(8.0);
                let half_summary = if cur_round > 24 || ot_a > 0 || ot_e > 0 {
                    format!(
                        "1H {}-{}  ·  2H {}-{}  ·  OT {}-{}",
                        h1_a, h1_e, h2_a, h2_e, ot_a, ot_e
                    )
                } else if cur_round > 12 {
                    format!("1st Half {}-{}  ·  2nd Half {}-{}", h1_a, h1_e, h2_a, h2_e)
                } else {
                    format!("1st Half {}-{}", h1_a, h1_e)
                };
                ui.label(
                    RichText::new(half_summary)
                        .monospace()
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );

                if let Some((win_streak, count)) = snap.current_streak()
                    && count >= 2
                {
                    ui.add_space(8.0);
                    let (st_txt, st_col) = if win_streak {
                        (format!("{}W STREAK", count), SEMANTIC_POS)
                    } else {
                        (format!("{}L STREAK", count), SIGNAL_REC)
                    };
                    status_pill(ui, Some(st_col), BG_RAISED, st_col, &st_txt);
                }
            });

            ui.add_space(10.0);

            #[derive(Clone, Copy)]
            enum UiSlot {
                Round(u32),
                HalfDivider,
                OtDivider,
                OtPlaceholder,
            }

            let mut slots: Vec<UiSlot> = Vec::with_capacity(32);
            for r in 1..=12 {
                slots.push(UiSlot::Round(r));
            }
            slots.push(UiSlot::HalfDivider);
            for r in 13..=24 {
                slots.push(UiSlot::Round(r));
            }
            if max_round >= 25 {
                slots.push(UiSlot::OtDivider);
                for r in 25..=max_round {
                    slots.push(UiSlot::Round(r));
                }
            } else {
                slots.push(UiSlot::OtPlaceholder);
            }

            let label_w = 42.0;
            let min_slot_w = 28.0;
            let needed_w = label_w + (slots.len() as f32) * min_slot_w;
            let avail_w = ui.available_width();
            let draw_w = avail_w.max(needed_w);
            let total_h = 84.0;

            egui::ScrollArea::horizontal()
                .id_salt("round_timeline_hscroll")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(draw_w, total_h), egui::Sense::hover());
                    let painter = ui.painter();

                    let x0 = rect.left() + label_w;
                    let slot_w = (rect.width() - label_w) / (slots.len() as f32);
                    let center_y = rect.top() + 33.0;

                    painter.text(
                        pos2(rect.left() + 4.0, rect.top() + 16.0),
                        egui::Align2::LEFT_CENTER,
                        "WIN",
                        font_semibold(10.5),
                        SEMANTIC_POS,
                    );
                    painter.text(
                        pos2(rect.left() + 4.0, rect.top() + 50.0),
                        egui::Align2::LEFT_CENTER,
                        "LOSS",
                        font_semibold(10.5),
                        SIGNAL_REC,
                    );
                    painter.text(
                        pos2(rect.left() + 4.0, rect.bottom() - 10.0),
                        egui::Align2::LEFT_CENTER,
                        "RD",
                        font_semibold(10.0),
                        TEXT_MUTED,
                    );

                    painter.line_segment(
                        [pos2(x0, center_y), pos2(rect.right(), center_y)],
                        Stroke::new(1.0, Color32::from_white_alpha(38)),
                    );

                    let hover_pos = response.hover_pos();
                    let mut hovered_tooltip: Option<String> = None;

                    for (slot_idx, kind) in slots.iter().copied().enumerate() {
                        let sx = x0 + (slot_idx as f32) * slot_w;
                        let cx = sx + slot_w * 0.5;
                        let slot_rect =
                            egui::Rect::from_min_size(pos2(sx, rect.top()), vec2(slot_w, total_h));

                        match kind {
                            UiSlot::HalfDivider => {
                                painter.line_segment(
                                    [pos2(cx, rect.top() + 4.0), pos2(cx, center_y - 10.0)],
                                    Stroke::new(1.0, Color32::from_white_alpha(28)),
                                );
                                painter.line_segment(
                                    [pos2(cx, center_y + 10.0), pos2(cx, rect.bottom() - 20.0)],
                                    Stroke::new(1.0, Color32::from_white_alpha(28)),
                                );
                                painter.text(
                                    pos2(cx, center_y),
                                    egui::Align2::CENTER_CENTER,
                                    "↻",
                                    font_semibold(14.0),
                                    TEXT_SECONDARY,
                                );
                                painter.text(
                                    pos2(cx, rect.bottom() - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    "HALF",
                                    font_semibold(9.5),
                                    TEXT_MUTED,
                                );
                            }
                            UiSlot::OtDivider => {
                                painter.line_segment(
                                    [pos2(cx, rect.top() + 4.0), pos2(cx, center_y - 10.0)],
                                    Stroke::new(1.0, PIN_GOLD),
                                );
                                painter.line_segment(
                                    [pos2(cx, center_y + 10.0), pos2(cx, rect.bottom() - 20.0)],
                                    Stroke::new(1.0, PIN_GOLD),
                                );
                                painter.text(
                                    pos2(cx, center_y),
                                    egui::Align2::CENTER_CENTER,
                                    "↻",
                                    font_semibold(14.0),
                                    PIN_GOLD,
                                );
                                painter.text(
                                    pos2(cx, rect.bottom() - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    "OT",
                                    font_semibold(9.5),
                                    PIN_GOLD,
                                );
                            }
                            UiSlot::OtPlaceholder => {
                                painter.circle_filled(
                                    pos2(cx, center_y),
                                    1.5,
                                    Color32::from_white_alpha(44),
                                );
                                painter.text(
                                    pos2(cx, rect.bottom() - 10.0),
                                    egui::Align2::CENTER_CENTER,
                                    "OT",
                                    font_semibold(10.5),
                                    TEXT_MUTED,
                                );
                            }
                            UiSlot::Round(round_num) => {
                                if round_num >= 27 && (round_num - 25) % 2 == 0 {
                                    painter.line_segment(
                                        [pos2(sx, rect.top() + 6.0), pos2(sx, rect.bottom() - 22.0)],
                                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 192, 74, 48)),
                                    );
                                }

                                let outcome =
                                    snap.round_history.iter().find(|r| r.round_num == round_num);
                                let is_current = round_num == cur_round;

                                if let Some(o) = outcome {
                                    if o.ally_won {
                                        let box_r = egui::Rect::from_min_max(
                                            pos2(sx + 2.5, rect.top() + 4.0),
                                            pos2(sx + slot_w - 2.5, center_y - 2.0),
                                        );
                                        painter.rect_filled(
                                            box_r,
                                            3.0,
                                            Color32::from_rgba_unmultiplied(52, 224, 150, 28),
                                        );
                                        painter.line_segment(
                                            [
                                                pos2(sx + 2.5, center_y - 1.5),
                                                pos2(sx + slot_w - 2.5, center_y - 1.5),
                                            ],
                                            Stroke::new(2.0, SEMANTIC_POS),
                                        );
                                        draw_egui_round_icon(
                                            painter,
                                            pos2(cx, rect.top() + 17.5),
                                            o,
                                            SEMANTIC_POS,
                                        );
                                    } else {
                                        let box_r = egui::Rect::from_min_max(
                                            pos2(sx + 2.5, center_y + 2.0),
                                            pos2(sx + slot_w - 2.5, rect.bottom() - 21.0),
                                        );
                                        painter.rect_filled(
                                            box_r,
                                            3.0,
                                            Color32::from_rgba_unmultiplied(255, 76, 92, 28),
                                        );
                                        painter.line_segment(
                                            [
                                                pos2(sx + 2.5, center_y + 1.5),
                                                pos2(sx + slot_w - 2.5, center_y + 1.5),
                                            ],
                                            Stroke::new(2.0, SIGNAL_REC),
                                        );
                                        draw_egui_round_icon(
                                            painter,
                                            pos2(cx, center_y + 16.5),
                                            o,
                                            SIGNAL_REC,
                                        );
                                    }

                                    if let Some(hp) = hover_pos
                                        && slot_rect.contains(hp)
                                    {
                                        let res = if o.ally_won { "WIN" } else { "LOSS" };
                                        let side = if o.ally_attacking { "Attack" } else { "Defense" };
                                        let ot_tag = if o.round_num >= 25 { " (OT)" } else { "" };
                                        let detail = if o.reason == RoundEndReason::Unknown {
                                            format!("Side: {}{} (live score update)", side, ot_tag)
                                        } else {
                                            format!("{} · Side: {}{}", o.reason.label(), side, ot_tag)
                                        };
                                        hovered_tooltip =
                                            Some(format!("Round {} — {}\n{}", o.round_num, res, detail));
                                    }
                                } else if is_current {
                                    let cur_r = egui::Rect::from_min_max(
                                        pos2(sx + 2.5, rect.top() + 4.0),
                                        pos2(sx + slot_w - 2.5, rect.bottom() - 21.0),
                                    );
                                    painter.rect_filled(
                                        cur_r,
                                        3.0,
                                        Color32::from_rgba_unmultiplied(245, 192, 74, 22),
                                    );
                                    painter.circle_filled(pos2(cx, center_y), 3.0, PIN_GOLD);
                                } else {
                                    painter.circle_filled(
                                        pos2(cx, center_y),
                                        1.5,
                                        Color32::from_white_alpha(44),
                                    );
                                }

                                let lbl = round_num.to_string();
                                if is_current {
                                    let pill_r = egui::Rect::from_center_size(
                                        pos2(cx, rect.bottom() - 10.0),
                                        vec2((slot_w - 6.0).max(18.0), 16.0),
                                    );
                                    painter.rect_filled(
                                        pill_r,
                                        3.0,
                                        Color32::from_rgba_unmultiplied(245, 192, 74, 48),
                                    );
                                    painter.text(
                                        pos2(cx, rect.bottom() - 10.0),
                                        egui::Align2::CENTER_CENTER,
                                        lbl,
                                        font_semibold(10.5),
                                        PIN_GOLD,
                                    );
                                } else {
                                    painter.text(
                                        pos2(cx, rect.bottom() - 10.0),
                                        egui::Align2::CENTER_CENTER,
                                        lbl,
                                        font_semibold(10.5),
                                        if round_num >= 25 && outcome.is_some() {
                                            PIN_GOLD
                                        } else if outcome.is_some() {
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_MUTED
                                        },
                                    );
                                }
                            }
                        }
                    }

                    if let Some(tip) = hovered_tooltip {
                        response.on_hover_text(tip);
                    }
                });
        });
}

fn draw_egui_round_icon(
    painter: &egui::Painter,
    c: Pos2,
    outcome: &LiveRoundOutcome,
    col: Color32,
) {
    let st = Stroke::new(1.5, col);
    match outcome.reason {
        RoundEndReason::Elimination => {
            painter.circle_stroke(c, 4.5, st);
            painter.circle_filled(c, 1.3, col);
            painter.line_segment([pos2(c.x, c.y - 7.0), pos2(c.x, c.y - 3.3)], st);
            painter.line_segment([pos2(c.x, c.y + 3.3), pos2(c.x, c.y + 7.0)], st);
            painter.line_segment([pos2(c.x - 7.0, c.y), pos2(c.x - 3.3, c.y)], st);
            painter.line_segment([pos2(c.x + 3.3, c.y), pos2(c.x + 7.0, c.y)], st);
        }
        RoundEndReason::SpikeDetonated => {
            painter.circle_filled(c, 2.2, col);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let r = if i % 2 == 0 { 7.0 } else { 5.0 };
                painter.line_segment(
                    [
                        pos2(c.x + a.cos() * 2.4, c.y + a.sin() * 2.4),
                        pos2(c.x + a.cos() * r, c.y + a.sin() * r),
                    ],
                    st,
                );
            }
        }
        RoundEndReason::SpikeDefused => {
            painter.circle_stroke(c, 5.8, Stroke::new(1.3, col));
            painter.line_segment([pos2(c.x - 2.8, c.y + 0.3), pos2(c.x - 0.5, c.y + 2.6)], Stroke::new(1.7, col));
            painter.line_segment([pos2(c.x - 0.5, c.y + 2.6), pos2(c.x + 3.2, c.y - 2.3)], Stroke::new(1.7, col));
        }
        RoundEndReason::TimeExpired => {
            painter.circle_stroke(c, 5.6, st);
            painter.line_segment([c, pos2(c.x, c.y - 3.5)], st);
            painter.line_segment([c, pos2(c.x + 2.6, c.y + 1.5)], st);
        }
        RoundEndReason::Surrender => {
            painter.line_segment([pos2(c.x - 3.0, c.y - 5.5), pos2(c.x - 3.0, c.y + 5.8)], st);
            painter.line_segment([pos2(c.x - 2.8, c.y - 5.0), pos2(c.x + 3.8, c.y - 2.4)], st);
            painter.line_segment([pos2(c.x + 3.8, c.y - 2.4), pos2(c.x - 2.8, c.y + 0.2)], st);
        }
        RoundEndReason::Unknown => {
            let winner_atk = if outcome.ally_won {
                outcome.ally_attacking
            } else {
                !outcome.ally_attacking
            };
            if winner_atk {
                painter.line_segment([pos2(c.x - 4.5, c.y + 4.5), pos2(c.x + 4.3, c.y - 4.3)], Stroke::new(1.7, col));
                painter.line_segment([pos2(c.x + 0.8, c.y - 4.5), pos2(c.x + 4.5, c.y - 4.5)], st);
                painter.line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y - 0.8)], st);
                painter.line_segment([pos2(c.x - 4.0, c.y + 1.2), pos2(c.x - 1.2, c.y + 4.0)], st);
            } else {
                painter.line_segment([pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y - 4.5)], st);
                painter.line_segment([pos2(c.x - 4.5, c.y - 4.5), pos2(c.x - 4.5, c.y + 0.6)], st);
                painter.line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 0.6)], st);
                painter.line_segment([pos2(c.x - 4.5, c.y + 0.6), pos2(c.x, c.y + 5.6)], st);
                painter.line_segment([pos2(c.x + 4.5, c.y + 0.6), pos2(c.x, c.y + 5.6)], st);
            }
        }
    }
}

fn draw_team_card(
    ui: &mut Ui,
    title: &str,
    accent: Color32,
    avg_tier: Option<u32>,
    players: &[LiveTrackerPlayer],
    mmr_loaded: bool,
) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(18.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                let (bar_rect, _) = ui.allocate_exact_size(vec2(4.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(bar_rect, 2.0, accent);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("{} ({})", title, players.len()))
                        .font(font_semibold(14.5))
                        .color(accent),
                );
                if let Some(avg) = avg_tier {
                    let (r, g, b) = rank_tier_rgb(avg);
                    ui.add_space(10.0);
                    status_pill(
                        ui,
                        Some(Color32::from_rgb(r, g, b)),
                        BG_RAISED,
                        Color32::from_rgb(r, g, b),
                        &format!("AVG {}", rank_tier_name(avg)),
                    );
                }
            });

            ui.add_space(12.0);

            egui::ScrollArea::horizontal()
                .id_salt(format!("tracker_hscroll_{}", title))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new(format!("tracker_grid_{}", title))
                        .num_columns(7)
                        .spacing([18.0, 10.0])
                        .striped(true)
                        .min_col_width(72.0)
                        .show(ui, |ui| {
                            for hdr in [
                                "AGENT",
                                "PLAYER",
                                "LEVEL",
                                "CURRENT RANK",
                                "RR / LAST",
                                "PEAK",
                                "ACT WIN% / PROFILE",
                            ] {
                                ui.label(
                                    RichText::new(hdr)
                                        .font(font_semibold(11.5))
                                        .color(TEXT_MUTED),
                                );
                            }
                            ui.end_row();

                            for p in players {
                                // Agent
                                let agent_col = if p.agent_locked {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_MUTED
                                };
                                ui.label(
                                    RichText::new(&p.agent_name)
                                        .font(font_semibold(13.5))
                                        .color(agent_col),
                                );

                                // Player Name#Tag
                                let name_col = if p.is_self { PIN_GOLD } else { TEXT_PRIMARY };
                                let mut label = p.riot_id();
                                if p.is_self {
                                    label.push_str(" (You)");
                                } else if p.incognito {
                                    label.push_str(" [Streamer]");
                                }
                                ui.label(
                                    RichText::new(label)
                                        .font(font_semibold(13.5))
                                        .color(name_col),
                                );

                                // Level
                                let lvl = if p.account_level > 0 {
                                    format!("Lv.{}", p.account_level)
                                } else {
                                    "—".to_string()
                                };
                                ui.label(
                                    RichText::new(lvl)
                                        .monospace()
                                        .size(13.0)
                                        .color(TEXT_SECONDARY),
                                );

                                // Current Rank with colored tier dot
                                let (rr_r, rr_g, rr_b) = rank_tier_rgb(p.current_tier);
                                let rank_col = Color32::from_rgb(rr_r, rr_g, rr_b);
                                let rank_txt = if !mmr_loaded && p.current_tier == 0 {
                                    "Loading...".to_string()
                                } else if p.leaderboard_rank > 0 {
                                    format!(
                                        "{} #{}",
                                        rank_tier_name(p.current_tier),
                                        p.leaderboard_rank
                                    )
                                } else {
                                    rank_tier_name(p.current_tier).to_string()
                                };
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if p.current_tier >= 3 {
                                        let (dr, _) = ui.allocate_exact_size(
                                            vec2(8.0, 14.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dr.center(), 3.5, rank_col);
                                    }
                                    ui.label(
                                        RichText::new(rank_txt)
                                            .font(font_semibold(13.5))
                                            .color(rank_col),
                                    );
                                });

                                // RR + delta
                                ui.horizontal(|ui| {
                                    if p.current_tier >= 3 {
                                        ui.label(
                                            RichText::new(format!("{} RR", p.current_rr))
                                                .monospace()
                                                .size(13.0)
                                                .color(TEXT_PRIMARY),
                                        );
                                        if let Some(d) = p.last_rr_delta {
                                            let (txt, col) = if d >= 0 {
                                                (format!("(+{})", d), SEMANTIC_POS)
                                            } else {
                                                (format!("({})", d), SIGNAL_REC)
                                            };
                                            ui.label(
                                                RichText::new(txt)
                                                    .monospace()
                                                    .size(12.5)
                                                    .color(col),
                                            );
                                        }
                                    } else {
                                        ui.label(RichText::new("—").color(TEXT_MUTED));
                                    }
                                });

                                // Peak Rank
                                let (pr, pg, pb) = rank_tier_rgb(p.peak_tier);
                                let peak_col = Color32::from_rgb(pr, pg, pb);
                                let peak_txt = if p.peak_tier >= 3 {
                                    rank_tier_short(p.peak_tier).to_string()
                                } else {
                                    "—".to_string()
                                };
                                ui.label(
                                    RichText::new(peak_txt)
                                        .font(font_semibold(13.0))
                                        .color(peak_col),
                                );

                                // Win% + Open Tracker.gg button
                                ui.horizontal(|ui| {
                                    if let Some(wr) = p.win_rate_pct() {
                                        let col = if wr >= 53.0 {
                                            SEMANTIC_POS
                                        } else if wr < 46.0 {
                                            SIGNAL_REC
                                        } else {
                                            TEXT_SECONDARY
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{:.0}% ({}W)",
                                                wr, p.season_wins
                                            ))
                                            .monospace()
                                            .size(12.5)
                                            .color(col),
                                        );
                                    } else {
                                        ui.label(RichText::new("—").size(12.5).color(TEXT_MUTED));
                                    }

                                    if let Some(url) = p.tracker_gg_url() {
                                        ui.add_space(8.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Tracker.gg ↗")
                                                        .font(font_semibold(12.0))
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .fill(BG_RAISED)
                                                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                                                .corner_radius(CornerRadius::same(RADIUS_CONTROL)),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            open_url_in_browser(&url);
                                        }
                                    }
                                });

                                ui.end_row();
                            }
                        });
                });
        });
}

fn open_url_in_browser(url: &str) {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}
