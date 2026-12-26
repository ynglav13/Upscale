use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const CS2_GSI_PORT: u16 = 34789;
const CS2_CFG_NAME: &str = "gamestate_integration_upscale.cfg";

#[derive(Debug, Clone)]
pub struct Cs2LiveState {
    pub map_name: String,
    pub mode: String,
    pub phase: String, // "warmup" | "live" | "intermission" | "gameover"
    pub round: i32,
    pub score_ct: i32,
    pub score_t: i32,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub round_kills: i32,
    pub round_killhs: i32,
    pub updated_at: Instant,
}

/// Locates CS2's `game/csgo/cfg` directory via Steam `libraryfolders.vdf` and writes the official
/// Valve Game State Integration config file (100% VAC-safe, zero game modifications).
pub fn ensure_cs2_gsi_config_installed() -> Option<PathBuf> {
    let cfg_dir = find_cs2_cfg_dir()?;
    let cfg_path = cfg_dir.join(CS2_CFG_NAME);
    let content = format!(
        r#""Upscale GSI v1"
{{
    "uri" "http://127.0.0.1:{port}"
    "timeout" "5.0"
    "buffer" "0.1"
    "throttle" "0.2"
    "heartbeat" "15.0"
    "data"
    {{
        "provider" "1"
        "map" "1"
        "round" "1"
        "player_id" "1"
        "player_state" "1"
        "player_match_stats" "1"
    }}
}}
"#,
        port = CS2_GSI_PORT
    );
    if std::fs::read_to_string(&cfg_path).ok().as_deref() != Some(content.as_str()) {
        let _ = std::fs::write(&cfg_path, content);
        log::info!("Installed CS2 Valve GSI config at {}", cfg_path.display());
    }
    Some(cfg_path)
}

fn find_cs2_cfg_dir() -> Option<PathBuf> {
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
        let candidate = root
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive")
            .join("game")
            .join("csgo")
            .join("cfg");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Spawns an ultra-lightweight blocking HTTP listener on `127.0.0.1:34789` (0% CPU while idle)
/// that updates `shared` whenever CS2 POSTs a GSI JSON payload.
pub fn spawn_cs2_gsi_server(shared: Arc<Mutex<Option<Cs2LiveState>>>) {
    std::thread::Builder::new()
        .name("upscale-cs2-gsi".into())
        .spawn(move || {
            let Ok(listener) = TcpListener::bind(("127.0.0.1", CS2_GSI_PORT)) else {
                log::warn!("CS2 GSI port {} already in use", CS2_GSI_PORT);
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

                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");

                if let Some(h_end) = header_end
                    && let Ok(root) = serde_json::from_slice::<Value>(&buf[h_end..])
                    && let Some(state) = parse_cs2_payload(&root)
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

fn parse_cs2_payload(root: &Value) -> Option<Cs2LiveState> {
    let map = root.get("map")?;
    let raw_map = map.get("name").and_then(|v| v.as_str()).unwrap_or("");
    if raw_map.is_empty() {
        return None;
    }
    let map_name = friendly_cs2_map(raw_map);
    let raw_mode = map.get("mode").and_then(|v| v.as_str()).unwrap_or("competitive");
    let mode = match raw_mode {
        "competitive" => "Competitive".to_string(),
        "scrimcomp2v2" => "Wingman".to_string(),
        "deathmatch" => "Deathmatch".to_string(),
        "casual" => "Casual".to_string(),
        other => other.to_string(),
    };
    let phase = map
        .get("phase")
        .and_then(|v| v.as_str())
        .unwrap_or("live")
        .to_string();
    let round = map.get("round").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let score_ct = map.pointer("/team_ct/score").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let score_t = map.pointer("/team_t/score").and_then(|v| v.as_i64()).unwrap_or(0) as i32;

    // Only read local player stats (provider.steamid == player.steamid, not spectated teammates)
    let provider_id = root.pointer("/provider/steamid").and_then(|v| v.as_str()).unwrap_or("");
    let player_id = root.pointer("/player/steamid").and_then(|v| v.as_str()).unwrap_or("");
    let is_local = !provider_id.is_empty() && provider_id == player_id;

    let (kills, deaths, assists, round_kills, round_killhs) = if is_local {
        (
            root.pointer("/player/match_stats/kills").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            root.pointer("/player/match_stats/deaths").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            root.pointer("/player/match_stats/assists").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            root.pointer("/player/state/round_kills").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            root.pointer("/player/state/round_killhs").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        )
    } else {
        (0, 0, 0, 0, 0)
    };

    Some(Cs2LiveState {
        map_name,
        mode,
        phase,
        round,
        score_ct,
        score_t,
        kills,
        deaths,
        assists,
        round_kills,
        round_killhs,
        updated_at: Instant::now(),
    })
}

fn friendly_cs2_map(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "de_mirage" => "Mirage".to_string(),
        "de_inferno" => "Inferno".to_string(),
        "de_dust2" => "Dust II".to_string(),
        "de_ancient" => "Ancient".to_string(),
        "de_anubis" => "Anubis".to_string(),
        "de_nuke" => "Nuke".to_string(),
        "de_overpass" => "Overpass".to_string(),
        "de_vertigo" => "Vertigo".to_string(),
        "de_train" => "Train".to_string(),
        "cs_office" => "Office".to_string(),
        "cs_italy" => "Italy".to_string(),
        other => {
            let cleaned = other
                .trim_start_matches("de_")
                .trim_start_matches("cs_")
                .replace('_', " ");
            if cleaned.is_empty() {
                other.to_string()
            } else {
                let mut chars = cleaned.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => other.to_string(),
                }
            }
        }
    }
}

#[allow(dead_code)]
pub fn cs2_cfg_exists(path: &Path) -> bool {
    path.is_file()
}
