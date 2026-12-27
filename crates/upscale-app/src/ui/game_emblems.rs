use crate::theme::{BG_SIDEBAR, TEXT_MUTED, font_semibold};
use egui::{Color32, ColorImage, Context, CornerRadius, Pos2, Rect, Stroke, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

enum IconSlot {
    Loading,
    Ready(TextureHandle),
    Failed,
}

struct IconCache {
    slots: HashMap<String, IconSlot>,
    completed: std::sync::Arc<Mutex<Vec<(String, Option<ColorImage>)>>>,
}

static ICON_CACHE: OnceLock<Mutex<IconCache>> = OnceLock::new();

fn cache() -> &'static Mutex<IconCache> {
    ICON_CACHE.get_or_init(|| {
        Mutex::new(IconCache {
            slots: HashMap::new(),
            completed: std::sync::Arc::new(Mutex::new(Vec::new())),
        })
    })
}

/// Official game artwork URLs (Valve Steam CDN capsules + official publisher game logos).
/// Downloaded once on a background thread and cached permanently in `%LOCALAPPDATA%\Upscale\cache\game_icons\`.
fn official_game_icon_urls(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "valorant" => &[
            "https://cmsassets.rgpub.io/sanity/images/dsfx7636/news/7b76209193f1bfe190d3ae6ef8728328870be9c3-736x736.png",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/f/fc/Valorant_logo_-_pink_color_version.svg/320px-Valorant_logo_-_pink_color_version.svg.png",
        ],
        "ready_or_not" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/1144200/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/1144200/header.jpg",
        ],
        "cs2" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/730/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/730/header.jpg",
        ],
        "league_of_legends" => &[
            "https://cmsassets.rgpub.io/sanity/images/dsfx7636/news/9eb028de391e65072d06e77f06d0955f66b9fa2c-736x316.png",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/2/2a/LoL_icon.svg/256px-LoL_icon.svg.png",
        ],
        "dota2" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/570/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/570/header.jpg",
        ],
        "apex_legends" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/1172470/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/1172470/header.jpg",
        ],
        "pubg" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/578080/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/578080/header.jpg",
        ],
        "fortnite" => &[
            "https://cdn2.unrealengine.com/fortnite-home-page-battle-pass-promo-tile-1920x1080-8e8b9b7d2c6f.jpg",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/7/7c/Fortnite_F_lettermark_logo.png/240px-Fortnite_F_lettermark_logo.png",
        ],
        "overwatch2" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/2357570/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/2357570/header.jpg",
        ],
        "marvel_rivals" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/2767030/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/2767030/header.jpg",
        ],
        "delta_force" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/2507950/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/2507950/header.jpg",
        ],
        "r6_siege" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/359550/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/359550/header.jpg",
        ],
        "gta5" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/271590/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/271590/header.jpg",
        ],
        "minecraft" => &[
            "https://www.minecraft.net/content/dam/minecraftnet/games/minecraft/key-art/Homepage_Discover-our-games_MC-Vanilla-KeyArt_864x864.jpg",
        ],
        "elden_ring" => &[
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/1245620/capsule_231x87.jpg",
            "https://cdn.cloudflare.steamstatic.com/steam/apps/1245620/header.jpg",
        ],
        "genshin_impact" => &[
            "https://fastcdn.hoyoverse.com/static-resource-v2/2023/11/08/9db76fb146f82c045bc276956f86e047_6878380451593228482.png",
        ],
        _ => &[],
    }
}

fn game_icon_cache_path(game_id: &str) -> PathBuf {
    let safe: String = game_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    app_config::app_data_dir()
        .join("cache")
        .join("game_icons")
        .join(format!("{}.img", safe))
}

fn decode_image_bytes(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn get_or_load_texture(ctx: &Context, game_id: &str) -> Option<TextureHandle> {
    let Ok(mut guard) = cache().lock() else {
        return None;
    };

    // Drain any completed background downloads
    let finished: Vec<(String, Option<ColorImage>)> = guard
        .completed
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default();
    if !finished.is_empty() {
        for (id, opt_img) in finished {
            match opt_img {
                Some(img) => {
                    let tex = ctx.load_texture(
                        format!("game_icon_{}", id),
                        img,
                        TextureOptions::LINEAR,
                    );
                    guard.slots.insert(id, IconSlot::Ready(tex));
                }
                None => {
                    guard.slots.insert(id, IconSlot::Failed);
                }
            }
        }
        ctx.request_repaint();
    }

    if let Some(slot) = guard.slots.get(game_id) {
        return match slot {
            IconSlot::Ready(tex) => Some(tex.clone()),
            _ => None,
        };
    }

    let urls = official_game_icon_urls(game_id);
    let cache_path = game_icon_cache_path(game_id);
    if urls.is_empty() && !cache_path.is_file() {
        guard.slots.insert(game_id.to_string(), IconSlot::Failed);
        return None;
    }

    guard.slots.insert(game_id.to_string(), IconSlot::Loading);
    let completed_arc = std::sync::Arc::clone(&guard.completed);
    let id_owned = game_id.to_string();
    let url_list: Vec<&'static str> = urls.to_vec();
    let ctx_clone = ctx.clone();

    std::thread::spawn(move || {
        let img = if cache_path.is_file() {
            std::fs::read(&cache_path)
                .ok()
                .and_then(|b| decode_image_bytes(&b))
        } else {
            let mut decoded = None;
            if let Ok(client) = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(6))
                .user_agent("Upscale/0.5")
                .build()
            {
                for url in url_list {
                    if let Ok(resp) = client.get(url).send()
                        && resp.status().is_success()
                        && let Ok(bytes) = resp.bytes()
                        && let Some(ci) = decode_image_bytes(&bytes)
                    {
                        if let Some(parent) = cache_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let _ = std::fs::write(&cache_path, &bytes);
                        decoded = Some(ci);
                        break;
                    }
                }
            }
            decoded
        };
        if let Ok(mut done) = completed_arc.lock() {
            done.push((id_owned, img));
        }
        ctx_clone.request_repaint();
    });

    None
}

/// Paints the real official game logo/cover artwork (downloaded & cached once on disk).
/// Uses aspect-preserving cover crop so Steam capsules and square logos both look crisp.
pub fn paint_game_emblem(ctx: &Context, p: &egui::Painter, rect: Rect, game_id: &str, game_name: &str) {
    let r = CornerRadius::same(6);
    p.rect_filled(rect, r, BG_SIDEBAR);

    if let Some(tex) = get_or_load_texture(ctx, game_id) {
        let tsize = tex.resolution_vec2();
        let img_aspect = (tsize.x / tsize.y.max(1.0)).max(0.1);
        let box_aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
        let uv = if img_aspect > box_aspect {
            let visible_u = (box_aspect / img_aspect).clamp(0.1, 1.0);
            let pad = (1.0 - visible_u) * 0.5;
            Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
        } else {
            let visible_v = (img_aspect / box_aspect).clamp(0.1, 1.0);
            let pad = (1.0 - visible_v) * 0.5;
            Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, 1.0 - pad))
        };
        p.image(tex.id(), rect, uv, Color32::WHITE);
    } else {
        // Minimal neutral initials while downloading or for custom user-added games
        let initials: String = game_name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect::<String>()
            .to_ascii_uppercase();
        let lbl = if initials.is_empty() { "G".to_string() } else { initials };
        let galley = p.layout_no_wrap(lbl, font_semibold(11.5), TEXT_MUTED);
        p.galley(
            Pos2::new(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            TEXT_MUTED,
        );
    }

    p.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, Color32::from_white_alpha(26)),
        egui::StrokeKind::Inside,
    );
}
