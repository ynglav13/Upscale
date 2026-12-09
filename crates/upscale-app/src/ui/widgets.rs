use crate::theme::{
    ACCENT_CRIMSON, ACCENT_CRIMSON_HOVER, BG_HOVER, BG_RAISED, BG_SIDEBAR, HAIRLINE,
    HAIRLINE_STRONG, RADIUS_CONTROL, RADIUS_TAG, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    font_semibold,
};
use crate::ui::icons::{Icon, paint_icon};
use egui::{Color32, CornerRadius, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, vec2};

pub fn keycap(ui: &mut Ui, label: &str) {
    let font = egui::FontId::monospace(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, TEXT_SECONDARY);
    let width = (galley.size().x + 12.0).max(22.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());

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
    let font = egui::FontId::monospace(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, text_color);
    let dot_w = if dot_color.is_some() { 12.0 } else { 0.0 };
    let width = galley.size().x + dot_w + 14.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_TAG), bg);
    let mut x = rect.left() + 7.0;
    if let Some(c) = dot_color {
        p.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.0, c);
        x += 12.0;
    }
    p.galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        text_color,
    );
}

pub fn toggle_switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
    let bg = if *on {
        if resp.hovered() {
            ACCENT_CRIMSON_HOVER
        } else {
            ACCENT_CRIMSON
        }
    } else if resp.hovered() {
        BG_HOVER
    } else {
        BG_RAISED
    };
    let border = if *on { ACCENT_CRIMSON } else { HAIRLINE_STRONG };
    let p = ui.painter();
    p.rect_filled(rect, 10.0, bg);
    p.rect_stroke(rect, 10.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);

    let knob_x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    let knob_color = if *on { Color32::WHITE } else { TEXT_MUTED };
    p.circle_filled(Pos2::new(knob_x, rect.center().y), 6.5, knob_color);
    resp
}

pub fn primary_button(ui: &mut Ui, icon: Option<Icon>, label: &str) -> Response {
    let resp = action_button(
        ui,
        icon,
        label,
        ACCENT_CRIMSON,
        ACCENT_CRIMSON_HOVER,
        Color32::WHITE,
        Stroke::NONE,
        true,
    );
    resp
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
        .layout_no_wrap(label.to_string(), font_semibold(13.0), fg);
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let width = galley.size().x + icon_w + 24.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());

    let bg = if resp.hovered() { bg_hover } else { bg_idle };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(RADIUS_CONTROL), bg);
    if top_highlight {
        p.line_segment(
            [
                Pos2::new(rect.left() + 6.0, rect.top() + 1.0),
                Pos2::new(rect.right() - 6.0, rect.top() + 1.0),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
        );
    }
    if stroke.width > 0.0 {
        p.rect_stroke(
            rect,
            CornerRadius::same(RADIUS_CONTROL),
            stroke,
            egui::StrokeKind::Inside,
        );
    }

    let mut x = rect.left() + 12.0;
    if let Some(ic) = icon {
        let icon_rect = Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), vec2(15.0, 15.0));
        paint_icon(p, icon_rect, ic, fg);
        x += 22.0;
    }
    p.galley(
        Pos2::new(x, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp
}

pub fn icon_square_button(ui: &mut Ui, icon: Icon, tint: Color32, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let bg = if resp.hovered() { BG_HOVER } else { BG_RAISED };
    let stroke = if resp.hovered() {
        HAIRLINE_STRONG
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
    let icon_rect = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    paint_icon(p, icon_rect, icon, tint);
    resp.on_hover_text(tooltip)
}

pub fn setting_toggle_row(ui: &mut Ui, title: &str, subtitle: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 56.0).max(160.0));
            ui.label(RichText::new(title).size(14.0).color(TEXT_PRIMARY));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(12.0).color(TEXT_SECONDARY));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, value).changed() {
                changed = true;
            }
        });
    });
    changed
}

pub fn setting_row(ui: &mut Ui, title: &str, subtitle: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 260.0).max(160.0));
            ui.label(RichText::new(title).size(14.0).color(TEXT_PRIMARY));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(12.0).color(TEXT_SECONDARY));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}
