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
    #[serde(default)]
    pub session_loop_state: String,
    #[serde(default)]
    pub match_map: String,
    #[serde(default)]
    pub queue_id: String,
    #[serde(default)]
    pub provisioning_flow: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPresenceData {
    #[serde(default)]
    pub party_owner_session_loop_state: String,
    #[serde(default)]
    pub custom_game_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresencePrivate {
    #[serde(default)]
    pub session_loop_state: String,
    #[serde(default)]
    pub party_owner_session_loop_state: String,
    #[serde(default)]
    pub match_map: String,
    #[serde(default)]
    pub queue_id: String,
    #[serde(default)]
    pub provisioning_flow: String,
    #[serde(default)]
    pub match_presence_data: Option<MatchPresenceData>,
    #[serde(default)]
    pub party_presence_data: Option<PartyPresenceData>,
}

impl PresencePrivate {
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

#[derive(Debug, Clone, Deserialize)]
pub struct CoreGamePlayerInfo {
    #[serde(rename = "Subject")]
    pub subject: String,
    #[serde(rename = "CharacterID", default)]
    pub character_id: String,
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
    #[serde(default)]
    pub winning_team: String,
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
}
