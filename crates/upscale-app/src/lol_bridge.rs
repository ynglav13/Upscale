use app_config::HighlightKind;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct LolHighlightEvent {
    pub event_id: i64,
    pub kind: HighlightKind,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct LolLiveState {
    pub champion_name: String,
    pub game_mode: String,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    #[allow(dead_code)]
    pub game_ended: bool,
    pub events: Vec<LolHighlightEvent>,
}

/// Polls Riot's official local Live Client Data API (`https://127.0.0.1:2999/liveclientdata/allgamedata`).
/// Should only be called on a background thread while `League of Legends.exe` is running.
pub fn fetch_live_state() -> Option<LolLiveState> {
    let client = reqwest::blocking::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_millis(700))
        .build()
        .ok()?;

    let resp = client
        .get("https://127.0.0.1:2999/liveclientdata/allgamedata")
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let root: Value = resp.json().ok()?;

    let active_name = root
        .pointer("/activePlayer/riotIdGameName")
        .and_then(|v| v.as_str())
        .or_else(|| root.pointer("/activePlayer/summonerName").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let active_riot_id = root
        .pointer("/activePlayer/riotId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut champion_name = String::new();
    let mut kills = 0i32;
    let mut deaths = 0i32;
    let mut assists = 0i32;

    if let Some(players) = root.get("allPlayers").and_then(|v| v.as_array()) {
        for p in players {
            let s_name = p.get("summonerName").and_then(|v| v.as_str()).unwrap_or("");
            let r_name = p.get("riotIdGameName").and_then(|v| v.as_str()).unwrap_or("");
            let r_id = p.get("riotId").and_then(|v| v.as_str()).unwrap_or("");
            let is_me = (!active_riot_id.is_empty() && r_id == active_riot_id)
                || (!active_name.is_empty() && (s_name == active_name || r_name == active_name));
            if is_me {
                champion_name = p
                    .get("championName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                kills = p.pointer("/scores/kills").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                deaths = p.pointer("/scores/deaths").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                assists = p.pointer("/scores/assists").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                break;
            }
        }
    }

    let raw_mode = root
        .pointer("/gameData/gameMode")
        .and_then(|v| v.as_str())
        .unwrap_or("CLASSIC");
    let game_mode = match raw_mode {
        "CLASSIC" => "Summoner's Rift".to_string(),
        "ARAM" => "ARAM".to_string(),
        "CHERRY" => "Arena".to_string(),
        "URF" | "ARURF" => "URF".to_string(),
        "TFT" => "TFT".to_string(),
        other => other.to_string(),
    };

    let mut game_ended = false;
    let mut events = Vec::new();
    if let Some(arr) = root.pointer("/events/Events").and_then(|v| v.as_array()) {
        for ev in arr {
            let ev_id = ev.get("EventID").and_then(|v| v.as_i64()).unwrap_or(-1);
            let ev_name = ev.get("EventName").and_then(|v| v.as_str()).unwrap_or("");
            let killer = ev.get("KillerName").and_then(|v| v.as_str()).unwrap_or("");
            let is_my_kill = !active_name.is_empty()
                && (killer == active_name
                    || (!active_riot_id.is_empty() && killer == active_riot_id));

            match ev_name {
                "GameEnd" => {
                    game_ended = true;
                }
                "ChampionKill" if is_my_kill => {
                    let victim = ev.get("VictimName").and_then(|v| v.as_str()).unwrap_or("");
                    let label = if victim.is_empty() {
                        "Kill".to_string()
                    } else {
                        format!("Kill · {}", victim)
                    };
                    events.push(LolHighlightEvent {
                        event_id: ev_id,
                        kind: HighlightKind::Kill,
                        label,
                    });
                }
                "Multikill" if is_my_kill => {
                    let streak = ev.get("KillStreak").and_then(|v| v.as_i64()).unwrap_or(2);
                    let (kind, label) = match streak {
                        5.. => (HighlightKind::Ace, "PENTAKILL".to_string()),
                        4 => (HighlightKind::MultiKill4, "Quadra Kill".to_string()),
                        3 => (HighlightKind::MultiKill3, "Triple Kill".to_string()),
                        _ => (HighlightKind::MultiKill2, "Double Kill".to_string()),
                    };
                    events.push(LolHighlightEvent {
                        event_id: ev_id,
                        kind,
                        label,
                    });
                }
                "BaronKill" if is_my_kill => {
                    events.push(LolHighlightEvent {
                        event_id: ev_id,
                        kind: HighlightKind::Clutch,
                        label: "Baron Nashor".to_string(),
                    });
                }
                "DragonKill" if is_my_kill => {
                    events.push(LolHighlightEvent {
                        event_id: ev_id,
                        kind: HighlightKind::Bookmark,
                        label: "Dragon".to_string(),
                    });
                }
                _ => {}
            }
        }
    }

    Some(LolLiveState {
        champion_name,
        game_mode,
        kills,
        deaths,
        assists,
        game_ended,
        events,
    })
}
