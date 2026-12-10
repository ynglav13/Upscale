use anyhow::Result;
use chrono::{DateTime, NaiveDateTime, Utc};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValorantLogInfo {
    pub client_version: Option<String>,
    pub glz_base_url: Option<String>,
    pub pd_base_url: Option<String>,
    pub puuid: Option<String>,
    pub last_loop_state: Option<String>,
    pub last_core_match_id: Option<String>,
    pub last_map_raw: Option<String>,
    pub last_map_url: Option<String>,
    pub log_closed: bool,
}

pub fn default_shooter_log_path() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(local)
        .join("VALORANT")
        .join("Saved")
        .join("Logs")
        .join("ShooterGame.log")
}

pub fn is_shooter_log_fresh(path: &Path, max_age_secs: u64) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() <= max_age_secs)
}

pub fn read_shooter_log_info(path: &Path) -> Result<ValorantLogInfo> {
    if !path.exists() {
        return Ok(ValorantLogInfo::default());
    }
    let mut info = read_single_shooter_log(path)?;

    if (info.pd_base_url.is_none()
        || info.glz_base_url.is_none()
        || info.client_version.is_none()
        || info.puuid.is_none())
        && let Some(dir) = path.parent()
    {
        let mut backups: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let p = entry.path();
                let name = p.file_name()?.to_str()?;
                if name.starts_with("ShooterGame-backup-") && name.ends_with(".log") {
                    let modified = entry.metadata().ok()?.modified().ok()?;
                    Some((modified, p))
                } else {
                    None
                }
            })
            .collect();
        backups.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, backup_path) in backups.into_iter().take(2) {
            if let Ok(b_info) = read_single_shooter_log(&backup_path) {
                if info.pd_base_url.is_none() {
                    info.pd_base_url = b_info.pd_base_url;
                }
                if info.glz_base_url.is_none() {
                    info.glz_base_url = b_info.glz_base_url;
                }
                if info.client_version.is_none() {
                    info.client_version = b_info.client_version;
                }
                if info.puuid.is_none() {
                    info.puuid = b_info.puuid;
                }
                if info.pd_base_url.is_some()
                    && info.glz_base_url.is_some()
                    && info.client_version.is_some()
                    && info.puuid.is_some()
                {
                    break;
                }
            }
        }
    }

    Ok(info)
}

pub fn find_match_t0_epoch_ms(
    log_path: &Path,
    match_id: &str,
    round1_barrier_drop_game_time_ms: Option<i64>,
    round0_barrier_drop_game_time_ms: Option<i64>,
    buy_phase0_ms: i64,
) -> Option<i64> {
    let barriers = [round0_barrier_drop_game_time_ms, round1_barrier_drop_game_time_ms];
    find_match_t0_from_rounds(log_path, match_id, &barriers, buy_phase0_ms, false, &[])
}

pub fn find_match_t0_from_rounds(
    log_path: &Path,
    match_id: &str,
    round_barriers_game_time_ms: &[Option<i64>],
    buy_phase0_ms: i64,
    is_respawn_mode: bool,
    player_death_game_times_ms: &[i64],
) -> Option<i64> {
    if match_id.is_empty() || match_id.starts_with("local_") {
        return None;
    }
    let mut candidates = Vec::new();
    if log_path.exists() {
        candidates.push(log_path.to_path_buf());
    }
    if let Some(dir) = log_path.parent() {
        let mut backups: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let p = entry.path();
                let name = p.file_name()?.to_str()?;
                if name.starts_with("ShooterGame-backup-") && name.ends_with(".log") {
                    let modified = entry.metadata().ok()?.modified().ok()?;
                    Some((modified, p))
                } else {
                    None
                }
            })
            .collect();
        backups.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, p) in backups.into_iter().take(2) {
            candidates.push(p);
        }
    }

    for path in candidates {
        let Ok(file) = OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&path) else {
            continue;
        };
        if let Some(t0) = find_t0_in_reader(
            BufReader::new(file),
            match_id,
            round_barriers_game_time_ms,
            buy_phase0_ms,
            is_respawn_mode,
            player_death_game_times_ms,
        ) {
            return Some(t0);
        }
    }
    None
}

pub fn find_t0_in_text(
    text: &str,
    match_id: &str,
    round1_barrier_drop_game_time_ms: Option<i64>,
    round0_barrier_drop_game_time_ms: Option<i64>,
    buy_phase0_ms: i64,
) -> Option<i64> {
    let barriers = [round0_barrier_drop_game_time_ms, round1_barrier_drop_game_time_ms];
    find_t0_in_reader(
        std::io::Cursor::new(text.as_bytes()),
        match_id,
        &barriers,
        buy_phase0_ms,
        false,
        &[],
    )
}

pub fn find_t0_in_text_rounds(
    text: &str,
    match_id: &str,
    round_barriers_game_time_ms: &[Option<i64>],
    buy_phase0_ms: i64,
    is_respawn_mode: bool,
    player_death_game_times_ms: &[i64],
) -> Option<i64> {
    find_t0_in_reader(
        std::io::Cursor::new(text.as_bytes()),
        match_id,
        round_barriers_game_time_ms,
        buy_phase0_ms,
        is_respawn_mode,
        player_death_game_times_ms,
    )
}

fn match_respawns_to_deaths(respawns: &[i64], deaths_gt: &[i64]) -> Option<i64> {
    if respawns.len() < 2 || deaths_gt.is_empty() {
        return None;
    }
    let post_initial_respawns = &respawns[1..];
    if deaths_gt.len() == 1 {
        return Some((post_initial_respawns[0] - 1_500) - deaths_gt[0]);
    }

    let mut best_t0: Option<i64> = None;
    let mut best_score = 0usize;

    for &r_ts in post_initial_respawns {
        for &d_gt in deaths_gt.iter().take(4) {
            let candidate_t0 = (r_ts - 1_500) - d_gt;
            let mut matched_t0s = Vec::new();
            for &dg in deaths_gt {
                let expected_respawn = candidate_t0 + dg + 1_500;
                if let Some(&nearest) = post_initial_respawns
                    .iter()
                    .min_by_key(|&&rt| (rt - expected_respawn).abs())
                    && (nearest - expected_respawn).abs() <= 900
                {
                    matched_t0s.push((nearest - 1_500) - dg);
                }
            }
            if matched_t0s.len() > best_score {
                best_score = matched_t0s.len();
                matched_t0s.sort_unstable();
                best_t0 = Some(matched_t0s[matched_t0s.len() / 2]);
            }
        }
    }

    if best_score >= 2 {
        best_t0
    } else {
        None
    }
}

fn parse_gameplay_started_server_ms(line: &str) -> Option<(i64, i64)> {
    if !line.contains("Gameplay started at local time") {
        return None;
    }
    let ts = parse_ue_log_timestamp_ms(line)?;
    let idx = line.find("(server time ")?;
    let rest = &line[idx + "(server time ".len()..];
    let end = rest.find(')')?;
    let sec: f64 = rest[..end].trim().parse().ok()?;
    Some((ts, (sec * 1000.0).round() as i64))
}

fn find_t0_in_reader<R: BufRead>(
    reader: R,
    match_id: &str,
    round_barriers_game_time_ms: &[Option<i64>],
    buy_phase0_ms: i64,
    is_respawn_mode: bool,
    player_death_game_times_ms: &[i64],
) -> Option<i64> {
    let mut load_done_ms: Option<i64> = None;
    let mut r1_buy_start_ms: Option<i64> = None;
    let mut barrier_drops: Vec<i64> = Vec::new();
    let mut respawn_gameplay_t0: Option<i64> = None;
    let mut respawns: Vec<i64> = Vec::new();

    for line in reader.lines() {
        let Ok(line) = line else {
            continue;
        };
        if load_done_ms.is_none() {
            if line.contains("Match Load Times") && line.contains(match_id) {
                load_done_ms = parse_ue_log_timestamp_ms(&line);
            }
            continue;
        }
        if line.contains("Loopstate changed from INGAME to ") {
            break;
        }
        if let Some((ts, server_ms)) = parse_gameplay_started_server_ms(&line)
            && server_ms > 5_000
        {
            if is_respawn_mode {
                if respawn_gameplay_t0.is_none() {
                    respawn_gameplay_t0 = Some(ts - server_ms);
                }
            } else {
                barrier_drops.push(ts);
            }
        }
        if is_respawn_mode
            && line.contains("ClientRestart_Implementation('")
            && !line.contains("DefaultPawn")
            && let Some(ts) = parse_ue_log_timestamp_ms(&line)
            && respawns.last().is_none_or(|&prev| ts - prev >= 2_000)
        {
            respawns.push(ts);
        }
        if r1_buy_start_ms.is_none()
            && line.contains("AcknowledgePossession('")
            && !line.contains("DefaultPawn")
            && let (Some(ld), Some(ts)) = (load_done_ms, parse_ue_log_timestamp_ms(&line))
            && ts >= ld + 15_000
        {
            r1_buy_start_ms = Some(ts);
        }
    }

    if is_respawn_mode {
        if let Some(t0) = match_respawns_to_deaths(&respawns, player_death_game_times_ms) {
            return Some(t0);
        }
        if let Some(t0) = respawn_gameplay_t0 {
            return Some(t0);
        }
    }

    for (idx, drop_ts) in barrier_drops.iter().enumerate() {
        if let Some(Some(barrier_gt)) = round_barriers_game_time_ms.get(idx) {
            return Some(drop_ts - barrier_gt);
        }
    }

    let r1_barrier = round_barriers_game_time_ms.get(1).copied().flatten();
    if let (Some(r1_ts), Some(r1_b)) = (r1_buy_start_ms, r1_barrier) {
        return Some(r1_ts + 30_000 - r1_b);
    }
    let r0_barrier = round_barriers_game_time_ms.first().copied().flatten();
    if let (Some(ld_ts), Some(r0_b)) = (load_done_ms, r0_barrier) {
        return Some(ld_ts + buy_phase0_ms - r0_b);
    }
    None
}

fn parse_ue_log_timestamp_ms(line: &str) -> Option<i64> {
    let after_bracket = line.strip_prefix('[')?;
    let end = after_bracket.find(']')?;
    let ts_str = &after_bracket[..end];
    let naive = NaiveDateTime::parse_from_str(ts_str, "%Y.%m.%d-%H.%M.%S:%3f").ok()?;
    Some(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc).timestamp_millis())
}

fn read_single_shooter_log(path: &Path) -> Result<ValorantLogInfo> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1 | 2 | 4)
        .open(path)?;
    let reader = BufReader::new(file);
    let mut info = ValorantLogInfo::default();

    for line in reader.lines() {
        let Ok(line) = line else {
            continue;
        };
        parse_log_line(&line, &mut info);
    }

    Ok(info)
}

pub fn parse_log_text(text: &str) -> ValorantLogInfo {
    let mut info = ValorantLogInfo::default();
    for line in text.lines() {
        parse_log_line(line, &mut info);
    }
    info
}

fn parse_log_line(line: &str, info: &mut ValorantLogInfo) {
    if line.contains("Log file closed,") {
        info.log_closed = true;
    }

    if let Some(idx) = line.find("CI server version:") {
        let ver = line[idx + "CI server version:".len()..].trim();
        if !ver.is_empty() {
            info.client_version = Some(ver.to_string());
        }
    }

    if let Some(url) = extract_https_base(line, "https://glz-") {
        info.glz_base_url = Some(url);
    }
    if let Some(url) = extract_https_base(line, "https://pd.") {
        info.pd_base_url = Some(url);
    }

    if info.puuid.is_none()
        && let Some(puuid) = extract_puuid_from_url(line)
    {
        info.puuid = Some(puuid);
    }

    if let Some(idx) = line.find("Loopstate changed from ") {
        let rest = &line[idx + "Loopstate changed from ".len()..];
        if let Some((_, to_part)) = rest.split_once(" to ") {
            let state = to_part.trim();
            if !state.is_empty() {
                info.last_loop_state = Some(state.to_string());
                if state == "MENUS" || state == "INVALID" {
                    info.last_core_match_id = None;
                    info.last_map_raw = None;
                    info.last_map_url = None;
                }
            }
        }
    }

    if let Some(match_id) = extract_uuid_after(line, "/core-game/v1/matches/") {
        info.last_core_match_id = Some(match_id);
    }

    if let Some(idx) = line.find("LogMapLoadModel: Update: [Map Name: ") {
        let rest = &line[idx + "LogMapLoadModel: Update: [Map Name: ".len()..];
        if let Some(end) = rest.find(" |") {
            let map_name = rest[..end].trim();
            if map_name == "MainMenuV2" {
                info.last_map_raw = None;
                info.last_map_url = None;
            } else if map_name != "Init" && !map_name.is_empty() {
                info.last_map_raw = Some(map_name.to_string());
                if let Some(url_idx) = rest.find("[URL: ") {
                    let url_rest = &rest[url_idx + "[URL: ".len()..];
                    if let Some(url_end) = url_rest.find(']') {
                        info.last_map_url = Some(url_rest[..url_end].to_string());
                    }
                }
            }
        }
    }
}

fn extract_https_base(line: &str, prefix: &str) -> Option<String> {
    let start = line.find(prefix)?;
    let rest = &line[start..];
    let after_scheme = &rest["https://".len()..];
    let end = after_scheme
        .find(['/', ' ', ']', '"', '?'])
        .unwrap_or(after_scheme.len());
    let host = &after_scheme[..end];
    if host.contains("pvp.net") {
        Some(format!("https://{}", host))
    } else {
        None
    }
}

fn extract_puuid_from_url(line: &str) -> Option<String> {
    for marker in ["/players/", "/sessions/"] {
        if let Some(token) = extract_uuid_after(line, marker) {
            return Some(token);
        }
    }
    None
}

fn extract_uuid_after(line: &str, marker: &str) -> Option<String> {
    let idx = line.find(marker)?;
    let candidate = &line[idx + marker.len()..];
    let token: String = candidate
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
        .collect();
    if token.len() == 36 && token.chars().filter(|c| *c == '-').count() == 4 {
        Some(token)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sample_shooter_log() {
        let sample = "\
[2026.12.06-07.47.02:305][  0]LogShooter: Display: CI server version: release-13.11-shipping-8-6022148
[2026.12.06-07.47.07:760][ 50]LogPlatformCommon: Platform HTTP Query End. QueryName: [playerLoadoutUpdate], URL [GET https://pd.ap.a.pvp.net/personalization/v3/players/34efeba2-0681-5fb8-b4ad-264e2f8aead9/playerloadout]
[2026.12.06-07.47.08:018][ 58]LogPlatformCommon: Platform HTTP Query End. QueryName: [Session_ReConnect], URL [GET https://glz-ap-1.ap.a.pvp.net/session/v1/sessions/34efeba2-0681-5fb8-b4ad-264e2f8aead9/reconnect]";

        let info = parse_log_text(sample);
        assert_eq!(
            info.client_version.as_deref(),
            Some("release-13.11-shipping-8-6022148")
        );
        assert_eq!(
            info.pd_base_url.as_deref(),
            Some("https://pd.ap.a.pvp.net")
        );
        assert_eq!(
            info.glz_base_url.as_deref(),
            Some("https://glz-ap-1.ap.a.pvp.net")
        );
        assert_eq!(
            info.puuid.as_deref(),
            Some("34efeba2-0681-5fb8-b4ad-264e2f8aead9")
        );
    }

    #[test]
    fn parse_live_match_transitions_in_shooter_log() {
        let in_match = "\
[2026.12.07-15.34.57:969][ 86]LogPlatformSessionManager: Loopstate changed from INVALID to MENUS
[2026.12.07-15.35.58:655][543]LogPlatformSessionManager: Loopstate changed from MENUS to INGAME
[2026.12.07-15.35.59:015][595]LogPlatformCommon: Platform HTTP Query End. QueryName: [CoreGame_FetchMatch], URL [GET https://glz-ap-1.ap.a.pvp.net/core-game/v1/matches/99810ebe-b40a-405b-8c21-9985547041df]
[2026.12.07-15.36.11:347][  4]LogMapLoadModel: Update: [Map Name: Plummet | Changed: FALSE] [Local World: TRUE | Changed: TRUE] [URL: 151.106.248.1:7012/Game/Maps/Plummet/Plummet?game=/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C]";

        let info = parse_log_text(in_match);
        assert_eq!(info.last_loop_state.as_deref(), Some("INGAME"));
        assert_eq!(
            info.last_core_match_id.as_deref(),
            Some("99810ebe-b40a-405b-8c21-9985547041df")
        );
        assert_eq!(info.last_map_raw.as_deref(), Some("Plummet"));
        assert!(
            info.last_map_url
                .as_deref()
                .is_some_and(|u| u.contains("DeathmatchGameMode"))
        );

        let returned = format!(
            "{}\n[2026.12.07-15.37.58:133][345]LogPlatformSessionManager: Loopstate changed from INGAME to MENUS\n",
            in_match
        );
        let ended_info = parse_log_text(&returned);
        assert_eq!(ended_info.last_loop_state.as_deref(), Some("MENUS"));
        assert_eq!(ended_info.last_core_match_id, None);
        assert_eq!(ended_info.last_map_raw, None);
    }

    #[test]
    fn computes_exact_competitive_t0_from_shooter_log() {
        let log = "\
[2026.12.09-12.55.34:284][135]LogPlatformSessionManager: Loopstate changed from PREGAME to INGAME
[2026.12.09-12.55.51:920][302]LogLoadTimeMetrics: Display: [Match Load Times] MatchId: d5bf7909-25e0-43c7-85af-ea7d3a49e57e, LoadingScreenTime: 17.64
[2026.12.09-12.55.51:928][302]LogPlayerController: Warning: [77476] AcknowledgePossession('Phoenix_PC_C_2147002775')
[2026.12.09-12.57.22:250][583]LogPlayerController: Warning: [77476] AcknowledgePossession('Phoenix_PC_C_2147002775')
";
        let t0 = find_t0_in_text(
            log,
            "d5bf7909-25e0-43c7-85af-ea7d3a49e57e",
            Some(130_657),
            Some(55_069),
            45_000,
        )
        .unwrap();
        let expected_r1_buy = parse_ue_log_timestamp_ms("[2026.12.09-12.57.22:250][583]").unwrap();
        assert_eq!(t0, expected_r1_buy + 30_000 - 130_657);
    }

    #[test]
    fn computes_exact_t0_from_gameplay_started_for_rounds_and_tdm() {
        let comp_log = "\
[2026.12.09-12.22.34:658][528]LogLoadTimeMetrics: Display: [Match Load Times] MatchId: 09adc2fb-e32a-44ec-bc99-8b181574c98b, LoadingScreenTime: 16.77
[2026.12.09-12.23.19:386][417]LogShooterGameState: Warning: Gameplay started at local time 45.062500 (server time 45.292187)
[2026.12.09-12.23.57:297][630]LogShooterGameState: Warning: Gameplay started at local time 0.070312 (server time 0.000000)
[2026.12.09-12.24.27:100][846]LogShooterGameState: Warning: Gameplay started at local time 30.015625 (server time 30.292187)
";
        let barriers = [None, Some(125_000)];
        let comp_t0 = find_t0_in_text_rounds(
            comp_log,
            "09adc2fb-e32a-44ec-bc99-8b181574c98b",
            &barriers,
            45_000,
            false,
            &[],
        )
        .unwrap();
        let expected_r1_drop = parse_ue_log_timestamp_ms("[2026.12.09-12.24.27:100][846]").unwrap();
        assert_eq!(comp_t0, expected_r1_drop - 125_000);

        let tdm_log = "\
[2026.12.09-15.42.48:461][ 94]LogLoadTimeMetrics: Display: [Match Load Times] MatchId: ce73ba9b-0f19-4ab6-a3ce-0df33b1ac057, LoadingScreenTime: 15.35
[2026.12.09-15.43.08:104][ 55]LogShooterGameState: Warning: Gameplay started at local time 20.093750 (server time 20.292187)
";
        let tdm_t0 = find_t0_in_text_rounds(
            tdm_log,
            "ce73ba9b-0f19-4ab6-a3ce-0df33b1ac057",
            &[],
            45_000,
            true,
            &[],
        )
        .unwrap();
        let expected_tdm_start = parse_ue_log_timestamp_ms("[2026.12.09-15.43.08:104][ 55]").unwrap();
        assert_eq!(tdm_t0, expected_tdm_start - 20_292);

        let dm_log = "\
[2026.12.10-07.16.08:756][879]LogLoadTimeMetrics: Display: [Match Load Times] MatchId: 593b4dbb-069e-4414-83f5-f61ff292e3ac, LoadingScreenTime: 10.81
[2026.12.10-07.16.32:634][263]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Killjoy_PC_C_2147279801')
[2026.12.10-07.16.53:303][774]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Killjoy_PC_C_2147279801')
[2026.12.10-07.17.08:950][743]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Killjoy_PC_C_2147279801')
[2026.12.10-07.17.13:500][898]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Killjoy_PC_C_2147279801')
";
        let dm_deaths = [58_370, 74_020, 78_570];
        let dm_t0 = find_t0_in_text_rounds(
            dm_log,
            "593b4dbb-069e-4414-83f5-f61ff292e3ac",
            &[],
            45_000,
            true,
            &dm_deaths,
        )
        .unwrap();
        let expected_r1 = parse_ue_log_timestamp_ms("[2026.12.10-07.16.53:303][774]").unwrap();
        assert!((dm_t0 - (expected_r1 - 1_500 - 58_370)).abs() <= 20);

        let dm_with_gameplay_log = "\
[2026.12.10-10.51.56:448][823]LogLoadTimeMetrics: Display: [Match Load Times] MatchId: c23e4663-b348-4d58-8ce2-fc26dec11ccd, LoadingScreenTime: 13.31
[2026.12.10-10.51.56:599][824]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Sprinter_PC_C_2147406542')
[2026.12.10-10.51.56:952][826]LogShooterGameState: Warning: Gameplay started at local time 0.687500 (server time 10.300000)
[2026.12.10-10.52.11:400][259]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Sprinter_PC_C_2147406542')
[2026.12.10-10.52.21:319][ 16]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Sprinter_PC_C_2147406542')
[2026.12.10-10.52.35:662][728]LogPlayerController: Warning: [77476] ClientRestart_Implementation('Sprinter_PC_C_2147406542')
";
        let dm2_deaths = [36_865, 51_202];
        let dm2_t0 = find_t0_in_text_rounds(
            dm_with_gameplay_log,
            "c23e4663-b348-4d58-8ce2-fc26dec11ccd",
            &[],
            45_000,
            true,
            &dm2_deaths,
        )
        .unwrap();
        let expected_d0 = parse_ue_log_timestamp_ms("[2026.12.10-10.52.21:319][ 16]").unwrap();
        assert!((dm2_t0 - (expected_d0 - 1_500 - 36_865)).abs() <= 20);
    }
}
