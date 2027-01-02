pub mod game_emblems;
pub mod hero_art;
pub mod icons;
pub mod library;
pub mod settings_ui;
pub mod timeline;
pub mod toast_overlay;
pub mod top_bar;
pub mod tracker_overlay;
pub mod tracker_ui;
pub mod widgets;

use crate::coordinator::{Coordinator, UiCommand, format_ms};
use crate::player_view::VideoPlayerView;
use crate::single_instance::SingleInstanceGuard;
use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_BORDER, ACCENT_CRIMSON_SOFT, BG_CARD, BG_HOVER, BG_PAGE,
    BG_RAISED, BG_SIDEBAR, HAIRLINE, HAIRLINE_STRONG, RADIUS_CARD, RADIUS_CONTROL, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY, font_semibold, install_theme,
};
use crate::thumbnails::ThumbnailCache;
use crate::ui::library::draw_library_panel;
use crate::ui::settings_ui::{SettingsUiState, draw_settings_panel};
use crate::ui::timeline::{TimelineState, draw_player_and_timeline};
use crate::ui::top_bar::draw_top_bar;
use crate::ui::tracker_ui::draw_tracker_panel;
use crate::ui::widgets::{lerp_color, primary_button, secondary_button};
use crate::updater::{APP_VERSION, UpdateState};
use eframe::egui::{self, Stroke, ViewportCommand};
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Library,
    Tracker,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilter {
    Matches,
    Clips,
    Starred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedMedia {
    Match(i64),
    Clip(i64),
}

pub struct UpscaleApp {
    coord: Coordinator,
    player: VideoPlayerView,
    thumbnails: ThumbnailCache,
    active_tab: AppTab,
    filter: LibraryFilter,
    search: String,
    selected: Option<SelectedMedia>,
    timeline: TimelineState,
    settings_ui: SettingsUiState,
    _tray: Option<TrayIcon>,
    menu_status_item: Option<MenuItem>,
    menu_open_id: Option<tray_icon::menu::MenuId>,
    menu_toggle_id: Option<tray_icon::menu::MenuId>,
    menu_quit_id: Option<tray_icon::menu::MenuId>,
    last_tray_recording: bool,
    last_tray_sec: i64,
    really_quit: bool,
    window_hidden: bool,
    pending_initial_hide: u8,
    show_whats_new: bool,
    single_instance: SingleInstanceGuard,
}

impl UpscaleApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        single_instance: SingleInstanceGuard,
        start_minimized: bool,
    ) -> Self {
        install_theme(&cc.egui_ctx);
        std::thread::spawn(game_emblems::cleanup_legacy_icon_caches);
        let waker_ctx = cc.egui_ctx.clone();
        let waker: std::sync::Arc<dyn Fn() + Send + Sync> =
            std::sync::Arc::new(move || waker_ctx.request_repaint());
        single_instance.start_listener(std::sync::Arc::clone(&waker));
        let coord = Coordinator::init(true, Some(waker)).expect("Failed to initialize Coordinator");

        let first_selected = coord
            .matches
            .first()
            .map(|m| SelectedMedia::Match(m.id))
            .or_else(|| coord.clips.first().map(|c| SelectedMedia::Clip(c.id)));

        let tray_icon_idle = create_tray_icon_rgba(false);
        let (tray, status_item, open_id, toggle_id, quit_id) =
            build_system_tray(tray_icon_idle);
        let show_whats_new = coord.settings.last_seen_version != APP_VERSION;

        Self {
            coord,
            player: VideoPlayerView::new(),
            thumbnails: ThumbnailCache::new(),
            active_tab: AppTab::Library,
            filter: LibraryFilter::Matches,
            search: String::new(),
            selected: first_selected,
            timeline: TimelineState::default(),
            settings_ui: SettingsUiState::default(),
            _tray: tray,
            menu_status_item: status_item,
            menu_open_id: open_id,
            menu_toggle_id: toggle_id,
            menu_quit_id: quit_id,
            last_tray_recording: false,
            last_tray_sec: -1,
            really_quit: false,
            window_hidden: start_minimized,
            pending_initial_hide: if start_minimized { 4 } else { 0 },
            show_whats_new,
            single_instance,
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.pending_initial_hide = 0;
        self.window_hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        if ctx.input(|i| i.viewport().minimized) != Some(false) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        }
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        self.pending_initial_hide = 0;
        self.window_hidden = true;
        self.player.unload();
        self.timeline.clear_textures();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn update_tray_status(&mut self) {
        let Some(tray) = &self._tray else {
            return;
        };
        let is_rec = self.coord.is_recording();
        if is_rec {
            if !self.last_tray_recording {
                self.last_tray_recording = true;
            }
            if let Some(session) = self.coord.active_session() {
                let elapsed_ms =
                    (chrono::Utc::now().timestamp_millis() - session.started_at_epoch_ms).max(0);
                let elapsed_sec = elapsed_ms / 1000;
                if elapsed_sec != self.last_tray_sec {
                    self.last_tray_sec = elapsed_sec;
                    let clock = format_ms(elapsed_ms);
                    let match_label = self
                        .coord
                        .active_match
                        .as_ref()
                        .map(|m| format!("{} ({})", m.map_name, m.queue_mode.display_name()))
                        .unwrap_or_else(|| "Manual Capture".to_string());
                    let tip = format!("● REC {} · {}", clock, match_label);
                    let _ = tray.set_tooltip(Some(&tip));
                    if let Some(item) = &self.menu_status_item {
                        item.set_text(format!("● REC {}", clock));
                    }
                }
            }
        } else if self.last_tray_recording {
            self.last_tray_recording = false;
            self.last_tray_sec = -1;
            let _ = tray.set_tooltip(Some("Upscale"));
            if let Some(item) = &self.menu_status_item {
                item.set_text("Idle · Ready");
            }
        }
    }
}

impl eframe::App for UpscaleApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.pending_initial_hide > 0 && self.window_hidden {
            self.pending_initial_hide -= 1;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        } else if self.window_hidden
            && ctx.input(|i| i.viewport().focused == Some(true) && i.viewport().minimized != Some(true))
        {
            // Safeguard: if OS/eframe ever surfaces and focuses the window, never leave it unpainted (black)
            self.window_hidden = false;
            ctx.request_repaint();
        }

        if self.single_instance.take_show_request() {
            self.show_window(ctx);
        }

        if ctx.input(|i| i.viewport().close_requested())
            && self.coord.settings.minimize_to_tray_on_close
            && !self.really_quit
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_window(ctx);
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                self.show_window(ctx);
            }
        }

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if self.menu_open_id.as_ref() == Some(&ev.id) {
                self.show_window(ctx);
            } else if self.menu_toggle_id.as_ref() == Some(&ev.id) {
                if let Err(err) = self.coord.toggle_manual_recording() {
                    self.coord.banner_message = Some(format!("Manual record error: {}", err));
                }
            } else if self.menu_quit_id.as_ref() == Some(&ev.id) {
                self.really_quit = true;
                self.single_instance.release();
                self.coord.shutdown();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        match self.coord.tick() {
            UiCommand::HideForInGameStealth => self.hide_window(ctx),
            UiCommand::ShowWindow => self.show_window(ctx),
            UiCommand::None => {}
        }

        self.update_tray_status();

        let idle_ms = if self.pending_initial_hide > 0
            || self.coord.screen_countdown_until.is_some()
        {
            50
        } else if self.window_hidden {
            1500
        } else if self.coord.is_recording()
            || matches!(
                self.coord.update_state,
                UpdateState::Checking | UpdateState::Downloading
            )
        {
            250
        } else {
            750
        };
        ctx.request_repaint_after(Duration::from_millis(idle_ms));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.window_hidden {
            return;
        }

        self.thumbnails.poll(ui.ctx());
        render_main_layout(
            ui,
            &mut self.coord,
            &mut self.player,
            &mut self.thumbnails,
            &mut self.active_tab,
            &mut self.filter,
            &mut self.search,
            &mut self.selected,
            &mut self.timeline,
            &mut self.settings_ui,
        );
        if self.show_whats_new
            && !matches!(
                self.coord.update_state,
                UpdateState::Checking | UpdateState::Available(_) | UpdateState::Downloading
            )
        {
            if !self.coord.settings.onboarding_completed {
                draw_quick_setup_modal(ui, &mut self.coord, &mut self.show_whats_new);
            } else {
                draw_whats_new_modal(ui, &mut self.coord, &mut self.show_whats_new);
            }
        } else if !self.coord.settings.onboarding_completed
            && !matches!(
                self.coord.update_state,
                UpdateState::Checking | UpdateState::Available(_) | UpdateState::Downloading
            )
        {
            draw_quick_setup_modal(ui, &mut self.coord, &mut self.show_whats_new);
        }

        if self.active_tab != AppTab::Settings && self.settings_ui.mic_tester.is_running() {
            self.settings_ui.mic_tester.stop();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.single_instance.release();
        self.player.unload();
        self.timeline.clear_textures();
        self.coord.shutdown();
    }
}

#[allow(clippy::too_many_arguments)]
fn render_main_layout(
    ui: &mut egui::Ui,
    coord: &mut Coordinator,
    player: &mut VideoPlayerView,
    thumbs: &mut ThumbnailCache,
    active_tab: &mut AppTab,
    filter: &mut LibraryFilter,
    search: &mut String,
    selected: &mut Option<SelectedMedia>,
    timeline: &mut TimelineState,
    settings_ui: &mut SettingsUiState,
) {
    if matches!(
        coord.update_state,
        UpdateState::Checking | UpdateState::Available(_) | UpdateState::Downloading
    ) {
        draw_startup_updater_splash(ui, coord);
        return;
    }

    if !coord.settings.valorant_tracker_enabled && *active_tab == AppTab::Tracker {
        *active_tab = AppTab::Library;
    }

    egui::Panel::top("top_bar")
        .frame(egui::Frame::NONE.fill(BG_SIDEBAR))
        .show(ui, |ui| {
            draw_top_bar(ui, coord, active_tab);
        });

    match *active_tab {
        AppTab::Library => {
            if !timeline.sidebar_collapsed {
                egui::Panel::left("library_sidebar")
                    .exact_size(308.0)
                    .resizable(false)
                    .frame(
                        egui::Frame::NONE
                            .fill(BG_SIDEBAR)
                            .stroke(Stroke::new(1.0, HAIRLINE))
                            .inner_margin(12.0),
                    )
                    .show(ui, |ui| {
                        let mut changed = false;
                        draw_library_panel(ui, coord, player, thumbs, filter, search, selected, &mut changed);
                        if changed {
                            player.unload();
                        }
                    });
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG_PAGE).inner_margin(16.0))
                .show(ui, |ui| {
                    draw_player_and_timeline(
                        ui,
                        coord,
                        player,
                        thumbs,
                        selected,
                        filter,
                        timeline,
                        active_tab,
                    );
                });
        }
        AppTab::Tracker => {
            draw_tracker_panel(ui, coord);
        }
        AppTab::Settings => {
            draw_settings_panel(ui, coord, settings_ui);
        }
    }
}

fn draw_modal_backdrop(ctx: &egui::Context, id_salt: &str, t: f32) {
    let screen = ctx.content_rect();
    let alpha = (155.0 * t.clamp(0.0, 1.0)).round() as u8;
    egui::Area::new(egui::Id::unique(id_salt))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(alpha));
        });
}

fn modal_choice_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_prefix: &str,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let count = options.len().max(1) as f32;
    let gap = 8.0;
    let total_w = ui.available_width();
    let item_w = ((total_w - gap * (count - 1.0)) / count).max(60.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (idx, (val, label)) in options.iter().enumerate() {
            let selected = *current == *val;
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(item_w, 32.0), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() && !selected {
                *current = *val;
                changed = true;
            }
            let sel_t = ui.ctx().animate_bool_with_time(
                egui::Id::unique((id_prefix, idx, "sel")),
                selected,
                0.14,
            );
            let hov_t = ui.ctx().animate_bool_with_time(
                egui::Id::unique((id_prefix, idx, "hov")),
                resp.hovered(),
                0.12,
            );
            let idle_bg = lerp_color(BG_SIDEBAR, BG_HOVER, hov_t);
            let bg = lerp_color(idle_bg, ACCENT_CRIMSON_SOFT, sel_t);
            let border = lerp_color(
                lerp_color(HAIRLINE, HAIRLINE_STRONG, hov_t),
                ACCENT_CRIMSON_BORDER,
                sel_t,
            );
            let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, sel_t.max(hov_t * 0.6));
            let press_y = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
            let draw_rect = rect.translate(egui::vec2(0.0, press_y));
            let p = ui.painter();
            p.rect_filled(draw_rect, egui::CornerRadius::same(RADIUS_CONTROL), bg);
            p.rect_stroke(
                draw_rect,
                egui::CornerRadius::same(RADIUS_CONTROL),
                Stroke::new(1.0, border),
                egui::StrokeKind::Inside,
            );
            let galley = p.layout_no_wrap((*label).to_string(), font_semibold(12.5), fg);
            p.galley(
                egui::Pos2::new(
                    draw_rect.center().x - galley.size().x * 0.5,
                    draw_rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                fg,
            );
        }
    });
    changed
}

fn draw_modal_divider(ui: &mut egui::Ui) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().line_segment(
        [
            egui::Pos2::new(rect.left(), rect.center().y),
            egui::Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0, HAIRLINE),
    );
}

fn draw_quick_setup_modal(ui: &mut egui::Ui, coord: &mut Coordinator, show_whats_new: &mut bool) {
    let enter_t = ui.ctx().animate_bool_with_time(
        egui::Id::unique("quick_setup_enter_anim"),
        true,
        0.16,
    );
    draw_modal_backdrop(ui.ctx(), "quick_setup_backdrop", enter_t);
    let mut finish = false;
    let rise_y = (1.0 - enter_t) * 8.0;
    egui::Window::new("Quick Setup")
        .id(egui::Id::unique("quick_setup_modal"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, rise_y))
        .fixed_size(egui::vec2(520.0, 0.0))
        .frame(
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                .inner_margin(24.0),
        )
        .show(ui.ctx(), |ui| {
            ui.set_width(472.0);
            ui.horizontal(|ui| {
                let (dot_r, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 22.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_r.center(), 4.0, ACCENT_CRIMSON);
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Quick Setup")
                        .font(font_semibold(18.0))
                        .color(TEXT_PRIMARY),
                );
            });
            ui.add_space(4.0);
            let lang = coord.settings.language;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(crate::i18n::tr(
                        lang,
                        "Choose your default recording profile. Everything can be customized per game later in Settings.",
                        "Chọn cấu hình quay mặc định. Mọi thứ đều có thể tùy chỉnh riêng cho từng game trong Cài đặt.",
                    ))
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                )
                .wrap(),
            );
            ui.add_space(16.0);
            draw_modal_divider(ui);
            ui.add_space(14.0);

            ui.label(
                egui::RichText::new(crate::i18n::tr(lang, "Language", "Ngôn ngữ"))
                    .font(font_semibold(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            modal_choice_row(
                ui,
                "qs_lang",
                &mut coord.settings.language,
                &[
                    (app_config::AppLanguage::En, "English"),
                    (app_config::AppLanguage::Vi, "Tiếng Việt"),
                ],
            );
            let lang = coord.settings.language;

            ui.add_space(14.0);
            ui.label(
                egui::RichText::new(crate::i18n::tr(lang, "Capture Mode", "Chế độ quay"))
                    .font(font_semibold(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            modal_choice_row(
                ui,
                "qs_cap_mode",
                &mut coord.settings.capture_mode,
                &[
                    (
                        app_config::CaptureMode::FullMatch,
                        crate::i18n::tr(lang, "Full Match", "Cả trận"),
                    ),
                    (app_config::CaptureMode::HighlightsOnly, "Highlights"),
                    (app_config::CaptureMode::InstantReplay, "Instant Replay"),
                    (
                        app_config::CaptureMode::Manual,
                        crate::i18n::tr(lang, "Manual", "Thủ công"),
                    ),
                ],
            );

            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(crate::i18n::tr(lang, "Resolution", "Độ phân giải"))
                    .font(font_semibold(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            modal_choice_row(
                ui,
                "qs_res",
                &mut coord.settings.video.resolution,
                &[
                    (
                        app_config::ResolutionOption::Native,
                        crate::i18n::tr(lang, "Native", "Gốc"),
                    ),
                    (app_config::ResolutionOption::P1440, "1440p"),
                    (app_config::ResolutionOption::P1080, "1080p"),
                    (app_config::ResolutionOption::P720, "720p"),
                ],
            );

            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(crate::i18n::tr(lang, "Frame Rate", "Tốc độ khung hình"))
                    .font(font_semibold(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            modal_choice_row(
                ui,
                "qs_fps",
                &mut coord.settings.video.fps,
                &[(120u32, "120 FPS"), (60, "60 FPS"), (30, "30 FPS")],
            );

            ui.add_space(16.0);
            ui.label(
                egui::RichText::new(crate::i18n::tr(lang, "Audio Capture", "Thu âm thanh"))
                    .font(font_semibold(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(8.0);
            if modal_choice_row(
                ui,
                "qs_audio",
                &mut coord.settings.audio.capture_mode,
                &[
                    (
                        app_config::AudioCaptureMode::GameOnly,
                        crate::i18n::tr(lang, "Game Only", "Chỉ Game"),
                    ),
                    (app_config::AudioCaptureMode::GameAndDiscord, "Game + Discord"),
                    (
                        app_config::AudioCaptureMode::AllDesktop,
                        crate::i18n::tr(lang, "All Desktop", "Toàn máy"),
                    ),
                ],
            ) {
                coord.settings.audio.capture_game_audio_only =
                    coord.settings.audio.capture_mode != app_config::AudioCaptureMode::AllDesktop;
            }

            ui.add_space(16.0);
            egui::Frame::NONE
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0, HAIRLINE))
                .corner_radius(egui::CornerRadius::same(RADIUS_CONTROL))
                .inner_margin(egui::Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::setting_toggle_row(
                        ui,
                        crate::i18n::tr(lang, "Record Microphone", "Ghi âm Micro"),
                        crate::i18n::tr(
                            lang,
                            "Capture your voice on a separate audio track",
                            "Ghi giọng nói của bạn vào một kênh âm thanh riêng biệt",
                        ),
                        &mut coord.settings.audio.record_microphone,
                    );
                    ui.add_space(10.0);
                    draw_modal_divider(ui);
                    ui.add_space(10.0);
                    widgets::setting_toggle_row(
                        ui,
                        crate::i18n::tr(
                            lang,
                            "Auto-Record Installed Games",
                            "Tự động quay các game đã cài",
                        ),
                        crate::i18n::tr(
                            lang,
                            "Automatically start recording when a supported match begins",
                            "Tự động bắt đầu quay khi vào trận đấu của game được hỗ trợ",
                        ),
                        &mut coord.settings.auto_record_enabled,
                    );
                });

            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(
                        ui,
                        None,
                        crate::i18n::tr(lang, "Finish & Start", "Hoàn tất & Bắt đầu"),
                    )
                    .clicked()
                    {
                        finish = true;
                    }
                    ui.add_space(8.0);
                    if secondary_button(ui, None, crate::i18n::tr(lang, "Skip", "Bỏ qua")).clicked()
                    {
                        finish = true;
                    }
                });
            });
        });

    if finish {
        coord.settings.onboarding_completed = true;
        coord.settings.last_seen_version = APP_VERSION.to_string();
        *show_whats_new = false;
        let _ = coord.settings.save();
    }
}

fn draw_whats_new_modal(ui: &mut egui::Ui, coord: &mut Coordinator, show_whats_new: &mut bool) {
    let enter_t = ui.ctx().animate_bool_with_time(
        egui::Id::unique("whats_new_enter_anim"),
        true,
        0.16,
    );
    draw_modal_backdrop(ui.ctx(), "whats_new_backdrop", enter_t);
    let mut close_clicked = false;
    let rise_y = (1.0 - enter_t) * 8.0;
    egui::Window::new(format!("What's New in v{}", APP_VERSION))
        .id(egui::Id::unique("whats_new_modal"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, rise_y))
        .fixed_size(egui::vec2(480.0, 0.0))
        .frame(
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0, HAIRLINE_STRONG))
                .corner_radius(egui::CornerRadius::same(RADIUS_CARD))
                .inner_margin(24.0),
        )
        .show(ui.ctx(), |ui| {
            ui.set_width(432.0);
            ui.horizontal(|ui| {
                let (dot_r, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 22.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_r.center(), 4.0, ACCENT_CRIMSON);
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("What's New in v{}", APP_VERSION))
                        .font(font_semibold(17.0))
                        .color(TEXT_PRIMARY),
                );
            });
            ui.add_space(12.0);
            draw_modal_divider(ui);
            ui.add_space(14.0);

            let lang = coord.settings.language;
            for (title, detail) in [
                (
                    crate::i18n::tr(
                        lang,
                        "Vietnamese Language Support (Tiếng Việt)",
                        "Hỗ trợ Tiếng Việt toàn ứng dụng",
                    ),
                    crate::i18n::tr(
                        lang,
                        "Switch seamlessly between English and Tiếng Việt in Settings -> Auto Capture or Quick Setup.",
                        "Chuyển đổi nhanh giữa Tiếng Việt và English trong Cài đặt hoặc Thiết lập nhanh.",
                    ),
                ),
                (
                    crate::i18n::tr(
                        lang,
                        "Native Folder Picker & Clean Game Profiles",
                        "Chọn thư mục lưu trực tiếp & Game Profiles gọn sạch",
                    ),
                    crate::i18n::tr(
                        lang,
                        "Pick your recordings folder directly with Select Folder, and see only installed & custom games without clutter.",
                        "Bấm Chọn thư mục ngay trong mục Lưu trữ và chỉ hiển thị danh sách game đã cài trên máy.",
                    ),
                ),
                (
                    crate::i18n::tr(
                        lang,
                        "Unslop Layout Polish",
                        "Tinh chỉnh bố cục giao diện sạch đẹp",
                    ),
                    crate::i18n::tr(
                        lang,
                        "Fixed Match card Reel badge overlap, Match header truncation, APM Peak badge visibility, Round strip fade, and slim volume slider.",
                        "Sửa chồng chữ thẻ Match, cắt gọn tiêu đề trận, nhãn APM luôn rõ trên thanh trim, fade mép phải hàng Round và thanh âm lượng mới.",
                    ),
                ),
            ] {
                egui::Frame::NONE
                    .fill(BG_RAISED)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(egui::CornerRadius::same(RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(title)
                                .font(font_semibold(13.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(detail)
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                    });
                ui.add_space(8.0);
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(
                        ui,
                        None,
                        crate::i18n::tr(lang, "Got it", "Đã hiểu"),
                    )
                    .clicked()
                    {
                        close_clicked = true;
                    }
                });
            });
        });

    if close_clicked || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *show_whats_new = false;
        coord.settings.last_seen_version = APP_VERSION.to_string();
        let _ = coord.settings.save();
    }
}

fn draw_startup_updater_splash(ui: &mut egui::Ui, coord: &Coordinator) {
    let status_text = if coord.pending_update.is_some() {
        "Installing update & restarting…".to_string()
    } else {
        match &coord.update_state {
            UpdateState::Checking => "Checking for updates…".to_string(),
            UpdateState::Available(m) => format!("Starting download v{}…", m.version),
            UpdateState::Downloading => "Downloading & installing update…".to_string(),
            _ => "Starting Upscale…".to_string(),
        }
    };

    ui.ctx().request_repaint_after(Duration::from_millis(45));
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(BG_PAGE))
        .show(ui, |ui| {
            let avail = ui.available_rect_before_wrap();
            let card_size = egui::vec2(320.0, 190.0);
            let card_rect = egui::Rect::from_center_size(avail.center(), card_size);
            ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect), |ui| {
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0, HAIRLINE))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(28.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("UPSCALE")
                                    .font(font_semibold(22.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(18.0);
                            ui.add(egui::Spinner::new().size(30.0).color(ACCENT_CRIMSON));
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new(status_text)
                                    .size(13.5)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(format!("v{}", APP_VERSION))
                                    .monospace()
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
            });
        });
}

fn build_system_tray(
    idle_icon: Icon,
) -> (
    Option<TrayIcon>,
    Option<MenuItem>,
    Option<tray_icon::menu::MenuId>,
    Option<tray_icon::menu::MenuId>,
    Option<tray_icon::menu::MenuId>,
) {
    let menu = Menu::new();
    let item_status = MenuItem::new("Idle · Ready", false, None);
    let item_open = MenuItem::new("Open Upscale", true, None);
    let item_toggle = MenuItem::new("Start / Stop Recording (F10)", true, None);
    let item_quit = MenuItem::new("Quit Upscale", true, None);

    let open_id = item_open.id().clone();
    let toggle_id = item_toggle.id().clone();
    let quit_id = item_quit.id().clone();

    let _ = menu.append(&item_status);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_open);
    let _ = menu.append(&item_toggle);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Upscale")
        .with_icon(idle_icon)
        .build()
        .ok();

    (
        tray,
        Some(item_status),
        Some(open_id),
        Some(toggle_id),
        Some(quit_id),
    )
}

fn create_tray_icon_rgba(recording: bool) -> Icon {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            let dx = x as i32 - 16;
            let dy = y as i32 - 16;
            let r2 = dx * dx + dy * dy;
            if recording {
                if r2 <= 100 {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 60;
                    rgba[idx + 2] = 75;
                    rgba[idx + 3] = 255;
                } else if (144..=210).contains(&r2) {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 70;
                    rgba[idx + 2] = 85;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 12;
                    rgba[idx + 1] = 14;
                    rgba[idx + 2] = 18;
                    rgba[idx + 3] = 255;
                }
            } else {
                let is_ring = (64..=144).contains(&r2);
                let is_cross = (dx.abs() <= 1 && dy.abs() <= 12 && dy.abs() >= 4)
                    || (dy.abs() <= 1 && dx.abs() <= 12 && dx.abs() >= 4);
                if is_ring || is_cross {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 70;
                    rgba[idx + 2] = 85;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 8;
                    rgba[idx + 1] = 9;
                    rgba[idx + 2] = 12;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }
    Icon::from_rgba(rgba, size, size).expect("valid tray rgba icon")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings_ui::SettingsTab;
    use app_config::{HighlightEventRecord, HighlightKind, MatchRecord};

    fn run_frame(
        ctx: &egui::Context,
        coord: &mut Coordinator,
        player: &mut VideoPlayerView,
        active_tab: &mut AppTab,
        filter: &mut LibraryFilter,
        search: &mut String,
        selected: &mut Option<SelectedMedia>,
        timeline: &mut TimelineState,
        settings_ui: &mut SettingsUiState,
    ) -> usize {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 760.0),
        ));
        let mut thumbs = ThumbnailCache::new();
        let mut out = ctx.run_ui(raw, |ui| {
            render_main_layout(
                ui,
                coord,
                player,
                &mut thumbs,
                active_tab,
                filter,
                search,
                selected,
                timeline,
                settings_ui,
            );
        });
        out.textures_delta.clear();
        out.shapes.len()
    }

    #[test]
    fn headless_render_all_views_and_tabs() {
        let ctx = egui::Context::default();
        install_theme(&ctx);

        let mut coord = Coordinator::test_stub();
        let mut player = VideoPlayerView::new();
        let mut active_tab = AppTab::Library;
        let mut filter = LibraryFilter::Matches;
        let mut search = String::new();
        let mut selected: Option<SelectedMedia> = None;
        let mut timeline = TimelineState::default();
        let mut settings_ui = SettingsUiState::default();

        let slate_shapes = run_frame(
            &ctx,
            &mut coord,
            &mut player,
            &mut active_tab,
            &mut filter,
            &mut search,
            &mut selected,
            &mut timeline,
            &mut settings_ui,
        );
        assert!(slate_shapes > 15);
        assert!(timeline.hero_texture.is_some());

        let match_id = coord
            .db
            .insert_match(&MatchRecord {
                id: 0,
                match_id: "test-match-1".into(),
                game_id: "valorant".into(),
                game_name: "Valorant".into(),
                map_name: "Ascent".into(),
                game_mode: "Competitive".into(),
                agent_name: "Jett".into(),
                score_display: "13 - 9".into(),
                won: Some(true),
                kills: 21,
                deaths: 12,
                assists: 5,
                video_path: "nonexistent_preview.mkv".into(),
                started_at_ms: 1_700_000_000_000,
                duration_ms: 1_920_000,
                file_size_bytes: 1_200_000_000,
                starred: true,
                is_manual: false,
            })
            .unwrap();

        let events = vec![
            HighlightEventRecord {
                id: 0,
                match_db_id: match_id,
                kind: HighlightKind::RoundStart,
                round_num: 1,
                video_offset_ms: 10_000,
                title: "Round 1".into(),
                detail: String::new(),
            },
            HighlightEventRecord {
                id: 0,
                match_db_id: match_id,
                kind: HighlightKind::Ace,
                round_num: 4,
                video_offset_ms: 240_000,
                title: "ACE · R4".into(),
                detail: "Eliminated 5 enemies with Vandal".into(),
            },
            HighlightEventRecord {
                id: 0,
                match_db_id: match_id,
                kind: HighlightKind::Clutch,
                round_num: 9,
                video_offset_ms: 680_000,
                title: "Clutch 1v3 · R9".into(),
                detail: "Won 1v3 clutch in Round 9".into(),
            },
            HighlightEventRecord {
                id: 0,
                match_db_id: match_id,
                kind: HighlightKind::Death,
                round_num: 10,
                video_offset_ms: 750_000,
                title: "Death · R10".into(),
                detail: "Eliminated by Operator".into(),
            },
            HighlightEventRecord {
                id: 0,
                match_db_id: match_id,
                kind: HighlightKind::Bookmark,
                round_num: 12,
                video_offset_ms: 900_000,
                title: "Bookmark".into(),
                detail: "Manual bookmark".into(),
            },
        ];
        coord.db.replace_highlights(match_id, &events).unwrap();
        coord.refresh_library();
        selected = Some(SelectedMedia::Match(match_id));

        let match_shapes = run_frame(
            &ctx,
            &mut coord,
            &mut player,
            &mut active_tab,
            &mut filter,
            &mut search,
            &mut selected,
            &mut timeline,
            &mut settings_ui,
        );
        assert!(match_shapes > 25);

        active_tab = AppTab::Settings;
        for tab in [
            SettingsTab::AutoCapture,
            SettingsTab::VideoQuality,
            SettingsTab::Audio,
            SettingsTab::StorageAndKeys,
        ] {
            settings_ui.tab = tab;
            if tab == SettingsTab::VideoQuality {
                settings_ui.show_advanced_encoder = true;
            }
            let s_shapes = run_frame(
                &ctx,
                &mut coord,
                &mut player,
                &mut active_tab,
                &mut filter,
                &mut search,
                &mut selected,
                &mut timeline,
                &mut settings_ui,
            );
            assert!(s_shapes > 20);
        }

        timeline.clear_textures();
        assert!(timeline.hero_texture.is_none());
    }
}
