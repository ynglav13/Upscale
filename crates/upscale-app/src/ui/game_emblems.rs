use crate::theme::{BG_SIDEBAR, TEXT_MUTED, font_semibold};
use egui::{Color32, ColorImage, Context, CornerRadius, Pos2, Rect, Stroke, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

/// Steam AppIDs for built-in Steam games.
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

/// Official square 1:1 game icon URLs (hosted on global CDNs unblocked in Vietnam).
fn official_square_icon_urls(game_id: &str) -> &'static [&'static str] {
    match game_id {
        "valorant" => &[
            "https://cmsassets.rgpub.io/sanity/images/dsfx7636/news/7b76209193f1bfe190d3ae6ef8728328870be9c3-736x736.png",
            "https://www.google.com/s2/favicons?domain=playvalorant.com&sz=128",
        ],
        "ready_or_not" => &[
            "https://www.google.com/s2/favicons?domain=voidinteractive.net&sz=128",
        ],
        "cs2" => &[
            "https://www.google.com/s2/favicons?domain=counter-strike.net&sz=128",
        ],
        "league_of_legends" => &[
            "https://www.google.com/s2/favicons?domain=leagueoflegends.com&sz=128",
            "https://cmsassets.rgpub.io/sanity/images/dsfx7636/news/9eb028de391e65072d06e77f06d0955f66b9fa2c-736x316.png",
        ],
        "dota2" => &[
            "https://www.google.com/s2/favicons?domain=dota2.com&sz=128",
        ],
        "apex_legends" => &[
            "https://www.google.com/s2/favicons?domain=apexlegendsstatus.com&sz=128",
        ],
        "pubg" => &[
            "https://www.google.com/s2/favicons?domain=pubg.com&sz=128",
        ],
        "fortnite" => &[
            "https://www.google.com/s2/favicons?domain=fortnite.com&sz=128",
            "https://www.google.com/s2/favicons?domain=fortnite.gg&sz=128",
        ],
        "overwatch2" => &[
            "https://www.google.com/s2/favicons?domain=overwatch.blizzard.com&sz=128",
        ],
        "marvel_rivals" => &[
            "https://www.google.com/s2/favicons?domain=marvelrivals.com&sz=128",
        ],
        "delta_force" => &[
            "https://www.google.com/s2/favicons?domain=playdeltaforce.com&sz=128",
        ],
        "r6_siege" => &[
            "https://www.google.com/s2/favicons?domain=r6.tracker.network&sz=128",
        ],
        "gta5" => &[
            "https://www.google.com/s2/favicons?domain=rockstargames.com&sz=128",
        ],
        "minecraft" => &[
            "https://www.minecraft.net/content/dam/minecraftnet/games/minecraft/key-art/Homepage_Discover-our-games_MC-Vanilla-KeyArt_864x864.jpg",
            "https://www.google.com/s2/favicons?domain=minecraft.net&sz=128",
        ],
        "elden_ring" => &[
            "https://www.google.com/s2/favicons?domain=eldenring.bn-ent.net&sz=128",
        ],
        "genshin_impact" => &[
            "https://fastcdn.hoyoverse.com/static-resource-v2/2023/11/08/9db76fb146f82c045bc276956f86e047_6878380451593228482.png",
            "https://www.google.com/s2/favicons?domain=genshin.hoyoverse.com&sz=128",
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
        .join("game_icons_v3")
        .join(format!("{}.img", safe))
}

fn decode_image_bytes(bytes: &[u8], min_dim: u32) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    if rgba.width() < min_dim || rgba.height() < min_dim {
        return None;
    }
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Checks local Steam `appcache/librarycache` (both legacy `<appid>_icon.jpg` and 2025+ `<appid>/<hash>.jpg`).
fn try_local_steam_icon(appid: u32) -> Option<(Vec<u8>, ColorImage)> {
    let steam_roots = [
        Path::new(r"C:\Program Files (x86)\Steam"),
        Path::new(r"C:\Program Files\Steam"),
        Path::new(r"D:\Steam"),
        Path::new(r"E:\Steam"),
        Path::new(r"C:\Steam"),
    ];
    for root in steam_roots {
        let libcache = root.join("appcache").join("librarycache");
        if !libcache.is_dir() {
            continue;
        }
        // Legacy flat icon file
        let flat = libcache.join(format!("{}_icon.jpg", appid));
        if flat.is_file()
            && let Ok(bytes) = std::fs::read(&flat)
            && let Some(ci) = decode_image_bytes(&bytes, 16)
        {
            return Some((bytes, ci));
        }
        // Modern Steam subfolder: librarycache/<appid>/<40-hex-hash>.jpg (square icon)
        let sub = libcache.join(appid.to_string());
        if let Ok(entries) = std::fs::read_dir(&sub) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if stem.len() == 40
                    && stem.chars().all(|c| c.is_ascii_hexdigit())
                    && let Ok(bytes) = std::fs::read(&path)
                    && let Some(ci) = decode_image_bytes(&bytes, 16)
                    && ci.resolution()[0] == ci.resolution()[1]
                {
                    return Some((bytes, ci));
                }
            }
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

fn fetch_url_image(client: &reqwest::blocking::Client, url: &str, min_dim: u32) -> Option<(Vec<u8>, ColorImage)> {
    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().ok()?;
    let ci = decode_image_bytes(&bytes, min_dim)?;
    Some((bytes.to_vec(), ci))
}

fn resolve_game_icon(
    game_id: &str,
    appid: Option<u32>,
    urls: &[&'static str],
) -> Option<(Vec<u8>, ColorImage)> {
    // 1. Instant local Steam square icon if installed on this PC
    if let Some(id) = appid
        && let Some(res) = try_local_steam_icon(id)
    {
        return Some(res);
    }

    let fast_client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(3500))
        .user_agent("Upscale/0.5 (Windows)")
        .build()
        .ok()?;

    // 2. Steam Community apphub_AppIcon (exact square Steam icon; short timeout in case ISP blocks steamcommunity)
    if let Some(id) = appid {
        let hub_client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_millis(2200))
            .user_agent("Upscale/0.5 (Windows)")
            .build()
            .ok();
        if let Some(hc) = hub_client
            && let Ok(resp) = hc
                .get(format!("https://steamcommunity.com/app/{}", id))
                .header("Cookie", "birthtime=568022401; mature_content=1; wants_mature_content=1")
                .send()
            && resp.status().is_success()
            && let Ok(html) = resp.text()
            && let Some(icon_url) = extract_steam_apphub_icon_url(&html)
            && let Some(res) = fetch_url_image(&fast_client, &icon_url, 16)
        {
            return Some(res);
        }
    }

    // 3. Direct unblocked official square icons (publisher CDNs + Google 128px favicon service; min 32px skips generic 16px globe)
    for url in urls {
        let min_dim = if url.contains("google.com/s2/favicons") { 32 } else { 16 };
        if let Some(res) = fetch_url_image(&fast_client, url, min_dim) {
            return Some(res);
        }
    }

    // 4. Guaranteed unblocked fallback for Steam games: Valve CDN vertical cover (cropped cleanly to square)
    if let Some(id) = appid {
        let cdn_fallbacks = [
            format!("https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/library_600x900.jpg", id),
            format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg", id),
        ];
        for url in cdn_fallbacks {
            if let Some(res) = fetch_url_image(&fast_client, &url, 32) {
                return Some(res);
            }
        }
    }

    let _ = game_id;
    None
}

fn get_or_load_texture(ctx: &Context, game_id: &str) -> Option<TextureHandle> {
    let Ok(mut guard) = cache().lock() else {
        return None;
    };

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
    let urls = official_square_icon_urls(game_id);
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
                .and_then(|b| decode_image_bytes(&b, 16))
        } else if let Some((bytes, ci)) = resolve_game_icon(&id_owned, appid, &url_list) {
            if let Some(parent) = cache_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&cache_path, &bytes);
            Some(ci)
        } else {
            None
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
            // For vertical cover fallbacks, anchor slightly toward top so the game emblem/character is centered
            let visible_v = (img_aspect / box_aspect).clamp(0.1, 1.0);
            let pad = (1.0 - visible_v) * 0.35;
            Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, (pad + visible_v).min(1.0)))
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
