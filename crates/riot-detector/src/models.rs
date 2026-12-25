use app_config::EnabledGameModes;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionLoopState {
    Offline,
    ClientIdle,
    Menus,
    Pregame,
    InGame,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValorantQueueMode {
    Competitive,
    Premier,
    Unrated,
    Swiftplay,
    SpikeRush,
    Deathmatch,
    TeamDeathmatch,
    Custom,
    ShootingRange,
    Other(String),
}

impl ValorantQueueMode {
    pub fn from_queue_and_flow(queue_id: &str, flow: &str) -> Self {
        let q = queue_id.trim().to_ascii_lowercase();
        let f = flow.trim().to_ascii_lowercase();
        if f.contains("shootingrange") || q == "shootingrange" {
            return Self::ShootingRange;
        }
        if f.contains("custom") || q == "custom" {
            return Self::Custom;
        }
        match q.as_str() {
            "competitive" => Self::Competitive,
            "premier" => Self::Premier,
            "unrated" => Self::Unrated,
            "swiftplay" => Self::Swiftplay,
            "spikerush" => Self::SpikeRush,
            "deathmatch" => Self::Deathmatch,
            "hurm" | "teamdeathmatch" => Self::TeamDeathmatch,
            "" => Self::Custom,
            _ => Self::Other(queue_id.to_string()),
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::Competitive => "Competitive",
            Self::Premier => "Premier",
            Self::Unrated => "Unrated",
            Self::Swiftplay => "Swiftplay",
            Self::SpikeRush => "Spike Rush",
            Self::Deathmatch => "Deathmatch",
            Self::TeamDeathmatch => "Team Deathmatch",
            Self::Custom => "Custom",
            Self::ShootingRange => "Shooting Range",
            Self::Other(s) => s.as_str(),
        }
    }

    pub fn is_enabled(&self, cfg: &EnabledGameModes) -> bool {
        match self {
            Self::Competitive => cfg.competitive,
            Self::Premier => cfg.premier,
            Self::Unrated => cfg.unrated,
            Self::Swiftplay => cfg.swiftplay,
            Self::SpikeRush => cfg.spike_rush,
            Self::Deathmatch => cfg.deathmatch,
            Self::TeamDeathmatch => cfg.team_deathmatch,
            Self::Custom => cfg.custom,
            Self::ShootingRange => cfg.shooting_range,
            Self::Other(_) => cfg.unrated,
        }
    }

    pub fn from_game_mode_url(url: &str) -> Option<Self> {
        let lower = url.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower.contains("shootingrange") || lower.contains("poveglia") {
            Some(Self::ShootingRange)
        } else if lower.contains("hurm") || lower.contains("teamdeathmatch") {
            Some(Self::TeamDeathmatch)
        } else if lower.contains("deathmatch") {
            Some(Self::Deathmatch)
        } else if lower.contains("quickbomb") || lower.contains("spikerush") {
            Some(Self::SpikeRush)
        } else if lower.contains("swiftplay") {
            Some(Self::Swiftplay)
        } else {
            None
        }
    }
}

pub fn map_display_name(map_id: &str) -> String {
    let lower = map_id.to_ascii_lowercase();
    if lower.contains("ascent") {
        "Ascent".to_string()
    } else if lower.contains("duality") || lower.contains("bind") {
        "Bind".to_string()
    } else if lower.contains("triad") || lower.contains("haven") {
        "Haven".to_string()
    } else if lower.contains("bonsai") || lower.contains("split") {
        "Split".to_string()
    } else if lower.contains("port") || lower.contains("icebox") {
        "Icebox".to_string()
    } else if lower.contains("foxtrot") || lower.contains("breeze") {
        "Breeze".to_string()
    } else if lower.contains("canyon") || lower.contains("fracture") {
        "Fracture".to_string()
    } else if lower.contains("pitt") || lower.contains("pearl") {
        "Pearl".to_string()
    } else if lower.contains("jam") || lower.contains("lotus") {
        "Lotus".to_string()
    } else if lower.contains("juliett") || lower.contains("sunset") {
        "Sunset".to_string()
    } else if lower.contains("infinity") || lower.contains("abyss") {
        "Abyss".to_string()
    } else if lower.contains("rook") || lower.contains("corrode") {
        "Corrode".to_string()
    } else if lower.contains("plummet") || lower.contains("summit") {
        "Summit".to_string()
    } else if lower.contains("hurm_alley") || lower.contains("district") {
        "District".to_string()
    } else if lower.contains("hurm_bowl") || lower.contains("kasbah") {
        "Kasbah".to_string()
    } else if lower.contains("hurm_helix") || lower.contains("drift") {
        "Drift".to_string()
    } else if lower.contains("hurm_hightide") || lower.contains("glitch") {
        "Glitch".to_string()
    } else if lower.contains("hurm_yard") || lower.contains("piazza") {
        "Piazza".to_string()
    } else if lower.contains("abilitydraft") || lower.contains("gauntlet") {
        "Gauntlet".to_string()
    } else if lower.contains("skirmish_a") || lower.contains("duel_1") {
        "Skirmish A".to_string()
    } else if lower.contains("skirmish_b") || lower.contains("duel_2") {
        "Skirmish B".to_string()
    } else if lower.contains("skirmish_c") || lower.contains("duel_3") {
        "Skirmish C".to_string()
    } else if lower.contains("skirmish_d") || lower.contains("duel_platform") {
        "Skirmish D".to_string()
    } else if lower.contains("skirmish_e") || lower.contains("duel_heady") {
        "Skirmish E".to_string()
    } else if lower.contains("skirmish") || lower.contains("duel") {
        "Skirmish".to_string()
    } else if lower.contains("npev2") {
        "Basic Training".to_string()
    } else if lower.contains("poveglia") || lower.contains("range") {
        "The Range".to_string()
    } else if let Some(last) = map_id.split('/').next_back()
        && !last.is_empty()
    {
        last.to_string()
    } else {
        "Unknown Map".to_string()
    }
}

pub fn agent_display_name(uuid: &str) -> String {
    match uuid.trim().to_ascii_lowercase().as_str() {
        "add6443a-41bd-e414-f6ad-e58d267f4e95" => "Jett",
        "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc" => "Reyna",
        "f94c3b30-42be-e959-889c-5aa313dba261" => "Raze",
        "8e253930-4c05-31dd-1b6c-968525494517" => "Omen",
        "1dbf2edd-4729-0984-3115-daa5eed44993" => "Clove",
        "0e38b510-41a8-5780-5e8f-568b2a4f2d6c" => "Iso",
        "efba5359-4016-a1e5-7626-b1ae76895940" => "Vyse",
        "b444168c-4e35-8076-db47-ef9bf368f384" => "Tejo",
        "df1cb487-4902-002e-5c17-d28e83e78588" => "Waylay",
        "7c8a4701-4de6-9355-b254-e09bc2a34b72" => "Miks",
        "ddd5a15c-4fbe-42fa-3789-11a55ca5ee04" => "Hush",
        "92eeef5d-43b5-1d4a-8d03-b3927a09034b" => "Veto",
        "320b2a48-4d9b-a075-30f1-1f93a9b638fa" => "Sova",
        "117ed9e3-49f3-6512-3ccf-0cada7e3823b" => "Cypher",
        "1e58de9c-4950-5125-93e9-a0aee9f98746" => "Killjoy",
        "22697a3d-45bf-8dd7-4fec-84a9e28c69d7" => "Chamber",
        "569fdd95-4d10-43ab-ca70-79becc718b46" => "Sage",
        "6f2a04ca-43e0-be17-7f36-b3908627744d" => "Skye",
        "601dbbe7-43ce-be57-2a40-4abd24953621" => "KAY/O",
        "5f8d3a7f-467b-97f3-062c-13acf203c006" => "Breach",
        "dade69b4-4f5a-8528-247b-219e5a1facd6" => "Fade",
        "e370fa57-4757-3604-3648-499e1f642d3f" => "Gekko",
        "cc8b64c8-4b25-4ff9-6e7f-37b4da43d235" => "Deadlock",
        "95b78ed7-4637-86d9-7e41-71ba8c293152" => "Harbor",
        "707eab51-4836-f488-046a-cda6bf494859" => "Viper",
        "41fb69c1-4189-7b37-f117-bcaf1e96f1bf" => "Astra",
        "9f0d8ba9-4140-b941-57d3-a7ad57c6b417" => "Brimstone",
        "bb2a4828-46eb-8cd1-e765-15848195d751" => "Neon",
        "7f94d92c-4234-0a36-9646-3a87eb8b5c89" => "Yoru",
        "eb93336a-449b-9c1b-0a54-a891f7921d69" => "Phoenix",
        "" => "Unknown",
        other => {
            if other.len() == 36 && other.chars().filter(|c| *c == '-').count() == 4 {
                return "Agent".to_string();
            }
            return other.to_string();
        }
    }
    .to_string()
}

pub fn weapon_display_name(damage_item: &str, damage_type: &str) -> String {
    let lower = damage_item.trim().to_ascii_lowercase();
    match lower.as_str() {
        "9c82e19d-4575-0200-1a81-3eacf00cf872" => "Vandal",
        "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a" => "Phantom",
        "a03b24d3-4319-996d-0f8c-94bbfba1dfc7" => "Operator",
        "e336c6b8-418d-9340-d77f-7a9e4cfe0702" => "Sheriff",
        "1baa85b4-4c70-1284-64bb-6481dfc3bb4e" => "Ghost",
        "29a0cfab-485b-f5d5-779a-b59f85e204a8" => "Classic",
        "462080d1-4035-2937-7c09-27aa2a5c27a7" => "Spectre",
        "c4883e50-4494-202c-3ec3-6b8a9284f00b" => "Marshal",
        "5f0aaf7a-4289-3798-a681-5c92214b6a1a" | "5f0aaf7a-4289-3998-d5ff-eb9a5cf7ef5c" => "Outlaw",
        "4ade7faa-4cf1-8376-95ef-39884480959b" => "Guardian",
        "ae3de142-4d85-2547-dd26-4e90bed35cf7" => "Bulldog",
        "ec845bf4-4f79-ddda-a3da-0db3774b2794" => "Judge",
        "910be174-449b-c412-ab22-d0873436b21b" => "Bucky",
        "44d4e95c-4157-0037-81b2-17841bf2e8e3" => "Frenzy",
        "42da8ccc-40d5-affc-beec-15aa47b42eda" => "Shorty",
        "f7e1b454-4ad4-1063-ec0a-159e56b58941" => "Stinger",
        "55d8a0f4-4274-ca67-fe2c-06ab45efedf5" | "55d8a0f4-4274-ca67-fe2c-06ab45efdf58" => "Ares",
        "410b2e0b-4ceb-1321-1727-20858f7f3477" | "95336ae4-45d4-1032-cfaf-6bad01910607" => "Bandit",
        "8db0a1bf-4a50-832a-4566-faaaa6d250ca" => "Warden",
        "63e6c2b6-4a8e-869c-3d4c-e38355226584" => "Odin",
        "2f59173c-4bed-b6c3-2191-dea9b58be9c7" => "Knife",
        "tx_hud_bomb" | "bomb" => "Spike",
        "" => {
            if damage_type.eq_ignore_ascii_case("Ability") {
                "Ability"
            } else if damage_type.eq_ignore_ascii_case("Melee") {
                "Knife"
            } else {
                "Weapon"
            }
        }
        _ => {
            if damage_type.eq_ignore_ascii_case("Ability") {
                "Ability"
            } else if damage_type.eq_ignore_ascii_case("Melee") {
                "Knife"
            } else {
                "Weapon"
            }
        }
    }
    .to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitlementsResponse {
    pub access_token: String,
    pub token: String,
    pub subject: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PresencesResponse {
    pub presences: Vec<PresenceEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PresenceEntry {
    pub puuid: String,
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub private: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPresenceData {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub session_loop_state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub match_map: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub queue_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub provisioning_flow: String,
    #[serde(default)]
    pub party_owner_match_score_ally_team: Option<u32>,
    #[serde(default)]
    pub party_owner_match_score_enemy_team: Option<u32>,
    #[serde(default)]
    pub score_ally_team: Option<u32>,
    #[serde(default)]
    pub score_enemy_team: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPresenceData {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub party_owner_session_loop_state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub custom_game_name: String,
    #[serde(default)]
    pub party_owner_match_score_ally_team: Option<u32>,
    #[serde(default)]
    pub party_owner_match_score_enemy_team: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresencePrivate {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub session_loop_state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub party_owner_session_loop_state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub match_map: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub queue_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub provisioning_flow: String,
    #[serde(default)]
    pub party_owner_match_score_ally_team: Option<u32>,
    #[serde(default)]
    pub party_owner_match_score_enemy_team: Option<u32>,
    #[serde(default)]
    pub match_presence_data: Option<MatchPresenceData>,
    #[serde(default)]
    pub party_presence_data: Option<PartyPresenceData>,
}

impl PresencePrivate {
    pub fn effective_match_scores(&self) -> Option<(u32, u32)> {
        if let Some(m) = &self.match_presence_data {
            if let (Some(a), Some(e)) = (
                m.party_owner_match_score_ally_team.or(m.score_ally_team),
                m.party_owner_match_score_enemy_team.or(m.score_enemy_team),
            ) {
                return Some((a, e));
            }
        }
        if let (Some(a), Some(e)) = (
            self.party_owner_match_score_ally_team,
            self.party_owner_match_score_enemy_team,
        ) {
            return Some((a, e));
        }
        if let Some(p) = &self.party_presence_data
            && let (Some(a), Some(e)) = (
                p.party_owner_match_score_ally_team,
                p.party_owner_match_score_enemy_team,
            )
        {
            return Some((a, e));
        }
        None
    }

    pub fn effective_loop_state(&self) -> &str {
        if let Some(m) = &self.match_presence_data
            && !m.session_loop_state.is_empty()
        {
            return &m.session_loop_state;
        }
        if !self.session_loop_state.is_empty() {
            return &self.session_loop_state;
        }
        if let Some(p) = &self.party_presence_data
            && !p.party_owner_session_loop_state.is_empty()
        {
            return &p.party_owner_session_loop_state;
        }
        &self.party_owner_session_loop_state
    }

    pub fn effective_match_map(&self) -> &str {
        if let Some(m) = &self.match_presence_data
            && !m.match_map.is_empty()
        {
            return &m.match_map;
        }
        &self.match_map
    }

    pub fn effective_queue_id(&self) -> &str {
        if let Some(m) = &self.match_presence_data
            && !m.queue_id.is_empty()
        {
            return &m.queue_id;
        }
        &self.queue_id
    }

    pub fn effective_provisioning_flow(&self) -> &str {
        if let Some(m) = &self.match_presence_data
            && !m.provisioning_flow.is_empty()
        {
            return &m.provisioning_flow;
        }
        &self.provisioning_flow
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoreGamePlayerResponse {
    #[serde(rename = "MatchID")]
    pub match_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoreGameMatchResponse {
    #[serde(rename = "MatchID")]
    pub match_id: String,
    #[serde(rename = "State", default)]
    pub state: String,
    #[serde(rename = "MapID", default)]
    pub map_id: String,
    #[serde(rename = "ModeID", default)]
    pub mode_id: String,
    #[serde(rename = "ProvisioningFlow", default)]
    pub provisioning_flow: String,
    #[serde(rename = "MatchmakingData", default)]
    pub matchmaking_data: Option<CoreMatchmakingData>,
    #[serde(rename = "Players", default)]
    pub players: Vec<CoreGamePlayerInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MatchHistoryResponse {
    #[serde(rename = "History", default)]
    pub history: Vec<MatchHistoryEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MatchHistoryEntry {
    #[serde(rename = "MatchID")]
    pub match_id: String,
    #[serde(rename = "GameStartTime", default)]
    pub game_start_time: i64,
    #[serde(rename = "QueueID", default)]
    pub queue_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoreMatchmakingData {
    #[serde(rename = "QueueID", default)]
    pub queue_id: String,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerIdentityDto {
    #[serde(rename = "AccountLevel", default, deserialize_with = "deserialize_null_default")]
    pub account_level: u32,
    #[serde(rename = "Incognito", default, deserialize_with = "deserialize_null_default")]
    pub incognito: bool,
    #[serde(rename = "HideAccountLevel", default, deserialize_with = "deserialize_null_default")]
    pub hide_account_level: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoreGamePlayerInfo {
    #[serde(rename = "Subject")]
    pub subject: String,
    #[serde(rename = "TeamID", default, deserialize_with = "deserialize_null_default")]
    pub team_id: String,
    #[serde(rename = "CharacterID", default, deserialize_with = "deserialize_null_default")]
    pub character_id: String,
    #[serde(rename = "PlayerIdentity", default)]
    pub player_identity: Option<PlayerIdentityDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PregamePlayerResponse {
    #[serde(rename = "MatchID")]
    pub match_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PregameMatchResponse {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_null_default")]
    pub id: String,
    #[serde(rename = "MapID", default, deserialize_with = "deserialize_null_default")]
    pub map_id: String,
    #[serde(rename = "Mode", default, deserialize_with = "deserialize_null_default")]
    pub mode: String,
    #[serde(rename = "ProvisioningFlowID", default, deserialize_with = "deserialize_null_default")]
    pub provisioning_flow_id: String,
    #[serde(rename = "QueueID", default, deserialize_with = "deserialize_null_default")]
    pub queue_id: String,
    #[serde(rename = "AllyTeam", default)]
    pub ally_team: Option<PregameTeamDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PregameTeamDto {
    #[serde(rename = "TeamID", default, deserialize_with = "deserialize_null_default")]
    pub team_id: String,
    #[serde(rename = "Players", default, deserialize_with = "deserialize_null_default")]
    pub players: Vec<PregamePlayerInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PregamePlayerInfo {
    #[serde(rename = "Subject")]
    pub subject: String,
    #[serde(rename = "CharacterID", default, deserialize_with = "deserialize_null_default")]
    pub character_id: String,
    #[serde(rename = "CharacterSelectionState", default, deserialize_with = "deserialize_null_default")]
    pub character_selection_state: String,
    #[serde(rename = "PlayerIdentity", default)]
    pub player_identity: Option<PlayerIdentityDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NameServiceEntry {
    #[serde(rename = "Subject")]
    pub subject: String,
    #[serde(rename = "GameName", default, deserialize_with = "deserialize_null_default")]
    pub game_name: String,
    #[serde(rename = "TagLine", default, deserialize_with = "deserialize_null_default")]
    pub tag_line: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerMmrResponse {
    #[serde(rename = "Subject", default, deserialize_with = "deserialize_null_default")]
    pub subject: String,
    #[serde(rename = "QueueSkills", default, deserialize_with = "deserialize_null_default")]
    pub queue_skills: std::collections::HashMap<String, QueueSkillDto>,
    #[serde(rename = "LatestCompetitiveUpdate", default)]
    pub latest_competitive_update: Option<LatestCompetitiveUpdateDto>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct QueueSkillDto {
    #[serde(rename = "SeasonalInfoBySeasonID", default)]
    pub seasonal_info_by_season_id:
        Option<std::collections::HashMap<String, SeasonalMmrInfoDto>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SeasonalMmrInfoDto {
    #[serde(rename = "SeasonID", default, deserialize_with = "deserialize_null_default")]
    pub season_id: String,
    #[serde(rename = "NumberOfWins", default, deserialize_with = "deserialize_null_default")]
    pub number_of_wins: u32,
    #[serde(rename = "NumberOfWinsWithPlacements", default, deserialize_with = "deserialize_null_default")]
    pub number_of_wins_with_placements: u32,
    #[serde(rename = "NumberOfGames", default, deserialize_with = "deserialize_null_default")]
    pub number_of_games: u32,
    #[serde(rename = "Rank", default, deserialize_with = "deserialize_null_default")]
    pub rank: u32,
    #[serde(rename = "CompetitiveTier", default, deserialize_with = "deserialize_null_default")]
    pub competitive_tier: u32,
    #[serde(rename = "RankedRating", default, deserialize_with = "deserialize_null_default")]
    pub ranked_rating: i32,
    #[serde(rename = "LeaderboardRank", default, deserialize_with = "deserialize_null_default")]
    pub leaderboard_rank: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LatestCompetitiveUpdateDto {
    #[serde(rename = "SeasonID", default, deserialize_with = "deserialize_null_default")]
    pub season_id: String,
    #[serde(rename = "TierAfterUpdate", default, deserialize_with = "deserialize_null_default")]
    pub tier_after_update: u32,
    #[serde(rename = "RankedRatingAfterUpdate", default, deserialize_with = "deserialize_null_default")]
    pub ranked_rating_after_update: i32,
    #[serde(rename = "RankedRatingEarned", default, deserialize_with = "deserialize_null_default")]
    pub ranked_rating_earned: i32,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerMmrSummary {
    pub current_tier: u32,
    pub current_rr: i32,
    pub last_rr_delta: Option<i32>,
    pub peak_tier: u32,
    pub season_wins: u32,
    pub season_games: u32,
    pub leaderboard_rank: u32,
}

pub fn extract_player_mmr_summary(mmr: &PlayerMmrResponse) -> PlayerMmrSummary {
    let mut summary = PlayerMmrSummary::default();

    let latest_season_id = mmr
        .latest_competitive_update
        .as_ref()
        .map(|u| u.season_id.as_str())
        .unwrap_or("");

    if let Some(latest) = &mmr.latest_competitive_update {
        summary.current_tier = latest.tier_after_update;
        summary.current_rr = latest.ranked_rating_after_update;
        if latest.tier_after_update > 0 || latest.ranked_rating_earned != 0 {
            summary.last_rr_delta = Some(latest.ranked_rating_earned);
        }
    }

    if let Some(comp) = mmr.queue_skills.get("competitive")
        && let Some(seasons) = &comp.seasonal_info_by_season_id
    {
        for info in seasons.values() {
            let tier = info.competitive_tier.max(info.rank);
            if tier > summary.peak_tier {
                summary.peak_tier = tier;
            }
        }

        if !latest_season_id.is_empty()
            && let Some(cur) = seasons.get(latest_season_id)
        {
            let cur_tier = cur.competitive_tier.max(cur.rank);
            if cur_tier > 0 {
                summary.current_tier = cur_tier;
                summary.current_rr = cur.ranked_rating;
            }
            summary.season_wins = cur.number_of_wins_with_placements.max(cur.number_of_wins);
            summary.season_games = cur.number_of_games;
            summary.leaderboard_rank = cur.leaderboard_rank;
        } else if summary.current_tier == 0 {
            // Fallback to the season with the highest number of games if LatestCompetitiveUpdate is absent.
            if let Some(best) = seasons
                .values()
                .filter(|s| s.competitive_tier.max(s.rank) > 0)
                .max_by_key(|s| (s.number_of_games, s.competitive_tier.max(s.rank)))
            {
                summary.current_tier = best.competitive_tier.max(best.rank);
                summary.current_rr = best.ranked_rating;
                summary.season_wins = best.number_of_wins_with_placements.max(best.number_of_wins);
                summary.season_games = best.number_of_games;
                summary.leaderboard_rank = best.leaderboard_rank;
            }
        }
    }

    if summary.current_tier > summary.peak_tier {
        summary.peak_tier = summary.current_tier;
    }

    summary
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveMatchPhase {
    Pregame,
    InGame,
}

impl LiveMatchPhase {
    pub fn label(&self) -> &'static str {
        match self {
            LiveMatchPhase::Pregame => "AGENT SELECT",
            LiveMatchPhase::InGame => "LIVE MATCH",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveTrackerPlayer {
    pub puuid: String,
    pub game_name: String,
    pub tag_line: String,
    pub is_self: bool,
    pub is_ally: bool,
    pub incognito: bool,
    pub agent_name: String,
    pub agent_locked: bool,
    pub account_level: u32,
    pub current_tier: u32,
    pub current_rr: i32,
    pub last_rr_delta: Option<i32>,
    pub peak_tier: u32,
    pub season_wins: u32,
    pub season_games: u32,
    pub leaderboard_rank: u32,
}

impl LiveTrackerPlayer {
    pub fn riot_id(&self) -> String {
        if self.game_name.is_empty() {
            if self.incognito {
                "Streamer Mode".to_string()
            } else {
                "Loading...".to_string()
            }
        } else if self.tag_line.is_empty() {
            self.game_name.clone()
        } else {
            format!("{}#{}", self.game_name, self.tag_line)
        }
    }

    pub fn win_rate_pct(&self) -> Option<f32> {
        if self.season_games == 0 {
            None
        } else {
            Some(((self.season_wins as f32) / (self.season_games as f32)) * 100.0)
        }
    }

    pub fn tracker_gg_url(&self) -> Option<String> {
        if self.game_name.is_empty() || self.tag_line.is_empty() {
            return None;
        }
        let encoded_name = percent_encode_uri_component(&self.game_name);
        let encoded_tag = percent_encode_uri_component(&self.tag_line);
        Some(format!(
            "https://tracker.gg/valorant/profile/riot/{}%23{}/overview",
            encoded_name, encoded_tag
        ))
    }
}

fn percent_encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoundEndReason {
    Elimination,
    SpikeDetonated,
    SpikeDefused,
    TimeExpired,
    Surrender,
    Unknown,
}

impl RoundEndReason {
    pub fn from_result_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.contains("detonat") {
            Self::SpikeDetonated
        } else if lower.contains("defus") {
            Self::SpikeDefused
        } else if lower.contains("eliminat") {
            Self::Elimination
        } else if lower.contains("surrender") || lower.contains("remake") {
            Self::Surrender
        } else if lower.contains("time") || lower.contains("timer") {
            Self::TimeExpired
        } else {
            Self::Unknown
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Elimination => "Elimination",
            Self::SpikeDetonated => "Spike Detonated",
            Self::SpikeDefused => "Spike Defused",
            Self::TimeExpired => "Time Expired",
            Self::Surrender => "Surrendered",
            Self::Unknown => "Round Decided",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRoundOutcome {
    /// 1-based round number (1..=24, 25+ for OT).
    pub round_num: u32,
    pub ally_won: bool,
    pub ally_attacking: bool,
    pub reason: RoundEndReason,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveTrackerSnapshot {
    pub match_id: String,
    pub phase: LiveMatchPhase,
    pub map_name: String,
    pub queue_mode: String,
    pub self_puuid: String,
    pub allies: Vec<LiveTrackerPlayer>,
    pub enemies: Vec<LiveTrackerPlayer>,
    pub ally_score: u32,
    pub enemy_score: u32,
    pub ally_started_attack: Option<bool>,
    pub round_history: Vec<LiveRoundOutcome>,
    pub mmr_loaded: bool,
    pub updated_at_ms: i64,
}

impl LiveTrackerSnapshot {
    /// Current 1-based round number being played (`ally_score + enemy_score + 1`).
    pub fn current_round(&self) -> u32 {
        self.ally_score.saturating_add(self.enemy_score).saturating_add(1)
    }

    /// Whether our team is Attacking on `round_num` (1-based), given `ally_started_attack`.
    pub fn is_ally_attacking_round(&self, round_num: u32) -> Option<bool> {
        let start_atk = self.ally_started_attack?;
        if round_num <= 12 {
            Some(start_atk)
        } else if round_num <= 24 {
            Some(!start_atk)
        } else {
            // Overtime alternates every round starting at round 25.
            let ot_offset = (round_num - 25) % 2;
            Some(if ot_offset == 0 { start_atk } else { !start_atk })
        }
    }

    /// Current streak `(is_win_streak, count)` from `round_history`.
    pub fn current_streak(&self) -> Option<(bool, u32)> {
        let last = self.round_history.last()?;
        let mut count = 0u32;
        for r in self.round_history.iter().rev() {
            if r.ally_won == last.ally_won {
                count += 1;
            } else {
                break;
            }
        }
        Some((last.ally_won, count))
    }

    /// Returns `(ally_1st_half, enemy_1st_half)` for Rounds 1..=12.
    pub fn first_half_score(&self) -> (u32, u32) {
        let mut a = 0u32;
        let mut e = 0u32;
        for r in self.round_history.iter().filter(|r| r.round_num <= 12) {
            if r.ally_won {
                a += 1;
            } else {
                e += 1;
            }
        }
        (a, e)
    }

    /// Returns `(ally_2nd_half, enemy_2nd_half)` for Rounds 13..=24.
    pub fn second_half_score(&self) -> (u32, u32) {
        let mut a = 0u32;
        let mut e = 0u32;
        for r in self
            .round_history
            .iter()
            .filter(|r| r.round_num >= 13 && r.round_num <= 24)
        {
            if r.ally_won {
                a += 1;
            } else {
                e += 1;
            }
        }
        (a, e)
    }

    /// Returns `(ally_ot, enemy_ot)` for Overtime Rounds >= 25.
    pub fn overtime_score(&self) -> (u32, u32) {
        let mut a = 0u32;
        let mut e = 0u32;
        for r in self.round_history.iter().filter(|r| r.round_num >= 25) {
            if r.ally_won {
                a += 1;
            } else {
                e += 1;
            }
        }
        (a, e)
    }

    /// Highest 1-based round number to display in round timelines (accounts for current round & OT).
    pub fn max_display_round(&self) -> u32 {
        self.round_history
            .iter()
            .map(|r| r.round_num)
            .max()
            .unwrap_or(0)
            .max(self.current_round())
    }

    pub fn team_avg_tier(&self, allies: bool) -> Option<u32> {
        let list = if allies { &self.allies } else { &self.enemies };
        let ranked: Vec<u32> = list
            .iter()
            .filter(|p| p.current_tier >= 3)
            .map(|p| p.current_tier)
            .collect();
        if ranked.is_empty() {
            None
        } else {
            let sum: u32 = ranked.iter().sum();
            Some((sum as f32 / ranked.len() as f32).round() as u32)
        }
    }

    pub fn demo_sample() -> Self {
        let mk = |name: &str,
                  tag: &str,
                  agent: &str,
                  is_self: bool,
                  is_ally: bool,
                  lvl: u32,
                  tier: u32,
                  rr: i32,
                  delta: Option<i32>,
                  peak: u32,
                  wins: u32,
                  games: u32| LiveTrackerPlayer {
            puuid: format!("demo_{}_{}", name, tag),
            game_name: name.to_string(),
            tag_line: tag.to_string(),
            is_self,
            is_ally,
            incognito: false,
            agent_name: agent.to_string(),
            agent_locked: true,
            account_level: lvl,
            current_tier: tier,
            current_rr: rr,
            last_rr_delta: delta,
            peak_tier: peak,
            season_wins: wins,
            season_games: games,
            leaderboard_rank: if tier >= 24 { 412 } else { 0 },
        };

        let demo_rounds = vec![
            LiveRoundOutcome { round_num: 1, ally_won: true, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 2, ally_won: true, ally_attacking: true, reason: RoundEndReason::SpikeDetonated },
            LiveRoundOutcome { round_num: 3, ally_won: false, ally_attacking: true, reason: RoundEndReason::SpikeDefused },
            LiveRoundOutcome { round_num: 4, ally_won: true, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 5, ally_won: false, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 6, ally_won: false, ally_attacking: true, reason: RoundEndReason::TimeExpired },
            LiveRoundOutcome { round_num: 7, ally_won: true, ally_attacking: true, reason: RoundEndReason::SpikeDetonated },
            LiveRoundOutcome { round_num: 8, ally_won: true, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 9, ally_won: false, ally_attacking: true, reason: RoundEndReason::SpikeDefused },
            LiveRoundOutcome { round_num: 10, ally_won: true, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 11, ally_won: false, ally_attacking: true, reason: RoundEndReason::Elimination },
            LiveRoundOutcome { round_num: 12, ally_won: true, ally_attacking: true, reason: RoundEndReason::SpikeDetonated },
            LiveRoundOutcome { round_num: 13, ally_won: false, ally_attacking: false, reason: RoundEndReason::SpikeDetonated },
            LiveRoundOutcome { round_num: 14, ally_won: true, ally_attacking: false, reason: RoundEndReason::SpikeDefused },
            LiveRoundOutcome { round_num: 15, ally_won: true, ally_attacking: false, reason: RoundEndReason::Elimination },
        ];

        Self {
            match_id: "preview_demo".to_string(),
            phase: LiveMatchPhase::InGame,
            map_name: "Ascent".to_string(),
            queue_mode: "Competitive".to_string(),
            self_puuid: "demo_You_VN".to_string(),
            allies: vec![
                mk("You", "VN", "Jett", true, true, 184, 22, 68, Some(21), 24, 34, 58),
                mk("Kuro", "777", "Omen", false, true, 241, 21, 42, Some(18), 23, 28, 54),
                mk("SovaDiff", "AP", "Sova", false, true, 129, 22, 15, Some(-14), 22, 22, 41),
                mk("Minh", "2k", "Killjoy", false, true, 310, 23, 81, Some(24), 25, 41, 69),
                mk("Neko", "uwu", "KAY/O", false, true, 96, 20, 90, Some(16), 21, 19, 38),
            ],
            enemies: vec![
                mk("TenZFan", "001", "Reyna", false, false, 412, 24, 145, Some(19), 26, 52, 86),
                mk("SilentAim", "KR", "Clove", false, false, 165, 22, 54, Some(-17), 24, 30, 61),
                mk("ViperMain", "SG", "Cypher", false, false, 204, 21, 77, Some(20), 22, 25, 49),
                mk("FlashOut", "99", "Breach", false, false, 88, 21, 12, Some(-19), 21, 18, 40),
                mk("Phantom", "GG", "Sova", false, false, 152, 22, 33, Some(15), 23, 27, 52),
            ],
            ally_score: 9,
            enemy_score: 6,
            ally_started_attack: Some(true),
            round_history: demo_rounds,
            mmr_loaded: true,
            updated_at_ms: chrono::Utc::now().timestamp_millis(),
        }
    }
}

pub fn rank_tier_name(tier: u32) -> &'static str {
    match tier {
        3 => "Iron 1",
        4 => "Iron 2",
        5 => "Iron 3",
        6 => "Bronze 1",
        7 => "Bronze 2",
        8 => "Bronze 3",
        9 => "Silver 1",
        10 => "Silver 2",
        11 => "Silver 3",
        12 => "Gold 1",
        13 => "Gold 2",
        14 => "Gold 3",
        15 => "Platinum 1",
        16 => "Platinum 2",
        17 => "Platinum 3",
        18 => "Diamond 1",
        19 => "Diamond 2",
        20 => "Diamond 3",
        21 => "Ascendant 1",
        22 => "Ascendant 2",
        23 => "Ascendant 3",
        24 => "Immortal 1",
        25 => "Immortal 2",
        26 => "Immortal 3",
        27 => "Radiant",
        _ => "Unranked",
    }
}

pub fn rank_tier_short(tier: u32) -> &'static str {
    match tier {
        3 => "IRN 1",
        4 => "IRN 2",
        5 => "IRN 3",
        6 => "BRZ 1",
        7 => "BRZ 2",
        8 => "BRZ 3",
        9 => "SLV 1",
        10 => "SLV 2",
        11 => "SLV 3",
        12 => "GLD 1",
        13 => "GLD 2",
        14 => "GLD 3",
        15 => "PLT 1",
        16 => "PLT 2",
        17 => "PLT 3",
        18 => "DIA 1",
        19 => "DIA 2",
        20 => "DIA 3",
        21 => "ASC 1",
        22 => "ASC 2",
        23 => "ASC 3",
        24 => "IMM 1",
        25 => "IMM 2",
        26 => "IMM 3",
        27 => "RAD",
        _ => "UNR",
    }
}

pub fn rank_tier_rgb(tier: u32) -> (u8, u8, u8) {
    match tier {
        3..=5 => (138, 142, 148),   // Iron
        6..=8 => (186, 134, 86),    // Bronze
        9..=11 => (196, 206, 214),  // Silver
        12..=14 => (238, 192, 68),  // Gold
        15..=17 => (74, 198, 214),  // Platinum
        18..=20 => (186, 128, 245), // Diamond
        21..=23 => (52, 214, 142),  // Ascendant
        24..=26 => (240, 74, 118),  // Immortal
        27 => (255, 240, 152),      // Radiant
        _ => (120, 126, 140),       // Unranked
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchDetailsResponse {
    pub match_info: MatchInfoDto,
    #[serde(default)]
    pub players: Vec<MatchPlayerDto>,
    #[serde(default)]
    pub teams: Vec<MatchTeamDto>,
    #[serde(default)]
    pub round_results: Vec<RoundResultDto>,
    #[serde(default)]
    pub kills: Vec<KillEventDto>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchInfoDto {
    pub match_id: String,
    #[serde(default)]
    pub map_id: String,
    #[serde(default)]
    pub game_start_millis: i64,
    #[serde(default)]
    pub game_length_millis: i64,
    #[serde(default, rename = "queueID")]
    pub queue_id: String,
    #[serde(default, rename = "provisioningFlowID")]
    pub provisioning_flow_id: String,
    #[serde(default)]
    pub is_completed: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPlayerDto {
    pub subject: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default)]
    pub tag_line: String,
    #[serde(default)]
    pub team_id: String,
    #[serde(default)]
    pub character_id: String,
    #[serde(default)]
    pub stats: Option<PlayerStatsDto>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerStatsDto {
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub rounds_played: i32,
    #[serde(default)]
    pub kills: i32,
    #[serde(default)]
    pub deaths: i32,
    #[serde(default)]
    pub assists: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchTeamDto {
    pub team_id: String,
    #[serde(default)]
    pub won: bool,
    #[serde(default)]
    pub rounds_won: i32,
    #[serde(default)]
    pub rounds_played: i32,
    #[serde(default)]
    pub num_points: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundResultDto {
    pub round_num: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub winning_team: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub round_result_code: String,
    #[serde(default)]
    pub plant_round_time: i64,
    #[serde(default)]
    pub defuse_round_time: i64,
    #[serde(default)]
    pub kills: Vec<KillEventDto>,
    #[serde(default)]
    pub player_stats: Vec<RoundPlayerStatDto>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundPlayerStatDto {
    pub subject: String,
    #[serde(default)]
    pub kills: Vec<KillEventDto>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KillEventDto {
    pub game_time: i64,
    #[serde(default)]
    pub round_time: i64,
    #[serde(default)]
    pub round: i32,
    pub killer: String,
    pub victim: String,
    #[serde(default)]
    pub assistants: Vec<String>,
    #[serde(default)]
    pub finishing_damage: Option<FinishingDamageDto>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishingDamageDto {
    #[serde(default)]
    pub damage_type: String,
    #[serde(default)]
    pub damage_item: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_valorant_13_11_agents_weapons_and_maps() {
        assert_eq!(agent_display_name("7c8a4701-4de6-9355-b254-e09bc2a34b72"), "Miks");
        assert_eq!(agent_display_name("ddd5a15c-4fbe-42fa-3789-11a55ca5ee04"), "Hush");
        assert_eq!(agent_display_name("92eeef5d-43b5-1d4a-8d03-b3927a09034b"), "Veto");
        assert_eq!(
            agent_display_name("12345678-1234-1234-1234-1234567890ab"),
            "Agent"
        );

        assert_eq!(
            weapon_display_name("410b2e0b-4ceb-1321-1727-20858f7f3477", "Weapon"),
            "Bandit"
        );
        assert_eq!(
            weapon_display_name("8db0a1bf-4a50-832a-4566-faaaa6d250ca", "Weapon"),
            "Warden"
        );
        assert_eq!(
            weapon_display_name("5f0aaf7a-4289-3998-d5ff-eb9a5cf7ef5c", "Weapon"),
            "Outlaw"
        );
        assert_eq!(
            weapon_display_name("55d8a0f4-4274-ca67-fe2c-06ab45efdf58", "Weapon"),
            "Ares"
        );

        assert_eq!(map_display_name("/Game/Maps/HURM/HURM_Alley/HURM_Alley"), "District");
        assert_eq!(map_display_name("/Game/Maps/HURM/HURM_Bowl/HURM_Bowl"), "Kasbah");
        assert_eq!(map_display_name("/Game/Maps/HURM/HURM_Helix/HURM_Helix"), "Drift");
        assert_eq!(map_display_name("/Game/Maps/HURM/HURM_HighTide/HURM_HighTide"), "Glitch");
        assert_eq!(map_display_name("/Game/Maps/HURM/HURM_Yard/HURM_Yard"), "Piazza");
        assert_eq!(map_display_name("/Game/Maps/AbilityDraft/AbilityDraft"), "Gauntlet");
        assert_eq!(map_display_name("/Game/Maps/Duel/Duel_1/Skirmish_A"), "Skirmish A");
    }

    #[test]
    fn extracts_current_peak_and_winrate_from_mmr_response() {
        let json = r#"{
            "Subject": "puuid-1",
            "LatestCompetitiveUpdate": {
                "SeasonID": "season-cur",
                "TierAfterUpdate": 22,
                "RankedRatingAfterUpdate": 74,
                "RankedRatingEarned": 19
            },
            "QueueSkills": {
                "competitive": {
                    "SeasonalInfoBySeasonID": {
                        "season-old": {
                            "SeasonID": "season-old",
                            "NumberOfWins": 40,
                            "NumberOfGames": 75,
                            "CompetitiveTier": 25,
                            "RankedRating": 210
                        },
                        "season-cur": {
                            "SeasonID": "season-cur",
                            "NumberOfWins": 28,
                            "NumberOfWinsWithPlacements": 30,
                            "NumberOfGames": 50,
                            "CompetitiveTier": 22,
                            "RankedRating": 74,
                            "LeaderboardRank": 0
                        }
                    }
                }
            }
        }"#;
        let parsed: PlayerMmrResponse = serde_json::from_str(json).unwrap();
        let summary = extract_player_mmr_summary(&parsed);
        assert_eq!(summary.current_tier, 22);
        assert_eq!(summary.current_rr, 74);
        assert_eq!(summary.last_rr_delta, Some(19));
        assert_eq!(summary.peak_tier, 25);
        assert_eq!(summary.season_wins, 30);
        assert_eq!(summary.season_games, 50);
        assert_eq!(rank_tier_name(summary.current_tier), "Ascendant 2");
        assert_eq!(rank_tier_short(summary.peak_tier), "IMM 2");
    }

    #[test]
    fn tracker_gg_profile_url_encodes_spaces_and_hash() {
        let mut p = LiveTrackerSnapshot::demo_sample().allies.remove(0);
        p.game_name = "My Name".to_string();
        p.tag_line = "VN 1".to_string();
        assert_eq!(
            p.tracker_gg_url().as_deref(),
            Some("https://tracker.gg/valorant/profile/riot/My%20Name%23VN%201/overview")
        );
    }
}
