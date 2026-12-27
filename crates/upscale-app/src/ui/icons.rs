use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Search,
    Play,
    Pause,
    VolumeOn,
    VolumeOff,
    StarOutline,
    StarFilled,
    Folder,
    Trash,
    Scissors,
    Crosshair,
    Monitor,
    Mic,
    HardDrive,
    ChevronDown,
    ChevronRight,
    Refresh,
    #[allow(dead_code)]
    Download,
    RecordDot,
    StopSquare,
    VerticalFrame,
    MultiBolt,
    Shield,
    DeathX,
    BookmarkPin,
    Crown,
    Library,
    Radar,
    Sliders,
    Copy,
    Share,
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let stroke = Stroke::new(1.5, color);

    match icon {
        Icon::Search => {
            let center = pos(c, -s * 0.15, -s * 0.15);
            painter.circle_stroke(center, s * 0.52, stroke);
            painter.line_segment(
                [pos(c, s * 0.22, s * 0.22), pos(c, s * 0.72, s * 0.72)],
                stroke,
            );
        }
        Icon::Play => {
            let pts = vec![
                pos(c, -s * 0.42, -s * 0.56),
                pos(c, s * 0.58, 0.0),
                pos(c, -s * 0.42, s * 0.56),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            let w = s * 0.28;
            let h = s * 1.1;
            painter.rect_filled(
                Rect::from_center_size(pos(c, -s * 0.34, 0.0), vec2(w, h)),
                1.5,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pos(c, s * 0.34, 0.0), vec2(w, h)),
                1.5,
                color,
            );
        }
        Icon::VolumeOn => {
            let cone = vec![
                pos(c, -s * 0.65, -s * 0.26),
                pos(c, -s * 0.28, -s * 0.26),
                pos(c, s * 0.12, -s * 0.6),
                pos(c, s * 0.12, s * 0.6),
                pos(c, -s * 0.28, s * 0.26),
                pos(c, -s * 0.65, s * 0.26),
            ];
            painter.add(egui::Shape::closed_line(cone, stroke));
            painter.line_segment([pos(c, s * 0.42, -s * 0.32), pos(c, s * 0.42, s * 0.32)], stroke);
            painter.line_segment([pos(c, s * 0.72, -s * 0.52), pos(c, s * 0.72, s * 0.52)], stroke);
        }
        Icon::VolumeOff => {
            let cone = vec![
                pos(c, -s * 0.65, -s * 0.26),
                pos(c, -s * 0.28, -s * 0.26),
                pos(c, s * 0.08, -s * 0.58),
                pos(c, s * 0.08, s * 0.58),
                pos(c, -s * 0.28, s * 0.26),
                pos(c, -s * 0.65, s * 0.26),
            ];
            painter.add(egui::Shape::closed_line(cone, stroke));
            painter.line_segment([pos(c, s * 0.34, -s * 0.3), pos(c, s * 0.78, s * 0.3)], stroke);
            painter.line_segment([pos(c, s * 0.78, -s * 0.3), pos(c, s * 0.34, s * 0.3)], stroke);
        }
        Icon::StarOutline | Icon::StarFilled => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let r = if i % 2 == 0 { s * 0.82 } else { s * 0.36 };
                pts.push(Pos2::new(c.x + r * angle.cos(), c.y + r * angle.sin()));
            }
            if icon == Icon::StarFilled {
                painter.add(egui::Shape::closed_line(pts.clone(), Stroke::new(1.5, color)));
                for i in 0..5 {
                    let tri = vec![c, pts[i * 2], pts[(i * 2 + 1) % 10]];
                    painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
                    let tri2 = vec![c, pts[(i * 2 + 1) % 10], pts[(i * 2 + 2) % 10]];
                    painter.add(egui::Shape::convex_polygon(tri2, color, Stroke::NONE));
                }
            } else {
                painter.add(egui::Shape::closed_line(pts, stroke));
            }
        }
        Icon::Folder => {
            let pts = vec![
                pos(c, -s * 0.75, -s * 0.55),
                pos(c, -s * 0.15, -s * 0.55),
                pos(c, s * 0.05, -s * 0.35),
                pos(c, s * 0.75, -s * 0.35),
                pos(c, s * 0.75, s * 0.58),
                pos(c, -s * 0.75, s * 0.58),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Trash => {
            painter.line_segment([pos(c, -s * 0.65, -s * 0.45), pos(c, s * 0.65, -s * 0.45)], stroke);
            painter.line_segment([pos(c, -s * 0.22, -s * 0.72), pos(c, s * 0.22, -s * 0.72)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(pos(c, -s * 0.48, -s * 0.45), pos(c, s * 0.48, s * 0.68)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos(c, -s * 0.16, -s * 0.18), pos(c, -s * 0.16, s * 0.4)], stroke);
            painter.line_segment([pos(c, s * 0.16, -s * 0.18), pos(c, s * 0.16, s * 0.4)], stroke);
        }
        Icon::Scissors => {
            painter.circle_stroke(pos(c, -s * 0.45, -s * 0.38), s * 0.24, stroke);
            painter.circle_stroke(pos(c, -s * 0.45, s * 0.38), s * 0.24, stroke);
            painter.line_segment([pos(c, -s * 0.24, -s * 0.24), pos(c, s * 0.72, s * 0.42)], stroke);
            painter.line_segment([pos(c, -s * 0.24, s * 0.24), pos(c, s * 0.72, -s * 0.42)], stroke);
        }
        Icon::Crosshair => {
            painter.circle_stroke(c, s * 0.52, stroke);
            painter.circle_filled(c, (s * 0.16).max(1.2), color);
            painter.line_segment([pos(c, 0.0, -s * 0.88), pos(c, 0.0, -s * 0.36)], stroke);
            painter.line_segment([pos(c, 0.0, s * 0.36), pos(c, 0.0, s * 0.88)], stroke);
            painter.line_segment([pos(c, -s * 0.88, 0.0), pos(c, -s * 0.36, 0.0)], stroke);
            painter.line_segment([pos(c, s * 0.36, 0.0), pos(c, s * 0.88, 0.0)], stroke);
        }
        Icon::Monitor => {
            painter.rect_stroke(
                Rect::from_min_max(pos(c, -s * 0.78, -s * 0.58), pos(c, s * 0.78, s * 0.36)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos(c, 0.0, s * 0.36), pos(c, 0.0, s * 0.68)], stroke);
            painter.line_segment([pos(c, -s * 0.4, s * 0.68), pos(c, s * 0.4, s * 0.68)], stroke);
        }
        Icon::Mic => {
            painter.rect_stroke(
                Rect::from_min_max(pos(c, -s * 0.28, -s * 0.74), pos(c, s * 0.28, s * 0.16)),
                s * 0.28,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos(c, -s * 0.52, s * 0.15), pos(c, s * 0.52, s * 0.15)], stroke);
            painter.line_segment([pos(c, 0.0, s * 0.15), pos(c, 0.0, s * 0.7)], stroke);
            painter.line_segment([pos(c, -s * 0.32, s * 0.7), pos(c, s * 0.32, s * 0.7)], stroke);
        }
        Icon::HardDrive => {
            painter.rect_stroke(
                Rect::from_min_max(pos(c, -s * 0.75, -s * 0.55), pos(c, s * 0.75, s * 0.55)),
                2.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos(c, -s * 0.75, s * 0.12), pos(c, s * 0.75, s * 0.12)], stroke);
            painter.circle_filled(pos(c, s * 0.42, s * 0.34), 1.4, color);
        }
        Icon::ChevronDown => {
            painter.line_segment([pos(c, -s * 0.48, -s * 0.2), pos(c, 0.0, s * 0.28)], stroke);
            painter.line_segment([pos(c, 0.0, s * 0.28), pos(c, s * 0.48, -s * 0.2)], stroke);
        }
        Icon::ChevronRight => {
            painter.line_segment([pos(c, -s * 0.2, -s * 0.48), pos(c, s * 0.28, 0.0)], stroke);
            painter.line_segment([pos(c, s * 0.28, 0.0), pos(c, -s * 0.2, s * 0.48)], stroke);
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let a = -0.3 + (i as f32) * 0.52;
                    Pos2::new(c.x + s * 0.6 * a.cos(), c.y + s * 0.6 * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
            painter.line_segment([pos(c, s * 0.34, -s * 0.55), pos(c, s * 0.62, -s * 0.2)], stroke);
        }
        Icon::Download => {
            painter.line_segment([pos(c, 0.0, -s * 0.68), pos(c, 0.0, s * 0.3)], stroke);
            painter.line_segment([pos(c, -s * 0.38, -s * 0.06), pos(c, 0.0, s * 0.32)], stroke);
            painter.line_segment([pos(c, s * 0.38, -s * 0.06), pos(c, 0.0, s * 0.32)], stroke);
            painter.line_segment([pos(c, -s * 0.62, s * 0.65), pos(c, s * 0.62, s * 0.65)], stroke);
        }
        Icon::RecordDot => {
            painter.circle_filled(c, s * 0.44, color);
        }
        Icon::StopSquare => {
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(s * 0.9)), 2.0, color);
        }
        Icon::VerticalFrame => {
            painter.rect_stroke(
                Rect::from_min_max(pos(c, -s * 0.44, -s * 0.78), pos(c, s * 0.44, s * 0.78)),
                2.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pos(c, -s * 0.18, s * 0.54), pos(c, s * 0.18, s * 0.54)], stroke);
        }
        Icon::MultiBolt => {
            // Split into two convex triangles so egui tessellates cleanly without concave artifacts
            let top_tri = vec![
                pos(c, s * 0.16, -s * 0.82),
                pos(c, -s * 0.48, s * 0.08),
                pos(c, s * 0.12, s * 0.08),
            ];
            let bot_tri = vec![
                pos(c, -s * 0.12, -s * 0.08),
                pos(c, s * 0.48, -s * 0.08),
                pos(c, -s * 0.16, s * 0.82),
            ];
            painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
            painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
        }
        Icon::Shield => {
            let pts = vec![
                pos(c, 0.0, -s * 0.76),
                pos(c, s * 0.62, -s * 0.46),
                pos(c, s * 0.5, s * 0.24),
                pos(c, 0.0, s * 0.78),
                pos(c, -s * 0.5, s * 0.24),
                pos(c, -s * 0.62, -s * 0.46),
            ];
            painter.add(egui::Shape::convex_polygon(
                pts.clone(),
                color.linear_multiply(0.22),
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.line_segment([pos(c, 0.0, -s * 0.45), pos(c, 0.0, s * 0.45)], Stroke::new(1.2, color));
        }
        Icon::DeathX => {
            let x_stroke = Stroke::new(1.8, color);
            painter.line_segment([pos(c, -s * 0.52, -s * 0.52), pos(c, s * 0.52, s * 0.52)], x_stroke);
            painter.line_segment([pos(c, s * 0.52, -s * 0.52), pos(c, -s * 0.52, s * 0.52)], x_stroke);
        }
        Icon::BookmarkPin => {
            let pts = vec![
                pos(c, -s * 0.44, -s * 0.72),
                pos(c, s * 0.44, -s * 0.72),
                pos(c, s * 0.44, s * 0.72),
                pos(c, 0.0, s * 0.34),
                pos(c, -s * 0.44, s * 0.72),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Crown => {
            let pts = vec![
                pos(c, -s * 0.72, s * 0.52),
                pos(c, -s * 0.72, -s * 0.34),
                pos(c, -s * 0.32, s * 0.06),
                pos(c, 0.0, -s * 0.62),
                pos(c, s * 0.32, s * 0.06),
                pos(c, s * 0.72, -s * 0.34),
                pos(c, s * 0.72, s * 0.52),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.line_segment(
                [pos(c, -s * 0.68, s * 0.72), pos(c, s * 0.68, s * 0.72)],
                Stroke::new(1.6, color),
            );
        }
        Icon::Library => {
            let r = Rect::from_min_max(pos(c, -s * 0.76, -s * 0.62), pos(c, s * 0.76, s * 0.62));
            painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
            let play_pts = vec![
                pos(c, -s * 0.18, -s * 0.28),
                pos(c, s * 0.32, 0.0),
                pos(c, -s * 0.18, s * 0.28),
            ];
            painter.add(egui::Shape::convex_polygon(play_pts, color, Stroke::NONE));
        }
        Icon::Radar => {
            painter.circle_stroke(c, s * 0.74, stroke);
            painter.circle_stroke(c, s * 0.36, Stroke::new(1.2, color));
            painter.line_segment([c, pos(c, s * 0.52, -s * 0.52)], stroke);
            painter.circle_filled(c, 1.5, color);
        }
        Icon::Sliders => {
            for (y_off, knob_x) in [(-s * 0.46, -s * 0.22), (0.0, s * 0.26), (s * 0.46, -s * 0.12)] {
                painter.line_segment(
                    [pos(c, -s * 0.72, y_off), pos(c, s * 0.72, y_off)],
                    stroke,
                );
                painter.circle_filled(pos(c, knob_x, y_off), (s * 0.22).max(2.0), color);
            }
        }
        Icon::Copy => {
            let front = Rect::from_min_max(pos(c, -s * 0.58, -s * 0.22), pos(c, s * 0.28, s * 0.72));
            painter.rect_stroke(front, 1.5, stroke, egui::StrokeKind::Inside);
            painter.line_segment([pos(c, -s * 0.22, -s * 0.22), pos(c, -s * 0.22, -s * 0.68)], stroke);
            painter.line_segment([pos(c, -s * 0.22, -s * 0.68), pos(c, s * 0.64, -s * 0.68)], stroke);
            painter.line_segment([pos(c, s * 0.64, -s * 0.68), pos(c, s * 0.64, s * 0.28)], stroke);
            painter.line_segment([pos(c, s * 0.64, s * 0.28), pos(c, s * 0.28, s * 0.28)], stroke);
        }
        Icon::Share => {
            painter.line_segment([pos(c, 0.0, s * 0.24), pos(c, 0.0, -s * 0.7)], stroke);
            painter.line_segment([pos(c, -s * 0.34, -s * 0.36), pos(c, 0.0, -s * 0.7)], stroke);
            painter.line_segment([pos(c, s * 0.34, -s * 0.36), pos(c, 0.0, -s * 0.7)], stroke);
            painter.line_segment([pos(c, -s * 0.66, s * 0.08), pos(c, -s * 0.66, s * 0.68)], stroke);
            painter.line_segment([pos(c, -s * 0.66, s * 0.68), pos(c, s * 0.66, s * 0.68)], stroke);
            painter.line_segment([pos(c, s * 0.66, s * 0.68), pos(c, s * 0.66, s * 0.08)], stroke);
        }
    }
}

fn pos(c: Pos2, dx: f32, dy: f32) -> Pos2 {
    Pos2::new(c.x + dx, c.y + dy)
}
