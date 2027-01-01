use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_HOVER, BG_HOVER, BG_RAISED, BG_SIDEBAR, HAIRLINE,
    HAIRLINE_STRONG, RADIUS_CONTROL, RADIUS_TAG, TEXT_PRIMARY, TEXT_SECONDARY, font_semibold,
};
use crate::ui::icons::{Icon, paint_icon};
use egui::{
    Color32, CornerRadius, CursorIcon, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, vec2,
};

pub fn keycap(ui: &mut Ui, label: &str) {
    let font = egui::FontId::monospace(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, TEXT_SECONDARY);
    let width = (galley.size().x + 14.0).max(26.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_TAG), BG_SIDEBAR);
    let face = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() - 2.0));
    p.rect_filled(face, CornerRadius::same(RADIUS_TAG), BG_RAISED);
    p.rect_stroke(
        face,
        CornerRadius::same(RADIUS_TAG),
        Stroke::new(1.0, HAIRLINE_STRONG),
        egui::StrokeKind::Inside,
    );
    p.galley(
        Pos2::new(
            face.center().x - galley.size().x * 0.5,
            face.center().y - galley.size().y * 0.5,
        ),
        galley,
        TEXT_SECONDARY,
    );
}

pub fn status_pill(
    ui: &mut Ui,
    dot_color: Option<Color32>,
    bg: Color32,
    text_color: Color32,
    text: &str,
) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_semibold(11.5), text_color);
    let dot_w = if dot_color.is_some() { 13.0 } else { 0.0 };
    let width = galley.size().x + dot_w + 18.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_TAG), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(RADIUS_TAG),
        Stroke::new(1.0, HAIRLINE),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 9.0;
    if let Some(c) = dot_color {
        p.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.2, c);
        x += 13.0;
    }
    p.galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

pub fn toggle_switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.12);
    let off_bg = lerp_color(BG_RAISED, BG_HOVER, hover_t);
    let on_bg = lerp_color(ACCENT_CRIMSON, ACCENT_CRIMSON_HOVER, hover_t);
    let bg = lerp_color(off_bg, on_bg, t);
    let border = lerp_color(HAIRLINE_STRONG, ACCENT_CRIMSON, t);
    let p = ui.painter();
    p.rect_filled(rect, 11.0, bg);
    p.rect_stroke(rect, 11.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);

    let knob_x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    let knob_color = lerp_color(TEXT_SECONDARY, Color32::WHITE, t);
    let radius = if resp.is_pointer_button_down_on() { 6.5 } else { 7.0 };
    p.circle_filled(Pos2::new(knob_x, rect.center().y), radius, knob_color);
    resp
}

pub fn primary_button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    action_button(
        ui,
        icon,
        label,
        ACCENT_CRIMSON,
        ACCENT_CRIMSON_HOVER,
        Color32::WHITE,
        Stroke::NONE,
        true,
    )
}

pub fn secondary_button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    action_button(
        ui,
        icon,
        label,
        BG_RAISED,
        BG_HOVER,
        TEXT_PRIMARY,
        Stroke::new(1.0, HAIRLINE_STRONG),
        false,
    )
}

pub fn danger_stop_button(ui: &mut Ui, label: &str) -> Response {
    action_button(
        ui,
        Some(Icon::StopSquare),
        label,
        ACCENT_CRIMSON,
        ACCENT_CRIMSON_HOVER,
        Color32::WHITE,
        Stroke::NONE,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn action_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    bg_idle: Color32,
    bg_hover: Color32,
    fg: Color32,
    stroke: Stroke,
    top_highlight: bool,
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_semibold(13.5), fg);
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let width = galley.size().x + icon_w + 28.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("btn_hov"), resp.hovered(), 0.12);
    let press_y = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    let draw_rect = rect.translate(vec2(0.0, press_y));
    let bg = lerp_color(bg_idle, bg_hover, hover_t);
    let p = ui.painter();
    p.rect_filled(draw_rect, CornerRadius::same(RADIUS_CONTROL), bg);
    if top_highlight {
        p.line_segment(
            [
                Pos2::new(draw_rect.left() + 8.0, draw_rect.top() + 1.0),
                Pos2::new(draw_rect.right() - 8.0, draw_rect.top() + 1.0),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 48)),
        );
    }
    if stroke.width > 0.0 {
        p.rect_stroke(
            draw_rect,
            CornerRadius::same(RADIUS_CONTROL),
            stroke,
            egui::StrokeKind::Inside,
        );
    }

    let mut x = draw_rect.left() + 14.0;
    if let Some(ic) = icon {
        let icon_rect =
            Rect::from_center_size(Pos2::new(x + 8.0, draw_rect.center().y), vec2(15.0, 15.0));
        paint_icon(p, icon_rect, ic, fg);
        x += 22.0;
    }
    p.galley(
        Pos2::new(x, draw_rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp
}

pub fn icon_square_button(ui: &mut Ui, icon: Icon, tint: Color32, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("ic_hov"), resp.hovered(), 0.12);
    let press_y = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    let draw_rect = rect.translate(vec2(0.0, press_y));
    let bg = lerp_color(BG_RAISED, BG_HOVER, hover_t);
    let stroke = lerp_color(HAIRLINE, HAIRLINE_STRONG, hover_t);
    let p = ui.painter();
    p.rect_filled(draw_rect, CornerRadius::same(RADIUS_CONTROL), bg);
    p.rect_stroke(
        draw_rect,
        CornerRadius::same(RADIUS_CONTROL),
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(draw_rect.center(), vec2(16.0, 16.0));
    paint_icon(p, icon_rect, icon, tint);
    resp.on_hover_text(tooltip)
}

pub fn setting_toggle_row(ui: &mut Ui, title: &str, subtitle: &str, value: &mut bool) -> bool {
    let mut changed = false;
    let total_w = ui.available_width();
    let left_w = (total_w - 64.0).max(140.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.set_max_width(left_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(font_semibold(14.0))
                            .color(TEXT_PRIMARY),
                    )
                    .wrap(),
                );
                if !subtitle.is_empty() {
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(RichText::new(subtitle).size(12.5).color(TEXT_SECONDARY))
                            .wrap(),
                    );
                }
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, value).changed() {
                changed = true;
            }
        });
    });
    changed
}

pub fn setting_row(ui: &mut Ui, title: &str, subtitle: &str, control: impl FnOnce(&mut Ui)) {
    setting_row_reserved(ui, title, subtitle, 300.0, control);
}

pub fn setting_row_reserved(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    reserve_right_px: f32,
    control: impl FnOnce(&mut Ui),
) {
    let total_w = ui.available_width();
    let left_w = (total_w - reserve_right_px - 16.0).max(140.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.set_max_width(left_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(font_semibold(14.0))
                            .color(TEXT_PRIMARY),
                    )
                    .wrap(),
                );
                if !subtitle.is_empty() {
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(RichText::new(subtitle).size(12.5).color(TEXT_SECONDARY))
                            .wrap(),
                    );
                }
            },
        );
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

