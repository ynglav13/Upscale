use crate::theme::BG_CARD;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};

const HERO_PNG: &[u8] = include_bytes!("../../assets/hero_banner.png");

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn load_blended_hero_texture(ctx: &Context) -> Option<TextureHandle> {
    let img = image::load_from_memory_with_format(HERO_PNG, image::ImageFormat::Png).ok()?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }

    let bg_r = BG_CARD.r() as f32;
    let bg_g = BG_CARD.g() as f32;
    let bg_b = BG_CARD.b() as f32;

    for (x, y, px) in rgba.enumerate_pixels_mut() {
        let nx = (x as f32) / (w as f32);
        let ny = (y as f32) / (h as f32);

        let hx = smoothstep((nx - 0.16) / 0.50);
        let vy = smoothstep(1.0 - (ny - 0.52) / 0.48) * smoothstep(ny / 0.12);
        let rx = smoothstep(1.0 - (nx - 0.90) / 0.10);
        let visibility = hx * vy * rx * 0.82;

        let r = (px[0] as f32) * 0.88;
        let g = (px[1] as f32) * 0.86;
        let b = (px[2] as f32) * 0.92;

        px[0] = (bg_r + (r - bg_r) * visibility).clamp(0.0, 255.0) as u8;
        px[1] = (bg_g + (g - bg_g) * visibility).clamp(0.0, 255.0) as u8;
        px[2] = (bg_b + (b - bg_b) * visibility).clamp(0.0, 255.0) as u8;
        px[3] = 255;
    }

    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
    Some(ctx.load_texture("upscale_hero_banner", color_img, TextureOptions::LINEAR))
}
