use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const DOTA2_GSI_PORT: u16 = 34790;
const DOTA2_CFG_NAME: &str = "gamestate_integration_upscale.cfg";

#[derive(Debug, Clone)]
pub struct Dota2LiveState {
    pub hero_name: String,
    #[allow(dead_code)]
    pub game_state: String,
    pub radiant_score: i32,
    pub dire_score: i32,
    pub player_team: String, // "radiant" | "dire"
    pub win_team: String,    // "radiant" | "dire" | "none"
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub has_aegis: bool,
    pub updated_at: Instant,
}

/// Locates Dota 2's `game/dota/cfg/gamestate_integration` folder via Steam `libraryfolders.vdf`
/// and writes Valve's official GSI config (100% VAC-safe, read-only local HTTP POST).
pub fn ensure_dota2_gsi_config_installed() -> Option<PathBuf> {
    let cfg_dir = find_dota2_gsi_dir()?;
    let _ = std::fs::create_dir_all(&cfg_dir);
    let cfg_path = cfg_dir.join(DOTA2_CFG_NAME);
    let content = format!(
        r#""Upscale Dota 2 GSI v1"
{{
    "uri" "http://127.0.0.1:{port}"
    "timeout" "5.0"
    "buffer" "0.1"
    "throttle" "0.25"
    "heartbeat" "15.0"
    "data"
    {{
        "provider" "1"
        "map" "1"
        "player" "1"
        "hero" "1"
        "items" "1"
    }}
}}
"#,
        port = DOTA2_GSI_PORT
    );
    if std::fs::read_to_string(&cfg_path).ok().as_deref() != Some(content.as_str()) {
        let _ = std::fs::write(&cfg_path, content);
        log::info!("Installed Dota 2 Valve GSI config at {}", cfg_path.display());
    }
    Some(cfg_path)
}

fn find_dota2_gsi_dir() -> Option<PathBuf> {
    let mut steam_roots: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
        PathBuf::from(r"D:\Steam"),
        PathBuf::from(r"D:\SteamLibrary"),
        PathBuf::from(r"E:\SteamLibrary"),
    ];
    let vdf = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("\"path\"") {
                let parts: Vec<&str> = trimmed.split('"').collect();
                if parts.len() >= 4 {
                    let raw = parts[3].replace("\\\\", "\\");
                    steam_roots.push(PathBuf::from(raw));
                }
            }
        }
    }
    for root in steam_roots {
        let dota_cfg = root
            .join("steamapps")
            .join("common")
            .join("dota 2 beta")
            .join("game")
            .join("dota")
            .join("cfg");
        if dota_cfg.is_dir() {
            return Some(dota_cfg.join("gamestate_integration"));
        }
    }
    None
}

/// Spawns a blocking local HTTP listener on `127.0.0.1:34790` (0% CPU while idle)
/// that updates `shared` whenever Dota 2 POSTs a GSI JSON payload.
pub fn spawn_dota2_gsi_server(shared: Arc<Mutex<Option<Dota2LiveState>>>) {
    std::thread::Builder::new()
        .name("upscale-dota2-gsi".into())
        .spawn(move || {
            let Ok(listener) = TcpListener::bind(("127.0.0.1", DOTA2_GSI_PORT)) else {
                log::warn!("Dota 2 GSI port {} already in use", DOTA2_GSI_PORT);
                return;
            };
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let mut buf = Vec::with_capacity(4096);
                let mut chunk = [0u8; 2048];
                let mut header_end: Option<usize> = None;
                let mut content_len: usize = 0;

                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if header_end.is_none()
                                && let Some(pos) = find_subslice(&buf, b"\r\n\r\n")
                            {
                                header_end = Some(pos + 4);
                                let hdr = String::from_utf8_lossy(&buf[..pos]);
                                for line in hdr.lines() {
                                    if let Some((k, v)) = line.split_once(':')
                                        && k.trim().eq_ignore_ascii_case("content-length")
                                    {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                            if let Some(h_end) = header_end
                                && buf.len() >= h_end + content_len
                            {
                                break;
                            }
                            if buf.len() > 131_072 {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }

                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );

                if let Some(h_end) = header_end
                    && let Ok(root) = serde_json::from_slice::<Value>(&buf[h_end..])
                    && let Some(state) = parse_dota2_payload(&root)
                    && let Ok(mut guard) = shared.lock()
                {
                    *guard = Some(state);
                }
            }
        })
        .ok();
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_dota2_payload(root: &Value) -> Option<Dota2LiveState> {
    let map = root.get("map")?;
    let game_state = map
        .get("game_state")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if game_state.is_empty() {
        return None;
    }

    let radiant_score = map
        .get("radiant_score")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let dire_score = map
        .get("dire_score")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let win_team = map
        .get("win_team")
        .and_then(|v| v.as_str())
        .unwrap_or("none")
        .to_ascii_lowercase();

    let player_team = root
        .pointer("/player/team_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let kills = root
        .pointer("/player/kills")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let deaths = root
        .pointer("/player/deaths")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let assists = root
        .pointer("/player/assists")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;

    let raw_hero = root
        .pointer("/hero/name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let hero_name = friendly_dota_hero(raw_hero);

    let mut has_aegis = false;
    if let Some(items_obj) = root.get("items").and_then(|v| v.as_object()) {
        for slot in items_obj.values() {
            if slot.get("name").and_then(|v| v.as_str()) == Some("item_aegis") {
                has_aegis = true;
                break;
            }
        }
    }

    Some(Dota2LiveState {
        hero_name,
        game_state,
        radiant_score,
        dire_score,
        player_team,
        win_team,
        kills,
        deaths,
        assists,
        has_aegis,
        updated_at: Instant::now(),
    })
}

fn friendly_dota_hero(raw: &str) -> String {
    let trimmed = raw.trim_start_matches("npc_dota_hero_");
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
