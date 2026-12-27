use crate::theme::font_semibold;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, vec2};

/// Paints a crisp 32x32 (or arbitrary square) game emblem artwork badge for each supported game.
/// Zero external assets or network calls; renders natively at any DPI.
pub fn paint_game_emblem(p: &Painter, rect: Rect, game_id: &str, game_name: &str) {
    let (bg, accent, label) = game_palette(game_id, game_name);
    let r = CornerRadius::same(7);
    p.rect_filled(rect, r, bg);
    p.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 145)),
        egui::StrokeKind::Inside,
    );

    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.30;

    match game_id {
        "valorant" => {
            // Iconic angular V-wings
            let st = Stroke::new(2.2, accent);
            p.line_segment([Pos2::new(c.x - s, c.y - s * 0.7), Pos2::new(c.x - s * 0.1, c.y + s * 0.8)], st);
            p.line_segment([Pos2::new(c.x - s * 0.1, c.y + s * 0.8), Pos2::new(c.x + s * 0.35, c.y + s * 0.15)], st);
            p.line_segment([Pos2::new(c.x + s, c.y - s * 0.7), Pos2::new(c.x + s * 0.35, c.y + s * 0.15)], st);
        }
        "ready_or_not" => {
            // Tactical SWAT shield
            let pts = vec![
                Pos2::new(c.x, c.y - s),
                Pos2::new(c.x + s * 0.85, c.y - s * 0.55),
                Pos2::new(c.x + s * 0.7, c.y + s * 0.35),
                Pos2::new(c.x, c.y + s),
                Pos2::new(c.x - s * 0.7, c.y + s * 0.35),
                Pos2::new(c.x - s * 0.85, c.y - s * 0.55),
            ];
            p.add(egui::Shape::closed_line(pts, Stroke::new(1.8, accent)));
            p.circle_filled(Pos2::new(c.x, c.y - s * 0.05), 2.3, accent);
        }
        "cs2" => {
            // Tactical crosshair reticle
            let st = Stroke::new(1.8, accent);
            p.circle_stroke(c, s * 0.68, st);
            p.line_segment([Pos2::new(c.x - s * 1.05, c.y), Pos2::new(c.x - s * 0.35, c.y)], st);
            p.line_segment([Pos2::new(c.x + s * 0.35, c.y), Pos2::new(c.x + s * 1.05, c.y)], st);
            p.line_segment([Pos2::new(c.x, c.y - s * 1.05), Pos2::new(c.x, c.y - s * 0.35)], st);
            p.line_segment([Pos2::new(c.x, c.y + s * 0.35), Pos2::new(c.x, c.y + s * 1.05)], st);
        }
        "league_of_legends" => {
            // Gold crest L inside diamond ring
            let st = Stroke::new(1.6, accent);
            let diamond = vec![
                Pos2::new(c.x, c.y - s * 0.95),
                Pos2::new(c.x + s * 0.95, c.y),
                Pos2::new(c.x, c.y + s * 0.95),
                Pos2::new(c.x - s * 0.95, c.y),
            ];
            p.add(egui::Shape::closed_line(diamond, st));
            let lst = Stroke::new(2.2, Color32::from_rgb(245, 215, 130));
            p.line_segment([Pos2::new(c.x - s * 0.25, c.y - s * 0.45), Pos2::new(c.x - s * 0.25, c.y + s * 0.4)], lst);
            p.line_segment([Pos2::new(c.x - s * 0.25, c.y + s * 0.4), Pos2::new(c.x + s * 0.35, c.y + s * 0.4)], lst);
        }
        "dota2" => {
            // Crimson diagonal river slash + two bases
            let st = Stroke::new(2.2, accent);
            p.line_segment([Pos2::new(c.x - s * 0.8, c.y - s * 0.8), Pos2::new(c.x + s * 0.8, c.y + s * 0.8)], st);
            p.circle_filled(Pos2::new(c.x - s * 0.65, c.y + s * 0.6), 2.4, accent);
            p.circle_filled(Pos2::new(c.x + s * 0.65, c.y - s * 0.6), 2.4, accent);
        }
        "apex_legends" => {
            // Sharp A-chevron
            let st = Stroke::new(2.1, accent);
            p.line_segment([Pos2::new(c.x, c.y - s * 0.85), Pos2::new(c.x - s * 0.8, c.y + s * 0.75)], st);
            p.line_segment([Pos2::new(c.x, c.y - s * 0.85), Pos2::new(c.x + s * 0.8, c.y + s * 0.75)], st);
            p.line_segment([Pos2::new(c.x - s * 0.35, c.y + s * 0.3), Pos2::new(c.x + s * 0.35, c.y + s * 0.3)], st);
        }
        "minecraft" => {
            // Layered grass + dirt block
            let inner = Rect::from_center_size(c, vec2(s * 1.7, s * 1.7));
            let top = Rect::from_min_max(inner.min, Pos2::new(inner.max.x, inner.min.y + inner.height() * 0.38));
            let bot = Rect::from_min_max(Pos2::new(inner.min.x, top.max.y), inner.max);
            p.rect_filled(top, CornerRadius::same(2), Color32::from_rgb(74, 222, 128));
            p.rect_filled(bot, CornerRadius::same(2), Color32::from_rgb(161, 98, 63));
        }
        "elden_ring" => {
            // Interlocking golden rings
            let st = Stroke::new(1.7, accent);
            p.circle_stroke(Pos2::new(c.x, c.y - s * 0.25), s * 0.55, st);
            p.circle_stroke(Pos2::new(c.x - s * 0.3, c.y + s * 0.25), s * 0.45, st);
            p.circle_stroke(Pos2::new(c.x + s * 0.3, c.y + s * 0.25), s * 0.45, st);
        }
        "genshin_impact" => {
            // Four-point star
            let pts = vec![
                Pos2::new(c.x, c.y - s),
                Pos2::new(c.x + s * 0.28, c.y - s * 0.28),
                Pos2::new(c.x + s, c.y),
                Pos2::new(c.x + s * 0.28, c.y + s * 0.28),
                Pos2::new(c.x, c.y + s),
                Pos2::new(c.x - s * 0.28, c.y + s * 0.28),
                Pos2::new(c.x - s, c.y),
                Pos2::new(c.x - s * 0.28, c.y - s * 0.28),
            ];
            p.add(egui::Shape::closed_line(pts, Stroke::new(1.6, accent)));
        }
        _ => {
            // Clean crisp monogram badge for PUBG, Fortnite, OW2, R6, GTA, Marvel Rivals, Delta Force & Custom games
            let galley = p.layout_no_wrap(label, font_semibold(11.5), accent);
            p.galley(
                Pos2::new(c.x - galley.size().x * 0.5, c.y - galley.size().y * 0.5),
                galley,
                accent,
            );
        }
    }
}

fn game_palette(game_id: &str, game_name: &str) -> (Color32, Color32, String) {
    match game_id {
        "valorant" => (Color32::from_rgb(44, 17, 23), Color32::from_rgb(255, 70, 85), "V".into()),
        "ready_or_not" => (Color32::from_rgb(17, 30, 48), Color32::from_rgb(96, 165, 250), "RN".into()),
        "cs2" => (Color32::from_rgb(45, 32, 14), Color32::from_rgb(245, 158, 11), "CS".into()),
        "league_of_legends" => (Color32::from_rgb(15, 35, 42), Color32::from_rgb(56, 189, 248), "LoL".into()),
        "dota2" => (Color32::from_rgb(46, 18, 18), Color32::from_rgb(239, 68, 68), "D2".into()),
        "apex_legends" => (Color32::from_rgb(48, 18, 18), Color32::from_rgb(248, 113, 113), "AP".into()),
        "pubg" => (Color32::from_rgb(42, 34, 14), Color32::from_rgb(250, 204, 21), "PG".into()),
        "fortnite" => (Color32::from_rgb(18, 30, 52), Color32::from_rgb(96, 165, 250), "FN".into()),
        "overwatch2" => (Color32::from_rgb(46, 28, 14), Color32::from_rgb(251, 146, 60), "OW".into()),
        "marvel_rivals" => (Color32::from_rgb(46, 18, 28), Color32::from_rgb(244, 63, 94), "MR".into()),
        "delta_force" => (Color32::from_rgb(16, 38, 28), Color32::from_rgb(52, 211, 153), "DF".into()),
        "r6_siege" => (Color32::from_rgb(26, 30, 38), Color32::from_rgb(203, 213, 225), "R6".into()),
        "gta5" => (Color32::from_rgb(16, 40, 26), Color32::from_rgb(74, 222, 128), "V".into()),
        "minecraft" => (Color32::from_rgb(20, 36, 22), Color32::from_rgb(74, 222, 128), "MC".into()),
        "elden_ring" => (Color32::from_rgb(40, 33, 16), Color32::from_rgb(234, 179, 8), "ER".into()),
        "genshin_impact" => (Color32::from_rgb(18, 36, 46), Color32::from_rgb(103, 232, 249), "GI".into()),
        _ => {
            let initials: String = game_name
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect::<String>()
                .to_ascii_uppercase();
            let lbl = if initials.is_empty() { "GM".to_string() } else { initials };
            (Color32::from_rgb(28, 31, 40), Color32::from_rgb(167, 139, 250), lbl)
        }
    }
}
