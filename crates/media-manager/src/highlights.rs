use app_config::{HighlightEventRecord, HighlightKind};
use riot_detector::models::{
    KillEventDto, MatchDetailsResponse, RoundResultDto, ValorantQueueMode, agent_display_name,
    map_display_name, weapon_display_name,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct AnalyzedMatch {
    pub map_name: String,
    pub game_mode: String,
    pub agent_name: String,
    pub score_display: String,
    pub won: Option<bool>,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub events: Vec<HighlightEventRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightClipRange {
    pub start_ms: i64,
    pub end_ms: i64,
    pub label: String,
    pub round_num: i32,
}

fn in_video_bounds(raw_offset: i64, video_duration_ms: i64) -> Option<i64> {
    if raw_offset < -2_500 {
        return None;
    }
    if video_duration_ms > 0 && raw_offset > video_duration_ms + 1_500 {
        return None;
    }
    Some(if video_duration_ms > 0 {
        raw_offset.clamp(0, video_duration_ms)
    } else {
        raw_offset.max(0)
    })
}

pub fn analyze_match_details(
    details: &MatchDetailsResponse,
    player_puuid: &str,
    recording_start_epoch_ms: i64,
    clock_skew_ms: i64,
    video_duration_ms: i64,
) -> AnalyzedMatch {
    analyze_match_details_with_t0(
        details,
        player_puuid,
        recording_start_epoch_ms,
        clock_skew_ms,
        video_duration_ms,
        None,
    )
}

pub fn analyze_match_details_with_t0(
    details: &MatchDetailsResponse,
    player_puuid: &str,
    recording_start_epoch_ms: i64,
    clock_skew_ms: i64,
    video_duration_ms: i64,
    exact_t0_epoch_ms: Option<i64>,
) -> AnalyzedMatch {
    let map_name = map_display_name(&details.match_info.map_id);
    let game_mode = ValorantQueueMode::from_queue_and_flow(
        &details.match_info.queue_id,
        &details.match_info.provisioning_flow_id,
    )
    .display_name()
    .to_string();

    let player = details
        .players
        .iter()
        .find(|p| p.subject == player_puuid);

    let agent_name = player
        .map(|p| agent_display_name(&p.character_id))
        .unwrap_or_else(|| "Unknown".to_string());
    let player_team = player.map(|p| p.team_id.as_str()).unwrap_or("");

    let mut player_teams = HashMap::<&str, &str>::new();
    let mut player_names = HashMap::<&str, String>::new();
    for p in &details.players {
        player_teams.insert(p.subject.as_str(), p.team_id.as_str());
        let label = if p.game_name.is_empty() {
            agent_display_name(&p.character_id)
        } else {
            format!("{} ({})", p.game_name, agent_display_name(&p.character_id))
        };
        player_names.insert(p.subject.as_str(), label);
    }

    let q_lower = details.match_info.queue_id.trim().to_ascii_lowercase();
    let is_ffa_dm = q_lower == "deathmatch" || details.teams.len() > 2;
    let is_tdm = q_lower == "hurm" || q_lower == "teamdeathmatch";
    let is_respawn_mode = is_ffa_dm || is_tdm || details.round_results.len() <= 1;

    let stats = player.and_then(|p| p.stats.as_ref());
    let kills = stats.map(|s| s.kills).unwrap_or(0);
    let deaths = stats.map(|s| s.deaths).unwrap_or(0);
    let assists = stats.map(|s| s.assists).unwrap_or(0);

    let ally_team = details.teams.iter().find(|t| t.team_id == player_team);
    let enemy_team = details.teams.iter().find(|t| t.team_id != player_team);

    let (score_display, won) = if is_ffa_dm {
        let mut sorted = details.players.clone();
        sorted.sort_by(|a, b| {
            let ak = a.stats.as_ref().map(|s| s.kills).unwrap_or(0);
            let bk = b.stats.as_ref().map(|s| s.kills).unwrap_or(0);
            let ascore = a.stats.as_ref().map(|s| s.score).unwrap_or(0);
            let bscore = b.stats.as_ref().map(|s| s.score).unwrap_or(0);
            bk.cmp(&ak).then_with(|| bscore.cmp(&ascore))
        });
        let rank = sorted
            .iter()
            .position(|p| p.subject == player_puuid)
            .map(|i| i + 1)
            .unwrap_or(1);
        (format!("#{} · {}K", rank, kills), Some(rank == 1))
    } else if is_tdm
        && let (Some(a), Some(e)) = (ally_team, enemy_team)
        && (a.num_points > 0 || e.num_points > 0)
    {
        (format!("{} - {}", a.num_points, e.num_points), Some(a.won))
    } else {
        let sc = match (ally_team, enemy_team) {
            (Some(a), Some(e)) => format!("{} - {}", a.rounds_won, e.rounds_won),
            _ => format!("{}K / {}D", kills, deaths),
        };
        let sc = if sc.is_empty() {
            format!("{}K / {}D", kills, deaths)
        } else {
            sc
        };
        (sc, ally_team.map(|a| a.won))
    };

    let game_start = details.match_info.game_start_millis;
    let effective_t0_epoch_ms = if let Some(t0) = exact_t0_epoch_ms {
        t0
    } else if !is_respawn_mode && game_start + clock_skew_ms < recording_start_epoch_ms - 15_000 {
        recording_start_epoch_ms + 7_000
    } else {
        game_start + clock_skew_ms
    };
    let to_bounded_offset = |game_time_ms: i64| -> Option<i64> {
        let abs_event = effective_t0_epoch_ms + game_time_ms;
        let raw_offset = abs_event - recording_start_epoch_ms;
        in_video_bounds(raw_offset, video_duration_ms)
    };

    let mut events = Vec::new();

    if is_respawn_mode {
        let mut all_kills: Vec<KillEventDto> = details
            .round_results
            .iter()
            .flat_map(collect_round_kills)
            .collect();
        if all_kills.is_empty() {
            all_kills = details.kills.clone();
        }
        all_kills.sort_by_key(|k| k.game_time);

        let mut streak_count = 0usize;
        let mut last_kill_time: Option<i64> = None;

        for k in &all_kills {
            if k.killer == player_puuid {
                let within_window = last_kill_time
                    .is_some_and(|prev| k.game_time >= prev && k.game_time - prev <= 7_000);
                streak_count = if within_window { streak_count + 1 } else { 1 };
                last_kill_time = Some(k.game_time);

                let (kind, title) = match streak_count {
                    1 => (HighlightKind::Kill, "1K"),
                    2 => (HighlightKind::MultiKill2, "2K Streak"),
                    3 => (HighlightKind::MultiKill3, "3K Streak"),
                    4 => (HighlightKind::MultiKill4, "4K Streak"),
                    _ => (HighlightKind::Ace, "5K Streak"),
                };

                if let Some(offset) = to_bounded_offset(k.game_time) {
                    let weapon = k
                        .finishing_damage
                        .as_ref()
                        .map(|d| weapon_display_name(&d.damage_item, &d.damage_type))
                        .unwrap_or_else(|| "Weapon".to_string());
                    let victim_label = player_names
                        .get(k.victim.as_str())
                        .cloned()
                        .unwrap_or_else(|| "Enemy".to_string());
                    events.push(HighlightEventRecord {
                        id: 0,
                        match_db_id: 0,
                        kind,
                        round_num: 1,
                        video_offset_ms: offset,
                        title: title.to_string(),
                        detail: format!("Eliminated {} with {}", victim_label, weapon),
                    });
                }
            } else if k.victim == player_puuid {
                streak_count = 0;
                last_kill_time = None;
                if let Some(offset) = to_bounded_offset(k.game_time) {
                    let killer_label = player_names
                        .get(k.killer.as_str())
                        .cloned()
                        .unwrap_or_else(|| "Enemy".to_string());
                    events.push(HighlightEventRecord {
                        id: 0,
                        match_db_id: 0,
                        kind: HighlightKind::Death,
                        round_num: 1,
                        video_offset_ms: offset,
                        title: "Death".to_string(),
                        detail: format!("Eliminated by {}", killer_label),
                    });
                }
            }
        }
    } else {
        let total_allies = player_teams
            .values()
            .filter(|t| **t == player_team)
            .count();
        let total_enemies = player_teams
            .values()
            .filter(|t| **t != player_team)
            .count();

        for round in &details.round_results {
            let mut round_kills = collect_round_kills(round);
            if round_kills.is_empty() {
                round_kills = details
                    .kills
                    .iter()
                    .filter(|k| k.round == round.round_num)
                    .cloned()
                    .collect();
                round_kills.sort_by_key(|k| k.game_time);
            }
            let round_num = round.round_num + 1;

            if let Some(first_kill) = round_kills.first() {
                let approx_round_start = (first_kill.game_time - first_kill.round_time).max(0);
                if let Some(offset) = to_bounded_offset(approx_round_start) {
                    events.push(HighlightEventRecord {
                        id: 0,
                        match_db_id: 0,
                        kind: HighlightKind::RoundStart,
                        round_num,
                        video_offset_ms: offset,
                        title: format!("Round {}", round_num),
                        detail: String::new(),
                    });
                }
            }

            let my_round_kill_count = round_kills
                .iter()
                .filter(|k| k.killer == player_puuid)
                .count();

            let round_kill_badge = match my_round_kill_count {
                0 | 1 => HighlightKind::Kill,
                2 => HighlightKind::MultiKill2,
                3 => HighlightKind::MultiKill3,
                4 => HighlightKind::MultiKill4,
                _ => HighlightKind::Ace,
            };

            let mut dead_allies = HashSet::<&str>::new();
            let mut dead_enemies = HashSet::<&str>::new();
            let mut clutch_enemies: Option<usize> = None;
            let mut clutch_trigger_time: Option<i64> = None;

            for k in &round_kills {
                if let Some(v_team) = player_teams.get(k.victim.as_str()) {
                    if *v_team == player_team {
                        dead_allies.insert(k.victim.as_str());
                    } else {
                        dead_enemies.insert(k.victim.as_str());
                    }
                }

                if clutch_enemies.is_none()
                    && !player_team.is_empty()
                    && !dead_allies.contains(player_puuid)
                    && total_allies > 1
                    && dead_allies.len() + 1 >= total_allies
                {
                    let alive_enemies = total_enemies.saturating_sub(dead_enemies.len());
                    if alive_enemies >= 2 && round.winning_team == player_team {
                        clutch_enemies = Some(alive_enemies);
                        clutch_trigger_time = Some(k.game_time);
                    }
                }

                if k.killer == player_puuid {
                    if let Some(offset) = to_bounded_offset(k.game_time) {
                        let weapon = k
                            .finishing_damage
                            .as_ref()
                            .map(|d| weapon_display_name(&d.damage_item, &d.damage_type))
                            .unwrap_or_else(|| "Weapon".to_string());
                        let victim_label = player_names
                            .get(k.victim.as_str())
                            .cloned()
                            .unwrap_or_else(|| "Enemy".to_string());

                        events.push(HighlightEventRecord {
                            id: 0,
                            match_db_id: 0,
                            kind: round_kill_badge,
                            round_num,
                            video_offset_ms: offset,
                            title: format!(
                                "{} · R{}",
                                round_kill_badge.display_badge(),
                                round_num
                            ),
                            detail: format!("Eliminated {} with {}", victim_label, weapon),
                        });
                    }
                } else if k.victim == player_puuid
                    && let Some(offset) = to_bounded_offset(k.game_time)
                {
                    let killer_label = player_names
                        .get(k.killer.as_str())
                        .cloned()
                        .unwrap_or_else(|| "Enemy".to_string());
                    events.push(HighlightEventRecord {
                        id: 0,
                        match_db_id: 0,
                        kind: HighlightKind::Death,
                        round_num,
                        video_offset_ms: offset,
                        title: format!("Death · R{}", round_num),
                        detail: format!("Eliminated by {}", killer_label),
                    });
                }
            }

            if let (Some(enemies), Some(t)) = (clutch_enemies, clutch_trigger_time)
                && let Some(offset) = to_bounded_offset(t)
            {
                events.push(HighlightEventRecord {
                    id: 0,
                    match_db_id: 0,
                    kind: HighlightKind::Clutch,
                    round_num,
                    video_offset_ms: offset,
                    title: format!("Clutch 1v{} · R{}", enemies, round_num),
                    detail: format!("Won 1v{} clutch in Round {}", enemies, round_num),
                });
            }
        }
    }

    events.sort_by_key(|e| e.video_offset_ms);

    AnalyzedMatch {
        map_name,
        game_mode,
        agent_name,
        score_display,
        won,
        kills,
        deaths,
        assists,
        events,
    }
}

fn collect_round_kills(round: &RoundResultDto) -> Vec<KillEventDto> {
    let mut kills = if !round.kills.is_empty() {
        round.kills.clone()
    } else {
        let mut out = Vec::new();
        for ps in &round.player_stats {
            out.extend(ps.kills.clone());
        }
        out
    };
    kills.sort_by_key(|k| k.game_time);
    kills
}

pub fn build_merged_highlight_ranges(
    events: &[HighlightEventRecord],
    lead_in_sec: f32,
    lead_out_sec: f32,
    merge_gap_sec: f32,
    video_duration_ms: i64,
) -> Vec<HighlightClipRange> {
    let lead_in_ms = (lead_in_sec.max(1.0) * 1000.0) as i64;
    let lead_out_ms = (lead_out_sec.max(1.0) * 1000.0) as i64;
    let merge_gap_ms = (merge_gap_sec.max(0.0) * 1000.0) as i64;

    let death_offsets: Vec<i64> = events
        .iter()
        .filter(|e| e.kind == HighlightKind::Death)
        .map(|e| e.video_offset_ms)
        .collect();

    let mut targets: Vec<&HighlightEventRecord> = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                HighlightKind::Kill
                    | HighlightKind::MultiKill2
                    | HighlightKind::MultiKill3
                    | HighlightKind::MultiKill4
                    | HighlightKind::Ace
            )
        })
        .collect();
    if targets.is_empty() {
        targets = events
            .iter()
            .filter(|e| e.kind == HighlightKind::Bookmark)
            .collect();
    }
    targets.sort_by_key(|e| e.video_offset_ms);

    let mut merged: Vec<HighlightClipRange> = Vec::new();
    let mut last_event_ms: Option<i64> = None;
    for ev in targets {
        let mut start = (ev.video_offset_ms - lead_in_ms).max(0);
        if let Some(prev_death) = death_offsets
            .iter()
            .copied()
            .filter(|&d| d >= start && d <= ev.video_offset_ms - 400)
            .max()
        {
            let after_respawn = (prev_death + 2_000).min((ev.video_offset_ms - 1_000).max(0));
            start = start.max(after_respawn);
        }

        let mut end = ev.video_offset_ms + lead_out_ms;
        if let Some(next_death) = death_offsets
            .iter()
            .copied()
            .filter(|&d| d >= ev.video_offset_ms && d <= end)
            .min()
        {
            end = end.min(next_death + 600);
        }
        if video_duration_ms > 0 {
            end = end.min(video_duration_ms);
        }
        if end <= start {
            continue;
        }

        let has_death_between = last_event_ms.is_some_and(|prev_ev| {
            death_offsets
                .iter()
                .any(|&d| d > prev_ev && d < ev.video_offset_ms)
        });

        if !has_death_between
            && let Some(last) = merged.last_mut()
            && start <= last.end_ms + merge_gap_ms
        {
            last.end_ms = last.end_ms.max(end);
            if ev.kind != HighlightKind::Kill {
                last.label = ev.title.clone();
            }
        } else {
            merged.push(HighlightClipRange {
                start_ms: start,
                end_ms: end,
                label: ev.title.clone(),
                round_num: ev.round_num,
            });
        }
        last_event_ms = Some(ev.video_offset_ms);
    }

    if merged.len() > 24 {
        merged.truncate(24);
    }

    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use riot_detector::models::{
        FinishingDamageDto, MatchInfoDto, MatchPlayerDto, MatchTeamDto, PlayerStatsDto,
        RoundPlayerStatDto,
    };

    fn make_player(puuid: &str, team: &str, name: &str, kills: i32) -> MatchPlayerDto {
        MatchPlayerDto {
            subject: puuid.to_string(),
            game_name: name.to_string(),
            tag_line: "VN".to_string(),
            team_id: team.to_string(),
            character_id: "add6443a-41bd-e414-f6ad-e58d267f4e95".to_string(),
            stats: Some(PlayerStatsDto {
                score: kills * 200,
                rounds_played: 2,
                kills,
                deaths: 1,
                assists: 0,
            }),
        }
    }

    fn make_kill(game_time: i64, round_time: i64, killer: &str, victim: &str) -> KillEventDto {
        KillEventDto {
            game_time,
            round_time,
            round: 0,
            killer: killer.to_string(),
            victim: victim.to_string(),
            assistants: vec![],
            finishing_damage: Some(FinishingDamageDto {
                damage_type: "Weapon".to_string(),
                damage_item: "9c82e19d-4575-0200-1a81-3eacf00cf872".to_string(),
            }),
        }
    }

    #[test]
    fn analyzes_ace_and_clutch_and_merges_clips() {
        let me = "me-puuid";
        let ally = "ally-puuid";
        let enemies = ["e1", "e2", "e3", "e4", "e5"];

        let mut players = vec![
            make_player(me, "Blue", "PlayerMe", 7),
            make_player(ally, "Blue", "Ally", 1),
        ];
        for e in enemies {
            players.push(make_player(e, "Red", e, 1));
        }

        let details = MatchDetailsResponse {
            match_info: MatchInfoDto {
                match_id: "match-1".to_string(),
                map_id: "/Game/Maps/Ascent/Ascent".to_string(),
                game_start_millis: 1_000_000,
                game_length_millis: 200_000,
                queue_id: "competitive".to_string(),
                provisioning_flow_id: "Matchmaking".to_string(),
                is_completed: true,
            },
            players,
            teams: vec![
                MatchTeamDto {
                    team_id: "Blue".to_string(),
                    won: true,
                    rounds_won: 13,
                    rounds_played: 20,
                    num_points: 0,
                },
                MatchTeamDto {
                    team_id: "Red".to_string(),
                    won: false,
                    rounds_won: 7,
                    rounds_played: 20,
                    num_points: 0,
                },
            ],
            round_results: vec![
                RoundResultDto {
                    round_num: 0,
                    winning_team: "Blue".to_string(),
                    round_result_code: "Elimination".to_string(),
                    plant_round_time: 0,
                    defuse_round_time: 0,
                    kills: vec![
                        make_kill(15_000, 5_000, "e1", ally),
                        make_kill(20_000, 10_000, me, "e1"),
                        make_kill(22_000, 12_000, me, "e2"),
                        make_kill(24_000, 14_000, me, "e3"),
                        make_kill(40_000, 30_000, me, "e4"),
                        make_kill(42_000, 32_000, me, "e5"),
                    ],
                    player_stats: vec![RoundPlayerStatDto {
                        subject: me.to_string(),
                        kills: vec![],
                    }],
                },
                RoundResultDto {
                    round_num: 1,
                    winning_team: "Red".to_string(),
                    round_result_code: "Elimination".to_string(),
                    plant_round_time: 0,
                    defuse_round_time: 0,
                    kills: vec![make_kill(80_000, 10_000, "e1", me)],
                    player_stats: vec![],
                },
            ],
            kills: vec![],
        };

        let analyzed = analyze_match_details(&details, me, 1_000_000, 0, 120_000);
        assert_eq!(analyzed.map_name, "Ascent");
        assert_eq!(analyzed.game_mode, "Competitive");
        assert_eq!(analyzed.score_display, "13 - 7");
        assert_eq!(analyzed.won, Some(true));

        let ace_kills: Vec<_> = analyzed
            .events
            .iter()
            .filter(|e| e.kind == HighlightKind::Ace)
            .collect();
        assert_eq!(ace_kills.len(), 5);
        assert_eq!(ace_kills[0].video_offset_ms, 20_000);

        let clutches: Vec<_> = analyzed
            .events
            .iter()
            .filter(|e| e.kind == HighlightKind::Clutch)
            .collect();
        assert_eq!(clutches.len(), 1);
        assert!(clutches[0].title.contains("1v5"));

        let deaths: Vec<_> = analyzed
            .events
            .iter()
            .filter(|e| e.kind == HighlightKind::Death)
            .collect();
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].video_offset_ms, 80_000);

        let ranges = build_merged_highlight_ranges(&analyzed.events, 5.0, 3.0, 6.0, 120_000);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].start_ms, 15_000);
        assert_eq!(ranges[0].end_ms, 27_000);
        assert_eq!(ranges[1].start_ms, 35_000);
        assert_eq!(ranges[1].end_ms, 45_000);
    }

    #[test]
    fn analyzes_deathmatch_streaks_and_skips_post_quit_deaths() {
        let me = "me-dm";
        let players = vec![
            make_player(me, me, "Me", 5),
            make_player("e1", "e1", "E1", 3),
            make_player("e2", "e2", "E2", 2),
        ];
        let teams = vec![
            MatchTeamDto {
                team_id: me.into(),
                won: false,
                rounds_won: 0,
                rounds_played: 1,
                num_points: 5,
            },
            MatchTeamDto {
                team_id: "e1".into(),
                won: false,
                rounds_won: 0,
                rounds_played: 1,
                num_points: 3,
            },
            MatchTeamDto {
                team_id: "e2".into(),
                won: false,
                rounds_won: 0,
                rounds_played: 1,
                num_points: 2,
            },
        ];

        let details = MatchDetailsResponse {
            match_info: MatchInfoDto {
                match_id: "dm-1".to_string(),
                map_id: "/Game/Maps/Rook/Rook".to_string(),
                game_start_millis: 1_000_000,
                game_length_millis: 450_000,
                queue_id: "deathmatch".to_string(),
                provisioning_flow_id: "Matchmaking".to_string(),
                is_completed: true,
            },
            players,
            teams,
            round_results: vec![],
            kills: vec![
                make_kill(60_000, 3_000, me, "e1"),
                make_kill(64_000, 7_000, me, "e2"),
                make_kill(68_000, 11_000, me, "e1"),
                make_kill(75_000, 18_000, "e1", me),
                make_kill(120_000, 63_000, me, "e2"),
                make_kill(335_000, 278_000, "e2", me),
            ],
        };

        let analyzed = analyze_match_details(&details, me, 1_000_000, 0, 254_000);
        assert_eq!(analyzed.map_name, "Corrode");
        assert_eq!(analyzed.score_display, "#1 · 5K");
        assert_eq!(analyzed.won, Some(true));
        assert!(analyzed.events.iter().all(|e| e.kind != HighlightKind::Ace));
        assert!(
            analyzed
                .events
                .iter()
                .any(|e| e.kind == HighlightKind::MultiKill3 && e.title == "3K Streak")
        );
        assert!(
            analyzed
                .events
                .iter()
                .any(|e| e.kind == HighlightKind::Kill && e.title == "1K")
        );
        let deaths: Vec<_> = analyzed
            .events
            .iter()
            .filter(|e| e.kind == HighlightKind::Death)
            .collect();
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].video_offset_ms, 75_000);
    }

    #[test]
    fn guarantees_non_empty_score_display_and_handles_zero_kills() {
        let me = "me-empty";
        let details = MatchDetailsResponse {
            match_info: MatchInfoDto {
                match_id: "dm-empty".to_string(),
                map_id: "/Game/Maps/Plummet/Plummet".to_string(),
                game_start_millis: 1_000_000,
                game_length_millis: 500_000,
                queue_id: "unrated".to_string(),
                provisioning_flow_id: "Matchmaking".to_string(),
                is_completed: true,
            },
            players: vec![make_player(me, "Blue", "Me", 0)],
            teams: vec![],
            round_results: vec![],
            kills: vec![],
        };

        let analyzed = analyze_match_details(&details, me, 1_000_000, 0, 87_000);
        assert_eq!(analyzed.map_name, "Summit");
        assert_eq!(analyzed.score_display, "0K / 1D");
        assert!(analyzed.events.is_empty());
        let ranges = build_merged_highlight_ranges(&analyzed.events, 5.0, 3.0, 6.0, 87_000);
        assert!(ranges.is_empty());
    }

    #[test]
    fn trims_death_scenes_before_and_after_kill() {
        let events = vec![
            HighlightEventRecord {
                id: 1,
                match_db_id: 1,
                kind: HighlightKind::Kill,
                round_num: 1,
                video_offset_ms: 70_800,
                title: "1K".to_string(),
                detail: String::new(),
            },
            HighlightEventRecord {
                id: 2,
                match_db_id: 1,
                kind: HighlightKind::Death,
                round_num: 1,
                video_offset_ms: 70_950,
                title: "Death".to_string(),
                detail: String::new(),
            },
            HighlightEventRecord {
                id: 3,
                match_db_id: 1,
                kind: HighlightKind::Death,
                round_num: 1,
                video_offset_ms: 107_000,
                title: "Death".to_string(),
                detail: String::new(),
            },
            HighlightEventRecord {
                id: 4,
                match_db_id: 1,
                kind: HighlightKind::Kill,
                round_num: 1,
                video_offset_ms: 111_000,
                title: "1K".to_string(),
                detail: String::new(),
            },
        ];
        let ranges = build_merged_highlight_ranges(&events, 5.0, 3.0, 6.0, 126_000);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].start_ms, 65_800);
        assert_eq!(ranges[0].end_ms, 71_550);
        assert_eq!(ranges[1].start_ms, 109_000);
        assert_eq!(ranges[1].end_ms, 114_000);
    }
}
