use anyhow::{Context, Result, anyhow};
use app_config::app_data_dir;
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UE4SS_RELEASE_API: &str =
    "https://api.github.com/repos/UE4SS-RE/RE-UE4SS/releases/tags/experimental-latest";

/// Version marker embedded inside `main.lua` so Upscale can upgrade the Lua script automatically.
const BRIDGE_SCRIPT_VERSION: &str = "-- UPSCALE_RON_BRIDGE_V5";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RonBridgeStatus {
    NotFound,
    NotInstalled { win64_dir: PathBuf },
    Installing,
    Installed { win64_dir: PathBuf },
    Error(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RonLiveState {
    pub ts: i64,
    pub phase: String, // "menu" | "lobby" | "mission"
    #[serde(default)]
    pub map_raw: String,
    #[serde(default)]
    pub map_name: String,
    #[serde(default)]
    pub mission_ended: bool,
    #[serde(default)]
    pub suspects_neutralized: i32,
    #[serde(default)]
    pub suspects_arrested: i32,
    #[serde(default)]
    pub evidence_collected: i32,
    #[serde(default)]
    pub objectives_completed: i32,
    #[serde(default)]
    pub last_objective_name: String,
    #[serde(default)]
    pub player_dead: bool,
}

pub fn state_file_path() -> PathBuf {
    app_data_dir().join("ron_state.json")
}

pub fn read_live_state() -> Option<RonLiveState> {
    let path = state_file_path();
    let content = std::fs::read_to_string(&path).ok()?;
    let parsed: RonLiveState = serde_json::from_str(&content).ok()?;
    let now = chrono::Utc::now().timestamp();
    if (now - parsed.ts).abs() > 15 {
        return None;
    }
    Some(parsed)
}

pub fn clear_stale_state_file() {
    let _ = std::fs::remove_file(state_file_path());
}

/// Locates `...\Ready Or Not\ReadyOrNot\Binaries\Win64` by scanning Steam's `libraryfolders.vdf`
/// and common drive paths.
pub fn find_ron_win64_dir() -> Option<PathBuf> {
    let mut steam_roots: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
        PathBuf::from(r"D:\Steam"),
        PathBuf::from(r"D:\SteamLibrary"),
        PathBuf::from(r"E:\Steam"),
        PathBuf::from(r"E:\SteamLibrary"),
        PathBuf::from(r"F:\Steam"),
        PathBuf::from(r"F:\SteamLibrary"),
    ];

    // Parse Steam's libraryfolders.vdf to discover custom drives/folders automatically.
    let vdf_candidates = [
        PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf"),
        PathBuf::from(r"C:\Program Files\Steam\steamapps\libraryfolders.vdf"),
    ];
    for vdf in vdf_candidates {
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for line in text.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                    let val = rest.trim().trim_matches('"').replace("\\\\", "\\");
                    if !val.is_empty() {
                        let p = PathBuf::from(val);
                        if !steam_roots.contains(&p) {
                            steam_roots.push(p);
                        }
                    }
                }
            }
        }
    }

    for root in steam_roots {
        let win64 = root
            .join("steamapps")
            .join("common")
            .join("Ready Or Not")
            .join("ReadyOrNot")
            .join("Binaries")
            .join("Win64");
        if is_valid_ron_win64(&win64) {
            return Some(win64);
        }
    }
    None
}

pub fn is_valid_ron_win64(dir: &Path) -> bool {
    dir.join("ReadyOrNot-Win64-Shipping.exe").is_file()
        || dir.join("ReadyOrNotSteam-Win64-Shipping.exe").is_file()
}

fn active_mods_dir(win64_dir: &Path) -> PathBuf {
    let experimental = win64_dir.join("ue4ss").join("Mods");
    if experimental.is_dir() || win64_dir.join("ue4ss").is_dir() {
        experimental
    } else if win64_dir.join("Mods").is_dir() {
        win64_dir.join("Mods")
    } else {
        experimental
    }
}

fn has_ue4ss_installed(win64_dir: &Path) -> bool {
    let has_proxy = win64_dir.join("dwmapi.dll").is_file()
        || win64_dir.join("xinput1_3.dll").is_file()
        || win64_dir.join("UE4SS.dll").is_file();
    let has_core = win64_dir.join("ue4ss").join("UE4SS.dll").is_file()
        || win64_dir.join("UE4SS.dll").is_file();
    has_proxy && has_core
}

pub fn detect_bridge_status() -> RonBridgeStatus {
    let Some(win64_dir) = find_ron_win64_dir() else {
        return RonBridgeStatus::NotFound;
    };
    let mods_dir = active_mods_dir(&win64_dir);
    let main_lua = mods_dir.join("UpscaleBridge").join("Scripts").join("main.lua");
    if has_ue4ss_installed(&win64_dir) && main_lua.is_file() {
        if let Ok(text) = std::fs::read_to_string(&main_lua)
            && text.contains(BRIDGE_SCRIPT_VERSION)
        {
            return RonBridgeStatus::Installed { win64_dir };
        }
    }
    RonBridgeStatus::NotInstalled { win64_dir }
}

/// Downloads UE4SS `experimental-latest` (if not already present) and installs the
/// read-only `UpscaleBridge` Lua mod into `ReadyOrNot\Binaries\Win64\`.
/// Must only be called while Ready or Not is NOT running.
pub fn install_or_update_bridge_blocking(win64_dir: &Path) -> Result<PathBuf> {
    if !is_valid_ron_win64(win64_dir) {
        return Err(anyhow!(
            "Ready or Not Win64 directory not valid: {}",
            win64_dir.display()
        ));
    }

    let fresh_ue4ss = !has_ue4ss_installed(win64_dir);
    if fresh_ue4ss {
        log::info!(
            "Installing UE4SS experimental-latest into {}",
            win64_dir.display()
        );
        download_and_extract_ue4ss(win64_dir)?;
        silence_ue4ss_console_ini(win64_dir);
    }

    let mods_dir = active_mods_dir(win64_dir);
    let bridge_dir = mods_dir.join("UpscaleBridge");
    let scripts_dir = bridge_dir.join("Scripts");
    std::fs::create_dir_all(&scripts_dir)
        .with_context(|| format!("Failed to create {}", scripts_dir.display()))?;

    let state_path_lua = state_file_path()
        .to_string_lossy()
        .replace('\\', "\\\\");
    let lua_source = build_upscale_bridge_lua(&state_path_lua);
    std::fs::write(scripts_dir.join("main.lua"), lua_source)?;
    std::fs::write(bridge_dir.join("enabled.txt"), "")?;

    ensure_mod_enabled_in_mods_txt(&mods_dir.join("mods.txt"))?;
    log::info!(
        "UpscaleBridge installed successfully in {}",
        bridge_dir.display()
    );
    Ok(win64_dir.to_path_buf())
}

pub fn uninstall_bridge(win64_dir: &Path) -> Result<()> {
    let mods_dir = active_mods_dir(win64_dir);
    let bridge_dir = mods_dir.join("UpscaleBridge");
    if bridge_dir.exists() {
        let _ = std::fs::remove_dir_all(&bridge_dir);
    }
    let mods_txt = mods_dir.join("mods.txt");
    if let Ok(content) = std::fs::read_to_string(&mods_txt) {
        let filtered: Vec<&str> = content
            .lines()
            .filter(|l| !l.trim_start().starts_with("UpscaleBridge"))
            .collect();
        let _ = std::fs::write(&mods_txt, format!("{}\n", filtered.join("\n")));
    }
    clear_stale_state_file();
    Ok(())
}

fn download_and_extract_ue4ss(win64_dir: &Path) -> Result<()> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("Upscale-App")
        .timeout(std::time::Duration::from_secs(90))
        .build()?;

    let release: serde_json::Value = client
        .get(UE4SS_RELEASE_API)
        .send()
        .context("Failed to query UE4SS GitHub release")?
        .error_for_status()?
        .json()?;

    let download_url = release["assets"]
        .as_array()
        .and_then(|arr| {
            arr.iter().find_map(|a| {
                let name = a["name"].as_str()?;
                if name.starts_with("UE4SS_v") && name.ends_with(".zip") {
                    a["browser_download_url"].as_str().map(str::to_string)
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| anyhow!("Could not find UE4SS_v*.zip in experimental-latest release"))?;

    let tmp_zip = app_data_dir().join("tools").join("ue4ss_latest.zip");
    if let Some(parent) = tmp_zip.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let bytes = client
        .get(&download_url)
        .send()
        .context("Failed to download UE4SS archive")?
        .error_for_status()?
        .bytes()?;
    std::fs::write(&tmp_zip, &bytes)?;

    // Use Windows built-in bsdtar (ships in System32 on Windows 10/11) to extract cleanly
    let status = Command::new("tar.exe")
        .args([
            "-xf",
            &tmp_zip.to_string_lossy(),
            "-C",
            &win64_dir.to_string_lossy(),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("Failed to run tar.exe to extract UE4SS")?;

    let _ = std::fs::remove_file(&tmp_zip);
    if !status.success() {
        return Err(anyhow!("tar.exe extraction failed with status {}", status));
    }
    Ok(())
}

fn silence_ue4ss_console_ini(win64_dir: &Path) {
    for ini_path in [
        win64_dir.join("ue4ss").join("UE4SS-settings.ini"),
        win64_dir.join("UE4SS-settings.ini"),
    ] {
        if let Ok(content) = std::fs::read_to_string(&ini_path) {
            let mut out = Vec::new();
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("ConsoleEnabled") {
                    out.push("ConsoleEnabled = 0".to_string());
                } else if trimmed.starts_with("GuiConsoleEnabled") {
                    out.push("GuiConsoleEnabled = 0".to_string());
                } else if trimmed.starts_with("GuiConsoleVisible") {
                    out.push("GuiConsoleVisible = 0".to_string());
                } else {
                    out.push(line.to_string());
                }
            }
            let _ = std::fs::write(&ini_path, format!("{}\n", out.join("\n")));
        }
    }
}

fn ensure_mod_enabled_in_mods_txt(mods_txt: &Path) -> Result<()> {
    let existing = std::fs::read_to_string(mods_txt).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    let mut found = false;
    for line in &mut lines {
        if line.trim_start().starts_with("UpscaleBridge") {
            *line = "UpscaleBridge : 1".to_string();
            found = true;
            break;
        }
    }
    if !found {
        // Insert before Keybinds if present so UE4SS loads cleanly
        if let Some(pos) = lines
            .iter()
            .position(|l| l.trim_start().starts_with("Keybinds"))
        {
            lines.insert(pos, "UpscaleBridge : 1".to_string());
        } else {
            lines.push("UpscaleBridge : 1".to_string());
        }
    }
    std::fs::write(mods_txt, format!("{}\n", lines.join("\n")))?;
    Ok(())
}

fn build_upscale_bridge_lua(state_path_escaped: &str) -> String {
    format!(
        r#"{version}
-- Read-only Ready or Not mission telemetry bridge for Upscale (v2).
-- Runs strictly on Unreal's game thread so it is safe in Single Player & Co-op.
-- Attributes Suspect Down, Suspect Arrested, and Evidence Collected strictly to the local player.

local STATE_PATH = "{state_path}"
local TMP_PATH = STATE_PATH .. ".tmp"

local MAP_NAMES = {{
    ["ron_gas"] = "Thank You, Come Again",
    ["gas"] = "Thank You, Come Again",
    ["ron_streamer"] = "23 Megabytes a Second",
    ["streamer"] = "23 Megabytes a Second",
    ["ron_meth"] = "Twisted Nerve",
    ["meth"] = "Twisted Nerve",
    ["ron_ridgeline"] = "A Lethal Obsession",
    ["ridgeline"] = "A Lethal Obsession",
    ["ron_penthouse"] = "Ides of March",
    ["penthouse"] = "Ides of March",
    ["ron_agency"] = "Sinuous Trail",
    ["agency"] = "Sinuous Trail",
    ["ron_fastfood"] = "Ends of the Earth",
    ["fastfood"] = "Ends of the Earth",
    ["ron_postoffice"] = "Greased Palms",
    ["postoffice"] = "Greased Palms",
    ["ron_valley"] = "Valley of the Dolls",
    ["valley"] = "Valley of the Dolls",
    ["ron_campus"] = "Elephant",
    ["campus"] = "Elephant",
    ["ron_importer"] = "Rust Belt",
    ["importer"] = "Rust Belt",
    ["ron_hotel"] = "Sins of the Father",
    ["hotel"] = "Sins of the Father",
    ["ron_club"] = "Neon Tomb",
    ["club"] = "Neon Tomb",
    ["ron_dealer"] = "Buy Cheap, Buy Twice",
    ["dealer"] = "Buy Cheap, Buy Twice",
    ["ron_farm"] = "Carriers of the Vine",
    ["farm"] = "Carriers of the Vine",
    ["ron_hospital"] = "Relapse",
    ["hospital"] = "Relapse",
    ["ron_port"] = "Hide and Seek",
    ["port"] = "Hide and Seek",
    ["ron_dorms"] = "Dormitory",
    ["dorms"] = "Dormitory",
    ["ron_narcos"] = "Narcos",
    ["narcos"] = "Narcos",
    ["ron_lawmaker"] = "Lawmaker",
    ["lawmaker"] = "Lawmaker",
    ["ron_oilrig"] = "Leviathan",
    ["oilrig"] = "Leviathan",
    ["ron_yacht"] = "Mirage at Sea",
    ["yacht"] = "Mirage at Sea",
    ["ron_datacenter"] = "Mindjot Data Center",
    ["datacenter"] = "Mindjot Data Center",
    ["lantern"] = "No Reservations",
    ["overdrive"] = "Overdrive",
    ["exodus"] = "Exodus",
    ["threelettertriad"] = "Three Letter Triad",
    ["triad"] = "Three Letter Triad",
    ["hungerstrike"] = "Hunger Strike",
}}

-- Persistent per-mission tracking sets (reset automatically when map changes)
local current_map_key = ""
local seen_down = {{}}
local seen_arrested = {{}}
local seen_evidence = {{}}
local seen_evidence_bags = {{}}
local seen_objectives = {{}}
local collecting_by_me = {{}}
local my_neutralized = 0
local my_arrested = 0
local my_evidence = 0
local objectives_completed = 0
local last_objective_name = ""
local last_ammo_count = -1
local last_shot_time = 0
local last_collect_time = 0
local last_comp_evidence_time = 0
local last_scoring_evidence = -1
local last_scoring_objectives = -1
local mission_ticks = 0
local had_live_pawn = false
local last_live_pawn = nil

local function reset_mission_counters(map_key)
    current_map_key = map_key
    seen_down = {{}}
    seen_arrested = {{}}
    seen_evidence = {{}}
    seen_evidence_bags = {{}}
    seen_objectives = {{}}
    collecting_by_me = {{}}
    my_neutralized = 0
    my_arrested = 0
    my_evidence = 0
    objectives_completed = 0
    last_objective_name = ""
    last_ammo_count = -1
    last_shot_time = 0
    last_collect_time = 0
    last_comp_evidence_time = 0
    last_scoring_evidence = -1
    last_scoring_objectives = -1
    mission_ticks = 0
    had_live_pawn = false
    last_live_pawn = nil
end

local function escape_json(s)
    if not s then return "" end
    return tostring(s):gsub("\\", "\\\\"):gsub('"', '\\"'):gsub("\n", " "):gsub("\r", "")
end

local function classify_map(raw_world_name)
    if not raw_world_name or raw_world_name == "" then
        return "menu", "", "Main Menu"
    end
    local short = raw_world_name:match("%.([%w_%-]+)$")
        or raw_world_name:match("/([%w_%-]+)$")
        or raw_world_name
    local lower = short:lower()

    if lower:find("mainmenu") or lower:find("entry") or lower:find("splash")
        or lower:find("frontend") or lower:find("transition") or lower:find("loading") then
        return "menu", short, "Main Menu"
    end
    if lower:find("lobby") or lower:find("station") or lower:find("hq") or lower:find("tutorial_lobby") then
        return "lobby", short, "Police Station"
    end

    for k, friendly in pairs(MAP_NAMES) do
        if lower == k or lower:find(k, 1, true) then
            return "mission", short, friendly
        end
    end

    -- Clean up UE5 level suffixes like "_BarricadedSuspects_Core" for DLC/custom maps
    local pretty = short
        :gsub("^RoN_", "")
        :gsub("^RON_", "")
        :gsub("_[Bb]arricaded[Ss]uspects_[Cc]ore$", "")
        :gsub("_[Bb]arricaded[Ss]uspects$", "")
        :gsub("_[Aa]ctive[Ss]hooter.*$", "")
        :gsub("_[Hh]ostage[Rr]escue.*$", "")
        :gsub("_[Bb]omb[Tt]hreat.*$", "")
        :gsub("_[Rr]aid.*$", "")
        :gsub("_[Cc]ore$", "")
        :gsub("_", " ")
        :gsub("^%s+", "")
        :gsub("%s+$", "")
    if pretty == "" then pretty = short end
    return "mission", short, pretty
end

local function obj_key(uobj)
    local ok, addr = pcall(function() return uobj:GetAddress() end)
    if ok and addr then return tostring(addr) end
    local ok2, fn = pcall(function() return uobj:GetFullName() end)
    if ok2 and fn then return fn end
    return tostring(uobj)
end

local function same_uobj(a, b)
    if not a or not b then return false end
    local ok, res = pcall(function()
        if not a:IsValid() or not b:IsValid() then return false end
        return a:GetAddress() == b:GetAddress()
    end)
    return ok and res == true
end

local function actor_distance(a, b)
    if not a or not b then return 999999.0 end
    local ok, d = pcall(function()
        local la = a:K2_GetActorLocation()
        local lb = b:K2_GetActorLocation()
        if not la or not lb then return 999999.0 end
        local dx = (la.X or 0) - (lb.X or 0)
        local dy = (la.Y or 0) - (lb.Y or 0)
        local dz = (la.Z or 0) - (lb.Z or 0)
        return math.sqrt(dx * dx + dy * dy + dz * dz)
    end)
    if ok and type(d) == "number" then return d end
    return 999999.0
end

local function update_local_ammo(my_pawn, now_sec)
    if not my_pawn then return end
    pcall(function()
        local weapon = nil
        pcall(function() weapon = my_pawn:GetEquippedWeapon() end)
        if not weapon or not weapon:IsValid() then
            pcall(function() weapon = my_pawn.EquippedWeapon end)
        end
        if weapon and weapon:IsValid() then
            local ammo = nil
            pcall(function() ammo = weapon:GetAmmo() end)
            if ammo == nil then
                pcall(function() ammo = weapon.Ammo end)
            end
            if type(ammo) == "number" then
                if last_ammo_count >= 0 and ammo < last_ammo_count then
                    last_shot_time = now_sec
                end
                last_ammo_count = ammo
            end
        end
    end)
end

local function is_attributed_to_me_kill(suspect, pc, my_pawn, now_sec)
    local has_explicit_owner = false
    local attributed = false
    pcall(function()
        for _, field in ipairs({{"Killer", "KilledBy", "LastDamageCauser", "LastAttacker"}}) do
            local v = suspect[field]
            if v and v:IsValid() then
                has_explicit_owner = true
                if same_uobj(v, my_pawn) or same_uobj(v, pc) then
                    attributed = true
                    return
                end
            end
        end
        for _, field in ipairs({{"LastInstigator", "LastHitBy", "Instigator"}}) do
            local v = suspect[field]
            if v and v:IsValid() then
                has_explicit_owner = true
                if same_uobj(v, pc) or same_uobj(v, my_pawn) then
                    attributed = true
                    return
                end
            end
        end
    end)
    if has_explicit_owner then
        return attributed
    end
    -- Fallback when UE5 shipping hides killer pointer: require local player fired within 3s and is reasonably close
    if (now_sec - last_shot_time) <= 3.0 then
        local dist = actor_distance(my_pawn, suspect)
        if dist <= 3500.0 then
            return true
        end
    end
    return false
end

local function is_attributed_to_me_interact(target, my_pawn, max_dist)
    local has_explicit = false
    local attributed = false
    pcall(function()
        for _, field in ipairs({{"ArrestedBy", "SecuredBy", "CollectedBy", "InteractingCharacter"}}) do
            local v = target[field]
            if v and v:IsValid() then
                has_explicit = true
                if same_uobj(v, my_pawn) then
                    attributed = true
                    return
                end
            end
        end
    end)
    if has_explicit then
        return attributed
    end
    -- Cuffing & bagging evidence require standing right next to the target (~2.6m)
    return actor_distance(my_pawn, target) <= max_dist
end

local function write_state(phase, map_raw, map_name, mission_ended, player_dead)
    local payload = string.format(
        '{{"ts":%d,"phase":"%s","map_raw":"%s","map_name":"%s","mission_ended":%s,"suspects_neutralized":%d,"suspects_arrested":%d,"evidence_collected":%d,"objectives_completed":%d,"last_objective_name":"%s","player_dead":%s}}',
        os.time(),
        escape_json(phase),
        escape_json(map_raw),
        escape_json(map_name),
        mission_ended and "true" or "false",
        my_neutralized,
        my_arrested,
        my_evidence,
        objectives_completed,
        escape_json(last_objective_name),
        player_dead and "true" or "false"
    )
    local f = io.open(TMP_PATH, "w")
    if f then
        f:write(payload)
        f:close()
        os.remove(STATE_PATH)
        os.rename(TMP_PATH, STATE_PATH)
    end
end

local function is_cdo(uobj)
    local ok, fn = pcall(function() return uobj:GetFullName() end)
    if ok and fn and fn:find("Default__", 1, true) then
        return true
    end
    return false
end

local function find_live_instance(class_name)
    local found = nil
    pcall(function()
        local all = FindAllOf(class_name)
        if all then
            for _, obj in ipairs(all) do
                if obj and obj:IsValid() and not is_cdo(obj) then
                    found = obj
                    return
                end
            end
        end
    end)
    if found then return found end
    pcall(function()
        local first = FindFirstOf(class_name)
        if first and first:IsValid() and not is_cdo(first) then
            found = first
        end
    end)
    return found
end

local function read_out_param(tables, key)
    for _, t in ipairs(tables) do
        if type(t) == "table" and t[key] ~= nil then
            local n = tonumber(t[key])
            if n ~= nil then return n end
        end
    end
    return nil
end

local function is_coop_session()
    local human_count = 0
    pcall(function()
        local states = FindAllOf("ReadyOrNotPlayerState")
        if states then
            for _, ps in ipairs(states) do
                if ps and ps:IsValid() and not is_cdo(ps) then
                    local is_bot = false
                    pcall(function() is_bot = ps.bIsABot == true end)
                    if not is_bot then
                        human_count = human_count + 1
                    end
                end
            end
        end
    end)
    return human_count > 1
end

local function is_local_interacting(my_pawn)
    if not my_pawn then return false end
    local interacting = false
    pcall(function()
        if my_pawn.bIsCollectingEvidence == true or my_pawn.bIsInteracting == true then
            interacting = true
            return
        end
        if my_pawn.CurrentInteractable and my_pawn.CurrentInteractable:IsValid() then
            interacting = true
            return
        end
        if my_pawn.InteractableComponent and my_pawn.InteractableComponent:IsValid() then
            local active = false
            pcall(function() active = my_pawn.InteractableComponent.bIsInteracting == true end)
            if active then interacting = true end
        end
    end)
    return interacting
end

local function poll_on_game_thread()
    local phase = "menu"
    local map_raw = ""
    local map_name = "Main Menu"
    local mission_ended = false
    local player_dead = false
    local now_sec = os.clock()

    pcall(function()
        local gs = find_live_instance("ReadyOrNotGameState")
        local pc = find_live_instance("ReadyOrNotPlayerController") or find_live_instance("PlayerController")
        local mgr = find_live_instance("ScoringManager")
        local my_pawn = nil
        if pc and pc:IsValid() then
            pcall(function()
                if pc.Pawn and pc.Pawn:IsValid() and not is_cdo(pc.Pawn) then
                    my_pawn = pc.Pawn
                end
            end)
        end

        if gs and gs:IsValid() then
            local world = gs:GetWorld()
            if world and world:IsValid() then
                phase, map_raw, map_name = classify_map(world:GetFullName())
            end
        elseif pc and pc:IsValid() then
            local world = pc:GetWorld()
            if world and world:IsValid() then
                phase, map_raw, map_name = classify_map(world:GetFullName())
            end
        end

        if phase ~= "mission" then
            if current_map_key ~= "" then
                reset_mission_counters("")
            end
            return
        end

        if current_map_key ~= map_raw then
            reset_mission_counters(map_raw)
        end

        mission_ticks = mission_ticks + 1
        update_local_ammo(my_pawn, now_sec)
        if is_local_interacting(my_pawn) then
            last_collect_time = now_sec
        end

        if gs and gs:IsValid() then
            pcall(function()
                if gs.bMissionEnded == true then
                    mission_ended = true
                end
            end)
            pcall(function()
                local mstate = gs.MatchState
                if mstate then
                    local ms = tostring(mstate):lower()
                    if ms:find("waitingpostmatch") or ms:find("leavingmap") or ms:find("aborted") then
                        mission_ended = true
                    end
                end
            end)
        end

        -- 1. Self-only Suspect Down & Arrested
        pcall(function()
            local suspects = FindAllOf("SuspectCharacter")
            if suspects then
                for _, s in ipairs(suspects) do
                    if s and s:IsValid() and not is_cdo(s) then
                        local k = obj_key(s)
                        local is_arr = false
                        pcall(function() is_arr = s:IsArrested() == true end)
                        if is_arr then
                            if not seen_arrested[k] then
                                seen_arrested[k] = true
                                if is_attributed_to_me_interact(s, my_pawn, 260.0) then
                                    my_arrested = my_arrested + 1
                                end
                            end
                        else
                            local is_dead = false
                            pcall(function() is_dead = s:IsDeadOrUnconscious() == true end)
                            if not is_dead then
                                pcall(function() is_dead = s:IsDead() == true end)
                            end
                            if is_dead and not seen_down[k] then
                                seen_down[k] = true
                                if is_attributed_to_me_kill(s, pc, my_pawn, now_sec) then
                                    my_neutralized = my_neutralized + 1
                                end
                            end
                        end
                    end
                end
            end
        end)

        -- 2. Self-only Civilian Arrested (cuffed)
        pcall(function()
            local civs = FindAllOf("CivilianCharacter")
            if civs then
                for _, c in ipairs(civs) do
                    if c and c:IsValid() and not is_cdo(c) then
                        local k = obj_key(c)
                        local is_arr = false
                        pcall(function() is_arr = c:IsArrested() == true end)
                        if is_arr and not seen_arrested[k] then
                            seen_arrested[k] = true
                            if is_attributed_to_me_interact(c, my_pawn, 260.0) then
                                my_arrested = my_arrested + 1
                            end
                        end
                    end
                end
            end
        end)

        -- 3. Self-only Evidence Collected
        -- Verified UE5 Ready or Not reflection:
        --   * Weapons (BaseWeapon/BaseItem) and EvidenceActor carry EvidenceComponent
        --   * EEvidenceActorState: 0=Unclaimed, 1=Collected, 2=Extraction, 3=Dropped
        --   * Bagged evidence spawns CollectedEvidenceActor (BP_CollectedEvidenceActor_C) ~1m from collector
        local coop = is_coop_session()
        local comp_collected_by_me = 0
        local near_new_bag = false

        pcall(function()
            local comps = FindAllOf("EvidenceComponent")
            if comps then
                for _, c in ipairs(comps) do
                    if c and c:IsValid() and not is_cdo(c) then
                        local k = obj_key(c)
                        local owner = nil
                        pcall(function()
                            local o = c:GetOwner()
                            if o and o:IsValid() and not is_cdo(o) then owner = o end
                        end)
                        local being_collected = false
                        pcall(function() being_collected = c.bIsBeingCollected == true end)
                        if being_collected then
                            local col_char = nil
                            pcall(function() col_char = c.CollectingCharacter end)
                            if (col_char and col_char:IsValid() and same_uobj(col_char, my_pawn))
                                or (owner and actor_distance(my_pawn, owner) <= 320.0)
                            then
                                collecting_by_me[k] = now_sec
                                last_collect_time = now_sec
                            end
                        end

                        if not seen_evidence[k] then
                            local collected = false
                            pcall(function()
                                if c:IsEvidenceCollected() == true then collected = true end
                            end)
                            if not collected then
                                pcall(function()
                                    local st = tonumber(c.EvidenceState)
                                    if st == 1 or st == 2 then collected = true end
                                end)
                            end
                            if not collected then
                                pcall(function()
                                    if c.bEvidenceExtracted == true then collected = true end
                                end)
                            end
                            if collected then
                                seen_evidence[k] = true
                                if mission_ticks > 2 then
                                    local by_me = false
                                    if collecting_by_me[k] and (now_sec - collecting_by_me[k]) <= 6.0 then
                                        by_me = true
                                    else
                                        local col_char = nil
                                        pcall(function() col_char = c.CollectingCharacter end)
                                        if col_char and col_char:IsValid() then
                                            by_me = same_uobj(col_char, my_pawn)
                                        elseif owner then
                                            local d = actor_distance(my_pawn, owner)
                                            if d <= 320.0 and ((not coop) or (now_sec - last_collect_time) <= 4.0 or d <= 220.0) then
                                                by_me = true
                                            end
                                        end
                                    end
                                    if by_me then
                                        comp_collected_by_me = comp_collected_by_me + 1
                                    end
                                end
                            end
                        end
                    end
                end
            end
        end)

        -- Standalone EvidenceActor fallback (if an EvidenceActor tracks EvidenceState directly without EvidenceComponent)
        pcall(function()
            local actors = FindAllOf("EvidenceActor")
            if actors then
                for _, ea in ipairs(actors) do
                    if ea and ea:IsValid() and not is_cdo(ea) then
                        local has_comp = false
                        pcall(function()
                            if ea.EvidenceComponent and ea.EvidenceComponent:IsValid() then
                                has_comp = true
                            end
                        end)
                        if not has_comp then
                            local k = obj_key(ea)
                            local being_collected = false
                            pcall(function() being_collected = ea.bIsBeingCollected == true end)
                            if being_collected and actor_distance(my_pawn, ea) <= 320.0 then
                                collecting_by_me[k] = now_sec
                                last_collect_time = now_sec
                            end
                            if not seen_evidence[k] then
                                local collected = false
                                pcall(function()
                                    local st = tonumber(ea.EvidenceState)
                                    if st == 1 or st == 2 then collected = true end
                                end)
                                if not collected then
                                    pcall(function()
                                        if ea.bEvidenceExtracted == true then collected = true end
                                    end)
                                end
                                if collected then
                                    seen_evidence[k] = true
                                    if mission_ticks > 2 then
                                        local d = actor_distance(my_pawn, ea)
                                        if (collecting_by_me[k] and (now_sec - collecting_by_me[k]) <= 6.0)
                                            or (d <= 320.0 and ((not coop) or (now_sec - last_collect_time) <= 4.0 or d <= 220.0))
                                        then
                                            comp_collected_by_me = comp_collected_by_me + 1
                                        end
                                    end
                                end
                            end
                        end
                    end
                end
            end
        end)

        -- Newly spawned CollectedEvidenceActor bags (~1m from the collecting officer)
        pcall(function()
            local bags = FindAllOf("CollectedEvidenceActor")
            if bags then
                for _, bag in ipairs(bags) do
                    if bag and bag:IsValid() and not is_cdo(bag) then
                        local k = obj_key(bag)
                        if not seen_evidence_bags[k] then
                            seen_evidence_bags[k] = true
                            if mission_ticks > 2 and actor_distance(my_pawn, bag) <= 320.0 then
                                near_new_bag = true
                            end
                        end
                    end
                end
            end
        end)

        local scoring_delta = 0
        if mgr and mgr:IsValid() then
            pcall(function()
                local a, b = {{}}, {{}}
                mgr:GetEvidenceCount(a, b)
                local collected = read_out_param({{a, b}}, "EvidenceCollected")
                if collected ~= nil then
                    if last_scoring_evidence < 0 then
                        last_scoring_evidence = collected
                    elseif collected > last_scoring_evidence then
                        scoring_delta = collected - last_scoring_evidence
                        last_scoring_evidence = collected
                    end
                end
            end)
        end

        if comp_collected_by_me > 0 then
            my_evidence = my_evidence + comp_collected_by_me
            last_comp_evidence_time = now_sec
        elseif (now_sec - last_comp_evidence_time) > 1.5 then
            if scoring_delta > 0 then
                if (not coop) or near_new_bag or (now_sec - last_collect_time) <= 4.0 then
                    my_evidence = my_evidence + (coop and 1 or scoring_delta)
                end
            elseif near_new_bag and ((not coop) or (now_sec - last_collect_time) <= 4.0) then
                my_evidence = my_evidence + 1
            end
        end

        -- 4. Mission Objectives Completed
        -- Verified UE5 reflection: AReadyOrNotGameState.MissionObjectives -> AObjective.ObjectiveStatus (0=active, 1=done, 2=failed)
        local obj_found_new = false
        local function check_objective(o)
            if not o or not o:IsValid() or is_cdo(o) then return end
            local k = obj_key(o)
            if seen_objectives[k] then return end
            local done = false
            pcall(function()
                local st = tonumber(o.ObjectiveStatus)
                if st == 1 then done = true end
            end)
            if not done then
                pcall(function()
                    if o.bComplete == true or o.bObjectiveComplete == true then done = true end
                end)
            end
            if done then
                seen_objectives[k] = true
                obj_found_new = true
                objectives_completed = objectives_completed + 1
                local title = ""
                pcall(function()
                    if o.ObjectiveName then
                        if type(o.ObjectiveName) == "userdata" and o.ObjectiveName.ToString then
                            title = o.ObjectiveName:ToString()
                        else
                            title = tostring(o.ObjectiveName)
                        end
                    end
                end)
                if title ~= "" and title ~= "None" and not title:find("FText") and not title:find("FName") then
                    last_objective_name = title
                else
                    last_objective_name = "Objective Completed"
                end
            end
        end

        if gs and gs:IsValid() then
            pcall(function()
                local arr = gs.MissionObjectives
                if arr then
                    if arr.ForEach then
                        arr:ForEach(function(_, elem)
                            local o = elem
                            pcall(function()
                                if elem and elem.get then o = elem:get() end
                            end)
                            check_objective(o)
                        end)
                    else
                        for _, o in ipairs(arr) do
                            check_objective(o)
                        end
                    end
                end
            end)
        end
        pcall(function()
            local objs = FindAllOf("Objective")
            if objs then
                for _, o in ipairs(objs) do
                    check_objective(o)
                end
            end
        end)

        -- Fallback via AScoringManager::GetObjectiveCompletionStatus if TArray reflection missed an objective
        if mgr and mgr:IsValid() then
            pcall(function()
                local a, b, c = {{}}, {{}}, {{}}
                mgr:GetObjectiveCompletionStatus(a, b, c)
                local done_cnt = read_out_param({{a, b, c}}, "ObjectivesComplete")
                if done_cnt ~= nil then
                    if last_scoring_objectives < 0 then
                        last_scoring_objectives = done_cnt
                    elseif done_cnt > last_scoring_objectives then
                        local delta = done_cnt - last_scoring_objectives
                        last_scoring_objectives = done_cnt
                        if not obj_found_new then
                            objectives_completed = objectives_completed + delta
                            if last_objective_name == "" then
                                last_objective_name = "Objective Completed"
                            end
                        end
                    end
                end
            end)
        end

        -- 5. Local Player Down (Officer Down)
        -- Handles all UE5 Ready or Not death/incapacitation states including immediate SpectatorPawn switch.
        local function is_pawn_spectator(p)
            if not p or not p:IsValid() then return false end
            local spec = false
            pcall(function()
                local fn = p:GetFullName()
                if fn and fn:lower():find("spectator", 1, true) then
                    spec = true
                end
            end)
            return spec
        end

        local function is_char_down(ch)
            if not ch or not ch:IsValid() or is_cdo(ch) then return false end
            local down = false
            pcall(function()
                if ch:IsDeadOrUnconscious() == true
                    or ch:IsDeadNotUnconscious() == true
                    or ch:IsIncapacitated() == true
                    or ch:IsDead() == true
                then
                    down = true
                end
            end)
            if not down then
                pcall(function()
                    local hc = ch.CharacterHealth
                    if hc and hc:IsValid() then
                        local hs = tonumber(hc.HealthStatus)
                        -- EPlayerHealthStatus: 0=Healthy, 1=Injured, 2=Downed, 3=Incapacitated, 4=Dead
                        if hs and (hs == 2 or hs == 3 or hs == 4) then
                            down = true
                        end
                    end
                end)
            end
            return down
        end

        local pawn_is_spec = is_pawn_spectator(my_pawn)
        if my_pawn and my_pawn:IsValid() and not pawn_is_spec then
            if is_char_down(my_pawn) then
                player_dead = true
            else
                had_live_pawn = true
                last_live_pawn = my_pawn
            end
        elseif had_live_pawn and not mission_ended then
            -- Pawn became nil or SpectatorPawn after playing alive in the mission
            if pawn_is_spec then
                player_dead = true
            elseif last_live_pawn and last_live_pawn:IsValid() and is_char_down(last_live_pawn) then
                player_dead = true
            end
        end

        if not player_dead and pc and pc:IsValid() then
            pcall(function()
                local ps = pc.PlayerState
                if ps and ps:IsValid() and not is_cdo(ps) then
                    if ps.bDeadToPointDamage == true then
                        player_dead = true
                    elseif tonumber(ps.Incapacitations) and tonumber(ps.Incapacitations) > 0 then
                        player_dead = true
                    elseif had_live_pawn and not mission_ended and ps.bIsSpectator == true then
                        player_dead = true
                    end
                end
            end)
        end
    end)

    write_state(phase, map_raw, map_name, mission_ended, player_dead)
end

local function schedule_next()
    if ExecuteInGameThreadWithDelay then
        ExecuteInGameThreadWithDelay(1000, function()
            poll_on_game_thread()
            schedule_next()
        end)
    elseif ExecuteWithDelay and ExecuteInGameThread then
        ExecuteWithDelay(1000, function()
            ExecuteInGameThread(function()
                poll_on_game_thread()
            end)
            schedule_next()
        end)
    end
end

print("[UpscaleBridge] Ready or Not telemetry bridge v5 loaded\n")
schedule_next()
"#,
        version = BRIDGE_SCRIPT_VERSION,
        state_path = state_path_escaped
    )
}
