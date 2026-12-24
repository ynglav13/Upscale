use crate::coordinator::Coordinator;
use crate::theme::{
    ACCENT_CRIMSON, BG_CARD, BG_PAGE, BG_RAISED, HAIRLINE, HAIRLINE_STRONG, PIN_GOLD, RADIUS_CARD,
    RADIUS_CONTROL, SEMANTIC_POS, SIGNAL_REC, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    font_semibold,
};
use crate::ui::widgets::{keycap, primary_button, secondary_button, status_pill};
use egui::{Color32, CornerRadius, RichText, Stroke, Ui, vec2};
use riot_detector::{
    LiveMatchPhase, LiveTrackerPlayer, LiveTrackerSnapshot, rank_tier_name, rank_tier_rgb,
    rank_tier_short,
};

pub fn draw_tracker_panel(ui: &mut Ui, coord: &mut Coordinator) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_PAGE).inner_margin(24.0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_max_width(1060.0);

                // Top header & overlay controls
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Live Match Tracker")
                                .font(font_semibold(22.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(
                                "Real-time Valorant lobby ranks, RR, peak tier, Act win rate & 1-click Tracker.gg profiles",
                            )
                            .size(13.0)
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

                        ui.add_space(6.0);
                        let full_preview_label = if coord.tracker_preview_mode
                            && coord.tracker_overlay_visible
                        {
                            "Hide Full Preview"
                        } else {
                            "Preview Full"
                        };
                        if secondary_button(ui, None, full_preview_label).clicked() {
                            coord.toggle_tracker_preview();
                        }

                        ui.add_space(6.0);
                        if coord.live_tracker.is_some() {
                            let overlay_btn_label = if coord.tracker_overlay_visible {
                                "Hide Full"
                            } else {
                                "Show Full"
                            };
                            if secondary_button(ui, None, overlay_btn_label).clicked() {
                                coord.toggle_tracker_overlay();
                            }
                            ui.add_space(6.0);
                        }
                        keycap(ui, "Hold TAB");
                        ui.add_space(4.0);
                        keycap(ui, &coord.settings.hotkeys.toggle_tracker_key);
                    });
                });

                ui.add_space(14.0);

                // Quick settings bar
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(CornerRadius::same(RADIUS_CARD))
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let mut changed = false;
                            changed |= ui
                                .checkbox(
                                    &mut coord.settings.tracker_overlay_enabled,
                                    "Overlay Enabled",
                                )
                                .changed();
                            ui.add_space(14.0);
                            changed |= ui
                                .checkbox(
                                    &mut coord.settings.tracker_hold_tab,
                                    "Show under Scoreboard while holding TAB",
                                )
                                .changed();
                            ui.add_space(14.0);
                            changed |= ui
                                .checkbox(
                                    &mut coord.settings.tracker_auto_show,
                                    "Auto-show in Agent Select",
                                )
                                .changed();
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
                                    ui.label(
                                        RichText::new(
                                            "Requires Borderless Windowed in Valorant",
                                        )
                                        .size(12.0)
                                        .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });
                    });

                ui.add_space(18.0);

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

fn draw_idle_tracker_card(ui: &mut Ui, coord: &mut Coordinator) {
    egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0, HAIRLINE))
        .corner_radius(CornerRadius::same(RADIUS_CARD))
        .inner_margin(32.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Waiting for Agent Select or Live Match")
                        .font(font_semibold(17.0))
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "In Agent Select, Upscale automatically shows your team's Ranks, RR, Peak Rank & Win%.\nIn-game, hold TAB (just like Tracker.gg) to reveal the compact 2-column rank bar right under Valorant's scoreboard — or press {} anytime for the full overlay.",
                        coord.settings.hotkeys.toggle_tracker_key
                    ))
                    .size(13.0)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if primary_button(ui, None, "Preview Hold-TAB Bar").clicked() {
                        coord.toggle_tracker_tab_preview();
                    }
                    ui.add_space(8.0);
                    if secondary_button(ui, None, "Preview Full Overlay").clicked() {
                        coord.toggle_tracker_preview();
                    }
                });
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
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal(|ui| {
                let (bar_rect, _) = ui.allocate_exact_size(vec2(4.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(bar_rect, 2.0, accent);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("{} ({})", title, players.len()))
                        .font(font_semibold(14.0))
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

            ui.add_space(10.0);

            egui::Grid::new(format!("tracker_grid_{}", title))
                .num_columns(7)
                .spacing([14.0, 8.0])
                .striped(true)
                .min_col_width(68.0)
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
                                .font(font_semibold(11.0))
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
                                .font(font_semibold(13.0))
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
                        ui.label(RichText::new(label).font(font_semibold(13.0)).color(name_col));

                        // Level
                        let lvl = if p.account_level > 0 {
                            format!("Lv.{}", p.account_level)
                        } else {
                            "—".to_string()
                        };
                        ui.label(RichText::new(lvl).monospace().size(12.5).color(TEXT_SECONDARY));

                        // Current Rank
                        let (rr_r, rr_g, rr_b) = rank_tier_rgb(p.current_tier);
                        let rank_col = Color32::from_rgb(rr_r, rr_g, rr_b);
                        let rank_txt = if !mmr_loaded && p.current_tier == 0 {
                            "Loading...".to_string()
                        } else if p.leaderboard_rank > 0 {
                            format!("{} #{}", rank_tier_name(p.current_tier), p.leaderboard_rank)
                        } else {
                            rank_tier_name(p.current_tier).to_string()
                        };
                        ui.label(
                            RichText::new(rank_txt)
                                .font(font_semibold(13.0))
                                .color(rank_col),
                        );

                        // RR + delta
                        ui.horizontal(|ui| {
                            if p.current_tier >= 3 {
                                ui.label(
                                    RichText::new(format!("{} RR", p.current_rr))
                                        .monospace()
                                        .size(12.5)
                                        .color(TEXT_PRIMARY),
                                );
                                if let Some(d) = p.last_rr_delta {
                                    let (txt, col) = if d >= 0 {
                                        (format!("(+{})", d), SEMANTIC_POS)
                                    } else {
                                        (format!("({})", d), SIGNAL_REC)
                                    };
                                    ui.label(RichText::new(txt).monospace().size(12.0).color(col));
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
                                .font(font_semibold(12.5))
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
                                    RichText::new(format!("{:.0}% ({}W)", wr, p.season_wins))
                                        .monospace()
                                        .size(12.0)
                                        .color(col),
                                );
                            } else {
                                ui.label(RichText::new("—").size(12.0).color(TEXT_MUTED));
                            }

                            if let Some(url) = p.tracker_gg_url() {
                                ui.add_space(6.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Tracker.gg ↗")
                                                .size(11.5)
                                                .color(TEXT_PRIMARY),
                                        )
                                        .fill(BG_RAISED)
                                        .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                                        .corner_radius(CornerRadius::same(RADIUS_CONTROL)),
                                    )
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
}

fn open_url_in_browser(url: &str) {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}
