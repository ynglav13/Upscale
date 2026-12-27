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

/// Steam AppIDs for built-in Steam games so we can fetch their real official square app icons.
fn steam_app_id(game_id: &str) -> Option<u32> {
    match game_id {
        "ready_or_not" => Some(1144200),
        "cs2" => Some(730),
        "dota2" => Some(570),
        "apex_legends" => Some(1172470),
        "pubg" => Some(578080),
        "overwatch2" => Some(2357570),
        "marvel_rivals" => Some(2767030),
        "delta_force" => Some(2507950),
        "r6_siege" => Some(359550),
        "gta5" => Some(271590),
        "elden_ring" => Some(1245620),
        _ => None,
    }
}

/// Direct official square 1:1 game icon URLs for non-Steam games (and fallbacks).
fn direct_square_icon_urls(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "valorant" => &[
            "https://cmsassets.rgpub.io/sanity/images/dsfx7636/news/7b76209193f1bfe190d3ae6ef8728328870be9c3-736x736.png",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/f/fc/Valorant_logo_-_pink_color_version.svg/256px-Valorant_logo_-_pink_color_version.svg.png",
        ],
        "league_of_legends" => &[
            "https://upload.wikimedia.org/wikipedia/commons/thumb/2/2a/LoL_icon.svg/256px-LoL_icon.svg.png",
        ],
        "fortnite" => &[
            "https://upload.wikimedia.org/wikipedia/commons/thumb/7/7c/Fortnite_F_lettermark_logo.png/240px-Fortnite_F_lettermark_logo.png",
        ],
        "minecraft" => &[
            "https://www.minecraft.net/content/dam/minecraftnet/games/minecraft/key-art/Homepage_Discover-our-games_MC-Vanilla-KeyArt_864x864.jpg",
        ],
        "genshin_impact" => &[
            "https://fastcdn.hoyoverse.com/static-resource-v2/2023/11/08/9db76fb146f82c045bc276956f86e047_6878380451593228482.png",
        ],
        _ => &[],
    }
}

/// Uses a dedicated `game_icons_square` cache folder so previous wide banners are replaced automatically.
fn game_icon_cache_path(game_id: &str) -> PathBuf {
    let safe: String = game_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    app_config::app_data_dir()
        .join("cache")
        .join("game_icons_square")
        .join(format!("{}.img", safe))
}

fn decode_image_bytes(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Checks Steam's local `appcache/librarycache/<appid>_icon.jpg` if Steam is installed on this PC.
fn try_local_steam_icon(appid: u32) -> Option<Vec<u8>> {
    let candidates = [
        PathBuf::from(format!(
            r"C:\Program Files (x86)\Steam\appcache\librarycache\{}_icon.jpg",
            appid
        )),
        PathBuf::from(format!(
            r"C:\Program Files\Steam\appcache\librarycache\{}_icon.jpg",
            appid
        )),
    ];
    for p in candidates {
        if p.is_file()
            && let Ok(bytes) = std::fs::read(&p)
            && !bytes.is_empty()
        {
            return Some(bytes);
        }
    }
    None
}

/// Extracts the official square `apphub_AppIcon` image URL from Steam Community Hub HTML.
fn extract_steam_apphub_icon_url(html: &str) -> Option<String> {
    let idx = html.find("apphub_AppIcon")?;
    let tail = &html[idx..html.len().min(idx + 1024)];
    let img_idx = tail.find("<img")?;
    let after_img = &tail[img_idx..];
    let (quote, start) = if let Some(p) = after_img.find("src=\"") {
        ('"', p + 5)
    } else if let Some(p) = after_img.find("src='") {
        ('\'', p + 5)
    } else {
        return None;
    };
    let rest = &after_img[start..];
    let end = rest.find(quote)?;
    let url = rest[..end].trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        Some(url.to_string())
    } else {
        None
    }
}

fn fetch_steam_square_icon(client: &reqwest::blocking::Client, appid: u32) -> Option<(Vec<u8>, ColorImage)> {
    // 1. Instant local Steam icon if installed
    if let Some(bytes) = try_local_steam_icon(appid)
        && let Some(ci) = decode_image_bytes(&bytes)
    {
        return Some((bytes, ci));
    }

    // 2. Official Steam Community Hub square app icon (bypasses age gate via cookie)
    let hub_url = format!("https://steamcommunity.com/app/{}", appid);
    if let Ok(resp) = client
        .get(&hub_url)
        .header("Cookie", "birthtime=568022401; mature_content=1; wants_mature_content=1")
        .send()
        && resp.status().is_success()
        && let Ok(html) = resp.text()
        && let Some(icon_url) = extract_steam_apphub_icon_url(&html)
        && let Ok(img_resp) = client.get(&icon_url).send()
        && img_resp.status().is_success()
        && let Ok(bytes) = img_resp.bytes()
        && let Some(ci) = decode_image_bytes(&bytes)
    {
        return Some((bytes.to_vec(), ci));
    }

    // 3. Fallback: Steam Store page apphub_AppIcon
    let store_url = format!("https://store.steampowered.com/app/{}/", appid);
    if let Ok(resp) = client
        .get(&store_url)
        .header("Cookie", "birthtime=568022401; mature_content=1; wants_mature_content=1")
        .send()
        && resp.status().is_success()
        && let Ok(html) = resp.text()
        && let Some(icon_url) = extract_steam_apphub_icon_url(&html)
        && let Ok(img_resp) = client.get(&icon_url).send()
        && img_resp.status().is_success()
        && let Ok(bytes) = img_resp.bytes()
        && let Some(ci) = decode_image_bytes(&bytes)
    {
        return Some((bytes.to_vec(), ci));
    }

    None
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
                        format!("game_sq_icon_{}", id),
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

    let appid = steam_app_id(game_id);
    let urls = direct_square_icon_urls(game_id);
    let cache_path = game_icon_cache_path(game_id);
    if appid.is_none() && urls.is_empty() && !cache_path.is_file() {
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
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Upscale/0.5")
                .build()
            {
                if let Some(id) = appid
                    && let Some((bytes, ci)) = fetch_steam_square_icon(&client, id)
                {
                    if let Some(parent) = cache_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(&cache_path, &bytes);
                    decoded = Some(ci);
                }

                if decoded.is_none() {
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

/// Paints the official square game icon (downloaded & cached once on disk).
pub fn paint_game_emblem(ctx: &Context, p: &egui::Painter, rect: Rect, game_id: &str, game_name: &str) {
    let r = CornerRadius::same(7);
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
