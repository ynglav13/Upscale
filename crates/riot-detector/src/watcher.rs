use crate::client::{RiotApiClient, decode_presence_private};
use crate::lockfile::{LockfileData, default_lockfile_path, read_lockfile};
use crate::log_info::{
    ValorantLogInfo, default_shooter_log_path, is_shooter_log_fresh, read_shooter_log_info,
};
use crate::models::{
    CoreGameMatchResponse, EntitlementsResponse, LiveMatchPhase, LiveRoundOutcome,
    LiveTrackerPlayer, LiveTrackerSnapshot, MatchDetailsResponse, PlayerMmrSummary,
    PresencePrivate, PresencesResponse, RoundEndReason, SessionLoopState, ValorantQueueMode,
    agent_display_name, extract_player_mmr_summary, map_display_name,
};
use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{Connector, connect_async_tls_with_config};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW};
use windows::core::BOOL;

#[derive(Debug, Clone)]
pub struct ActiveMatchContext {
    pub match_id: String,
    pub player_puuid: String,
    pub map_name: String,
    pub agent_name: String,
    pub queue_mode: ValorantQueueMode,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone)]
pub enum DetectorEvent {
    StatusChanged {
        state: SessionLoopState,
        detail: String,
    },
    MatchStarted(ActiveMatchContext),
    MatchMetadataUpdated(ActiveMatchContext),
    MatchEnded {
        match_id: String,
    },
    MatchDetailsFetched {
        match_id: String,
        resolved_match_id: String,
        player_puuid: String,
        details: MatchDetailsResponse,
        clock_skew_ms: i64,
    },
    LiveTrackerUpdated(Option<LiveTrackerSnapshot>),
}

#[derive(Debug, Clone)]
pub enum MatchSyncStatus {
    Completed {
        resolved_match_id: String,
        player_puuid: String,
        details: MatchDetailsResponse,
        clock_skew_ms: i64,
    },
    StillInProgressOnServer {
        resolved_match_id: String,
        map_name: Option<String>,
        agent_name: Option<String>,
        queue_mode: Option<ValorantQueueMode>,
    },
    NotReadyYet,
}

pub type WakerCallback = Arc<dyn Fn() + Send + Sync>;

pub fn spawn_riot_watcher() -> UnboundedReceiver<DetectorEvent> {
    spawn_riot_watcher_with_waker(None)
}

pub fn spawn_riot_watcher_with_waker(
    waker: Option<WakerCallback>,
) -> UnboundedReceiver<DetectorEvent> {
    let (tx, rx) = unbounded_channel();
    std::thread::Builder::new()
        .name("upscale-riot-watcher".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(async move {
                watcher_loop(tx, waker).await;
            });
        })
        .expect("spawn riot watcher thread");
    rx
}

pub fn is_valorant_window_present() -> bool {
    let mut found = false;
    let ptr = &mut found as *mut bool as isize;
    unsafe {
        let _ = EnumWindows(Some(check_valorant_hwnd_proc), LPARAM(ptr));
    }
    found
}

unsafe extern "system" fn check_valorant_hwnd_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let found = unsafe { &mut *(lparam.0 as *mut bool) };
    let mut class_buf = [0u16; 64];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if class_len <= 0 {
        return true.into();
    }
    let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
    if class_name != "UnrealWindow" {
        return true.into();
    }
    let mut title_buf = [0u16; 128];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    if title_len <= 0 {
        return true.into();
    }
    let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
    if title.starts_with("VALORANT") {
        *found = true;
        return false.into();
    }
    true.into()
}

fn emit_event(
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
    ev: DetectorEvent,
) {
    let _ = tx.send(ev);
    if let Some(w) = waker {
        w();
    }
}

async fn watcher_loop(tx: UnboundedSender<DetectorEvent>, waker: Option<WakerCallback>) {
    let lock_path = default_lockfile_path();
    let log_path = default_shooter_log_path();
    let api = match RiotApiClient::new() {
        Ok(c) => c,
        Err(e) => {
            log::error!("Failed to create RiotApiClient: {}", e);
            return;
        }
    };

    let (notify_tx, mut notify_rx) = unbounded_channel::<()>();
    let _lock_watcher = setup_dir_watcher(&lock_path, notify_tx.clone());
    let _log_watcher = setup_dir_watcher(&log_path, notify_tx);

    let mut active_match: Option<ActiveMatchContext> = None;
    let mut last_state = SessionLoopState::Offline;

    loop {
        let lockfile = read_lockfile(&lock_path).ok().flatten();
        let Some(lockfile) = lockfile else {
            let val_running = is_valorant_window_present();
            let log_info = read_shooter_log_info(&log_path).unwrap_or_default();
            if val_running && !log_info.log_closed && is_shooter_log_fresh(&log_path, 180) {
                let state = state_from_str(log_info.last_loop_state.as_deref().unwrap_or("MENUS"));
                let map_raw = log_info.last_map_raw.as_deref().unwrap_or("");
                let queue_mode = log_info
                    .last_map_url
                    .as_deref()
                    .and_then(ValorantQueueMode::from_game_mode_url)
                    .unwrap_or(ValorantQueueMode::Custom);
                apply_resolved_state(
                    &api,
                    None,
                    None,
                    state,
                    map_raw,
                    queue_mode,
                    &log_path,
                    &log_info,
                    &tx,
                    &waker,
                    &mut active_match,
                    &mut last_state,
                )
                .await;
            } else {
                if last_state != SessionLoopState::Offline {
                    last_state = SessionLoopState::Offline;
                    clear_live_tracker(&tx, &waker);
                    emit_event(
                        &tx,
                        &waker,
                        DetectorEvent::StatusChanged {
                            state: SessionLoopState::Offline,
                            detail: "Waiting for Valorant".to_string(),
                        },
                    );
                }
                if let Some(ended) = active_match.take() {
                    emit_event(
                        &tx,
                        &waker,
                        DetectorEvent::MatchEnded {
                            match_id: ended.match_id.clone(),
                        },
                    );
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(2500)) => {}
                _ = notify_rx.recv() => {}
            }
            continue;
        };

        let log_info = read_shooter_log_info(&log_path).unwrap_or_default();
        match run_connected_session(
            &api,
            &lockfile,
            &log_info,
            &lock_path,
            &log_path,
            &tx,
            &waker,
            &mut active_match,
            &mut last_state,
        )
        .await
        {
            Ok(()) => {}
            Err(err) => {
                log::debug!("Riot Local WS disconnected: {}", err);
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_connected_session(
    api: &RiotApiClient,
    lockfile: &LockfileData,
    initial_log: &ValorantLogInfo,
    lock_path: &Path,
    log_path: &Path,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
    active_match: &mut Option<ActiveMatchContext>,
    last_state: &mut SessionLoopState,
) -> Result<()> {
    let mut ent = api.get_entitlements(lockfile).await?;
    if *last_state == SessionLoopState::Offline {
        *last_state = SessionLoopState::ClientIdle;
        emit_event(
            tx,
            waker,
            DetectorEvent::StatusChanged {
                state: SessionLoopState::ClientIdle,
                detail: "Riot Client Connected".to_string(),
            },
        );
    }

    let mut req = lockfile.ws_url().into_client_request()?;
    req.headers_mut().insert(
        "Authorization",
        RiotApiClient::basic_auth_header(lockfile).parse()?,
    );

    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .build()?;
    let (mut ws, _) =
        connect_async_tls_with_config(req, None, false, Some(Connector::NativeTls(tls))).await?;

    ws.send(Message::Text("[5, \"OnJsonApiEvent_chat_v4_presences\"]".into()))
        .await?;

    if let Ok(Some(pres)) = api.get_valorant_presence(lockfile, &ent.subject).await {
        let fresh_log = read_shooter_log_info(log_path).unwrap_or_else(|_| initial_log.clone());
        apply_presence_or_fallback(
            api,
            lockfile,
            &mut ent,
            Some(pres),
            log_path,
            &fresh_log,
            tx,
            waker,
            active_match,
            last_state,
        )
        .await;
    }

    let mut poll_tick = tokio::time::interval(Duration::from_millis(2500));
    loop {
        tokio::select! {
            msg = ws.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(pres) = extract_presence_from_ws(&text, &ent.subject) {
                            let fresh_log = read_shooter_log_info(log_path).unwrap_or_else(|_| initial_log.clone());
                            apply_presence_or_fallback(
                                api,
                                lockfile,
                                &mut ent,
                                Some(pres),
                                log_path,
                                &fresh_log,
                                tx,
                                waker,
                                active_match,
                                last_state,
                            )
                            .await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(e)) => return Err(e.into()),
                    _ => {}
                }
            }
            _ = poll_tick.tick() => {
                if read_lockfile(lock_path).ok().flatten().is_none() {
                    break;
                }
                let fresh_log = read_shooter_log_info(log_path).unwrap_or_else(|_| initial_log.clone());
                let pres = api.get_valorant_presence(lockfile, &ent.subject).await.ok().flatten();
                apply_presence_or_fallback(
                    api,
                    lockfile,
                    &mut ent,
                    pres,
                    log_path,
                    &fresh_log,
                    tx,
                    waker,
                    active_match,
                    last_state,
                )
                .await;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn apply_presence_or_fallback(
    api: &RiotApiClient,
    lockfile: &LockfileData,
    ent: &mut EntitlementsResponse,
    pres: Option<PresencePrivate>,
    log_path: &Path,
    log_info: &ValorantLogInfo,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
    active_match: &mut Option<ActiveMatchContext>,
    last_state: &mut SessionLoopState,
) {
    if let Ok(fresh_ent) = api.get_entitlements(lockfile).await {
        *ent = fresh_ent;
    }

    if let Some(p) = &pres {
        let loop_str = p.effective_loop_state();
        if !loop_str.is_empty() {
            let state = state_from_str(loop_str);
            let raw_map = p.effective_match_map();
            let q = p.effective_queue_id();
            let flow = p.effective_provisioning_flow();
            let mut mode = ValorantQueueMode::from_queue_and_flow(q, flow);
            if q.is_empty()
                && flow.is_empty()
                && let Some(log_mode) = log_info
                    .last_map_url
                    .as_deref()
                    .and_then(ValorantQueueMode::from_game_mode_url)
            {
                mode = log_mode;
            }
            let effective_map = if raw_map.is_empty() {
                log_info.last_map_raw.as_deref().unwrap_or("")
            } else {
                raw_map
            };
            apply_resolved_state(
                api,
                Some(lockfile),
                Some(ent),
                state.clone(),
                effective_map,
                mode,
                log_path,
                log_info,
                tx,
                waker,
                active_match,
                last_state,
            )
            .await;
            if state == SessionLoopState::InGame
                && let Some((ally_score, enemy_score)) = p.effective_match_scores()
            {
                record_live_score_update(ally_score, enemy_score, tx, waker);
            }
            return;
        }
    }

    let val_running = is_valorant_window_present();
    if !val_running {
        apply_resolved_state(
            api,
            Some(lockfile),
            Some(ent),
            SessionLoopState::ClientIdle,
            "",
            ValorantQueueMode::Custom,
            log_path,
            log_info,
            tx,
            waker,
            active_match,
            last_state,
        )
        .await;
        return;
    }

    let log_is_active = !log_info.log_closed && is_shooter_log_fresh(log_path, 180);
    let mut state = if log_is_active {
        state_from_str(log_info.last_loop_state.as_deref().unwrap_or("MENUS"))
    } else {
        SessionLoopState::ClientIdle
    };

    if state != SessionLoopState::InGame
        && let (Some(glz), Some(ver)) = (&log_info.glz_base_url, &log_info.client_version)
        && let Ok(Some(_)) = api.get_core_game_match_id(glz, ent, ver).await
    {
        state = SessionLoopState::InGame;
    }

    let raw_map = log_info.last_map_raw.as_deref().unwrap_or("");
    let mode = log_info
        .last_map_url
        .as_deref()
        .and_then(ValorantQueueMode::from_game_mode_url)
        .unwrap_or(ValorantQueueMode::Custom);

    apply_resolved_state(
        api,
        Some(lockfile),
        Some(ent),
        state,
        raw_map,
        mode,
        log_path,
        log_info,
        tx,
        waker,
        active_match,
        last_state,
    )
    .await;
}

#[allow(clippy::too_many_arguments)]
async fn apply_resolved_state(
    api: &RiotApiClient,
    lockfile: Option<&LockfileData>,
    ent: Option<&EntitlementsResponse>,
    new_state: SessionLoopState,
    raw_map: &str,
    queue_mode: ValorantQueueMode,
    log_path: &Path,
    log_info: &ValorantLogInfo,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
    active_match: &mut Option<ActiveMatchContext>,
    last_state: &mut SessionLoopState,
) {
    let initial_map = map_display_name(raw_map);

    if new_state != *last_state {
        *last_state = new_state.clone();
        let detail = match new_state {
            SessionLoopState::InGame => {
                format!("In Match · {} ({})", initial_map, queue_mode.display_name())
            }
            SessionLoopState::Pregame => format!("Agent Select · {}", queue_mode.display_name()),
            SessionLoopState::Menus => "In Lobby".to_string(),
            SessionLoopState::ClientIdle => "Riot Client Connected".to_string(),
            SessionLoopState::Offline => "Waiting for Valorant".to_string(),
        };
        emit_event(
            tx,
            waker,
            DetectorEvent::StatusChanged {
                state: new_state.clone(),
                detail,
            },
        );
    }

    match new_state {
        SessionLoopState::Pregame => {
            if let Some(ent) = ent {
                let fresh_log = read_shooter_log_info(log_path).unwrap_or_else(|_| log_info.clone());
                maybe_spawn_pregame_tracker(
                    api,
                    ent,
                    &fresh_log,
                    queue_mode.display_name(),
                    tx,
                    waker,
                );
            }
        }
        SessionLoopState::InGame if active_match.is_none() => {
            let fresh_log = read_shooter_log_info(log_path).unwrap_or_else(|_| log_info.clone());
            let started_at_ms = chrono::Utc::now().timestamp_millis();
            let mut match_id = fresh_log
                .last_core_match_id
                .clone()
                .unwrap_or_else(|| format!("local_{}", started_at_ms));
            let mut resolved_map = if !raw_map.is_empty() {
                initial_map
            } else if let Some(m) = &fresh_log.last_map_raw {
                map_display_name(m)
            } else {
                "Unknown Map".to_string()
            };
            let mut resolved_agent = "Unknown".to_string();
            let mut resolved_mode = queue_mode.clone();
            let mut puuid = fresh_log.puuid.clone().unwrap_or_default();
            let mut prefetched_cg: Option<CoreGameMatchResponse> = None;

            if let Some(ent) = ent {
                puuid = ent.subject.clone();
                if let (Some(glz), Some(ver)) =
                    (&fresh_log.glz_base_url, &fresh_log.client_version)
                {
                    let mut queried_id = api
                        .get_core_game_match_id(glz, ent, ver)
                        .await
                        .ok()
                        .flatten();
                    if queried_id.is_none() {
                        tokio::time::sleep(Duration::from_millis(600)).await;
                        queried_id = api
                            .get_core_game_match_id(glz, ent, ver)
                            .await
                            .ok()
                            .flatten();
                    }
                    if let Some(id) = queried_id {
                        match_id = id.clone();
                        if let Ok(Some(cg)) = api.get_core_game_match_opt(glz, &id, ent, ver).await
                        {
                            apply_core_game_fields(
                                &cg,
                                &ent.subject,
                                &mut resolved_map,
                                &mut resolved_agent,
                                &mut resolved_mode,
                            );
                            prefetched_cg = Some(cg);
                        }
                    }
                }
            }

            if let Some(ent) = ent
                && !match_id.starts_with("local_")
            {
                maybe_spawn_core_game_tracker(
                    api,
                    ent,
                    &fresh_log,
                    &match_id,
                    prefetched_cg,
                    &resolved_map,
                    resolved_mode.display_name(),
                    tx,
                    waker,
                );
            }

            let detail = format!(
                "In Match · {} ({})",
                resolved_map,
                resolved_mode.display_name()
            );
            emit_event(
                tx,
                waker,
                DetectorEvent::StatusChanged {
                    state: SessionLoopState::InGame,
                    detail,
                },
            );

            let ctx = ActiveMatchContext {
                match_id,
                player_puuid: puuid,
                map_name: resolved_map,
                agent_name: resolved_agent,
                queue_mode: resolved_mode,
                started_at_ms,
            };
            *active_match = Some(ctx.clone());
            emit_event(tx, waker, DetectorEvent::MatchStarted(ctx));
        }
        SessionLoopState::InGame => {
            if let Some(current) = active_match.as_mut() {
                let needs_id = current.match_id.starts_with("local_");
                let needs_agent =
                    current.agent_name == "Unknown" || current.agent_name.is_empty();
                let needs_map = current.map_name == "Unknown Map";
                let needs_tracker = !current.match_id.starts_with("local_")
                    && !tracker_has_key(&format!("ingame:{}", current.match_id));

                if needs_id || needs_agent || needs_map || needs_tracker {
                    let fresh_log =
                        read_shooter_log_info(log_path).unwrap_or_else(|_| log_info.clone());
                    let mut updated = current.clone();
                    let mut changed = false;
                    let mut prefetched_cg: Option<CoreGameMatchResponse> = None;

                    if updated.match_id.starts_with("local_")
                        && let Some(log_id) = &fresh_log.last_core_match_id
                    {
                        updated.match_id = log_id.clone();
                        changed = true;
                    }
                    if updated.map_name == "Unknown Map"
                        && let Some(m) = &fresh_log.last_map_raw
                    {
                        let mapped = map_display_name(m);
                        if mapped != "Unknown Map" {
                            updated.map_name = mapped;
                            changed = true;
                        }
                    }

                    if let Some(ent) = ent
                        && let (Some(glz), Some(ver)) =
                            (&fresh_log.glz_base_url, &fresh_log.client_version)
                    {
                        if updated.match_id.starts_with("local_")
                            && let Ok(Some(id)) = api.get_core_game_match_id(glz, ent, ver).await
                        {
                            updated.match_id = id;
                            changed = true;
                        }
                        if !updated.match_id.starts_with("local_")
                            && let Ok(Some(cg)) = api
                                .get_core_game_match_opt(glz, &updated.match_id, ent, ver)
                                .await
                        {
                            let mut next_map = updated.map_name.clone();
                            let mut next_agent = updated.agent_name.clone();
                            let mut next_mode = updated.queue_mode.clone();
                            apply_core_game_fields(
                                &cg,
                                &ent.subject,
                                &mut next_map,
                                &mut next_agent,
                                &mut next_mode,
                            );
                            if next_map != updated.map_name && next_map != "Unknown Map" {
                                updated.map_name = next_map;
                                changed = true;
                            }
                            if next_agent != updated.agent_name && next_agent != "Unknown" {
                                updated.agent_name = next_agent;
                                changed = true;
                            }
                            if next_mode != updated.queue_mode {
                                updated.queue_mode = next_mode;
                                changed = true;
                            }
                            prefetched_cg = Some(cg);
                        }
                    }

                    if let Some(ent) = ent
                        && !updated.match_id.starts_with("local_")
                    {
                        maybe_spawn_core_game_tracker(
                            api,
                            ent,
                            &fresh_log,
                            &updated.match_id,
                            prefetched_cg,
                            &updated.map_name,
                            updated.queue_mode.display_name(),
                            tx,
                            waker,
                        );
                    }

                    if changed {
                        *current = updated.clone();
                        emit_event(tx, waker, DetectorEvent::MatchMetadataUpdated(updated));
                    }
                }
            }
        }
        SessionLoopState::Menus | SessionLoopState::ClientIdle | SessionLoopState::Offline => {
            clear_live_tracker(tx, waker);
            if let Some(ended) = active_match.take() {
                emit_event(
                    tx,
                    waker,
                    DetectorEvent::MatchEnded {
                        match_id: ended.match_id.clone(),
                    },
                );
                if let Some(ent) = ent {
                    let fresh_ent = if let Some(lf) = lockfile {
                        api.get_entitlements(lf).await.unwrap_or_else(|_| ent.clone())
                    } else {
                        ent.clone()
                    };
                    let api_clone = api.clone();
                    let log_clone =
                        read_shooter_log_info(log_path).unwrap_or_else(|_| log_info.clone());
                    let tx_clone = tx.clone();
                    let waker_clone = waker.clone();
                    tokio::spawn(async move {
                        fetch_post_match_with_retry(
                            api_clone,
                            fresh_ent,
                            log_clone,
                            ended.match_id,
                            ended.started_at_ms,
                            ended.player_puuid,
                            tx_clone,
                            waker_clone,
                        )
                        .await;
                    });
                }
            }
        }
    }
}

#[derive(Default)]
struct TrackerFetchState {
    active_key: Option<String>,
    last_pregame_poll: Option<Instant>,
    name_cache: HashMap<String, (String, String)>,
    mmr_cache: HashMap<String, PlayerMmrSummary>,
    ally_score: u32,
    enemy_score: u32,
    ally_started_attack: Option<bool>,
    round_history: Vec<LiveRoundOutcome>,
    last_ingame_snapshot: Option<LiveTrackerSnapshot>,
}

fn tracker_state() -> &'static Mutex<TrackerFetchState> {
    static STATE: OnceLock<Mutex<TrackerFetchState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(TrackerFetchState::default()))
}

fn tracker_has_key(key: &str) -> bool {
    tracker_state()
        .lock()
        .map(|s| s.active_key.as_deref() == Some(key))
        .unwrap_or(false)
}

fn compute_round_attacking(round_num: u32, started_attack: Option<bool>) -> bool {
    let start_atk = started_attack.unwrap_or(true);
    if round_num <= 12 {
        start_atk
    } else if round_num <= 24 {
        !start_atk
    } else {
        ((round_num - 25) % 2 == 0) == start_atk
    }
}

fn record_live_score_update(
    new_ally: u32,
    new_enemy: u32,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
) {
    let updated_snap = {
        let Ok(mut st) = tracker_state().lock() else {
            return;
        };
        // Reset if a brand-new match started with 0-0 scores.
        if new_ally < st.ally_score || new_enemy < st.enemy_score {
            st.ally_score = 0;
            st.enemy_score = 0;
            st.round_history.clear();
        }

        let ally_delta = new_ally.saturating_sub(st.ally_score);
        let enemy_delta = new_enemy.saturating_sub(st.enemy_score);
        if ally_delta == 0 && enemy_delta == 0 {
            return;
        }

        let started_atk = st.ally_started_attack;
        for _ in 0..ally_delta {
            let round_num = (st.round_history.len() as u32) + 1;
            st.round_history.push(LiveRoundOutcome {
                round_num,
                ally_won: true,
                ally_attacking: compute_round_attacking(round_num, started_atk),
                reason: RoundEndReason::Unknown,
            });
        }
        for _ in 0..enemy_delta {
            let round_num = (st.round_history.len() as u32) + 1;
            st.round_history.push(LiveRoundOutcome {
                round_num,
                ally_won: false,
                ally_attacking: compute_round_attacking(round_num, started_atk),
                reason: RoundEndReason::Unknown,
            });
        }
        st.ally_score = new_ally;
        st.enemy_score = new_enemy;

        let ally_score = st.ally_score;
        let enemy_score = st.enemy_score;
        let ally_started_attack = st.ally_started_attack;
        let round_history = st.round_history.clone();

        if let Some(snap) = st.last_ingame_snapshot.as_mut() {
            snap.ally_score = ally_score;
            snap.enemy_score = enemy_score;
            snap.ally_started_attack = ally_started_attack;
            snap.round_history = round_history;
            snap.updated_at_ms = chrono::Utc::now().timestamp_millis();
            Some(snap.clone())
        } else {
            None
        }
    };

    if let Some(snap) = updated_snap {
        emit_event(tx, waker, DetectorEvent::LiveTrackerUpdated(Some(snap)));
    }
}

fn clear_live_tracker(tx: &UnboundedSender<DetectorEvent>, waker: &Option<WakerCallback>) {
    let had_active = if let Ok(mut s) = tracker_state().lock() {
        let was_active = s.active_key.take().is_some()
            || s.last_pregame_poll.take().is_some()
            || s.last_ingame_snapshot.take().is_some();
        s.ally_score = 0;
        s.enemy_score = 0;
        s.ally_started_attack = None;
        s.round_history.clear();
        // Clear MMR cache between matches so post-game RR updates show up fresh next match.
        s.mmr_cache.clear();
        if s.name_cache.len() > 80 {
            s.name_cache.clear();
        }
        was_active
    } else {
        false
    };
    if had_active {
        emit_event(tx, waker, DetectorEvent::LiveTrackerUpdated(None));
    }
}

fn resolve_pd_url(log_info: &ValorantLogInfo) -> Option<String> {
    if let Some(pd) = &log_info.pd_base_url {
        return Some(pd.clone());
    }
    let glz = log_info.glz_base_url.as_deref()?;
    // Example: https://glz-ap-1.ap.a.pvp.net -> https://pd.ap.a.pvp.net
    let host = glz.strip_prefix("https://").unwrap_or(glz);
    let (_, rest) = host.split_once('.')?;
    if rest.contains("pvp.net") {
        Some(format!("https://pd.{}", rest))
    } else {
        None
    }
}

fn maybe_spawn_pregame_tracker(
    api: &RiotApiClient,
    ent: &EntitlementsResponse,
    log_info: &ValorantLogInfo,
    fallback_mode: &str,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
) {
    let (Some(glz), Some(pd), Some(ver)) = (
        log_info.glz_base_url.clone(),
        resolve_pd_url(log_info),
        log_info.client_version.clone(),
    ) else {
        return;
    };

    {
        let Ok(mut st) = tracker_state().lock() else {
            return;
        };
        if let Some(last) = st.last_pregame_poll
            && last.elapsed() < Duration::from_secs(4)
        {
            return;
        }
        st.last_pregame_poll = Some(Instant::now());
    }

    let api_c = api.clone();
    let ent_c = ent.clone();
    let fallback_mode = fallback_mode.to_string();
    let tx_c = tx.clone();
    let waker_c = waker.clone();

    tokio::spawn(async move {
        let Ok(Some(match_id)) = api_c.get_pregame_match_id(&glz, &ent_c, &ver).await else {
            return;
        };
        let Ok(Some(pg)) = api_c
            .get_pregame_match_opt(&glz, &match_id, &ent_c, &ver)
            .await
        else {
            return;
        };

        let key = format!("pregame:{}", match_id);
        if let Ok(mut st) = tracker_state().lock() {
            if st.active_key.as_deref().is_some_and(|k| k.starts_with("ingame:")) {
                return;
            }
            st.active_key = Some(key.clone());
        }

        let raw_players = pg
            .ally_team
            .as_ref()
            .map(|t| t.players.as_slice())
            .unwrap_or(&[]);
        if raw_players.is_empty() {
            return;
        }

        let map_name = if pg.map_id.is_empty() {
            "Agent Select".to_string()
        } else {
            map_display_name(&pg.map_id)
        };
        let queue_mode = if !pg.queue_id.is_empty() || !pg.provisioning_flow_id.is_empty() {
            ValorantQueueMode::from_queue_and_flow(&pg.queue_id, &pg.provisioning_flow_id)
                .display_name()
                .to_string()
        } else {
            fallback_mode
        };

        let puuids: Vec<String> = raw_players.iter().map(|p| p.subject.clone()).collect();
        fetch_and_cache_names(&api_c, &pd, &puuids, &ent_c, &ver).await;

        let build_snap = |mmr_loaded: bool| {
            let (names, mmrs) = snapshot_caches();
            let mut allies: Vec<LiveTrackerPlayer> = raw_players
                .iter()
                .map(|p| {
                    let (gn, tl) = names
                        .get(&p.subject)
                        .cloned()
                        .unwrap_or_default();
                    let mmr = mmrs.get(&p.subject).cloned().unwrap_or_default();
                    let ident = p.player_identity.as_ref();
                    let agent = if p.character_id.is_empty() {
                        "Selecting...".to_string()
                    } else {
                        agent_display_name(&p.character_id)
                    };
                    LiveTrackerPlayer {
                        puuid: p.subject.clone(),
                        game_name: gn,
                        tag_line: tl,
                        is_self: p.subject == ent_c.subject,
                        is_ally: true,
                        incognito: ident.is_some_and(|i| i.incognito),
                        agent_name: agent,
                        agent_locked: p.character_selection_state.eq_ignore_ascii_case("locked"),
                        account_level: ident.map(|i| i.account_level).unwrap_or(0),
                        current_tier: mmr.current_tier,
                        current_rr: mmr.current_rr,
                        last_rr_delta: mmr.last_rr_delta,
                        peak_tier: mmr.peak_tier,
                        season_wins: mmr.season_wins,
                        season_games: mmr.season_games,
                        leaderboard_rank: mmr.leaderboard_rank,
                    }
                })
                .collect();
            allies.sort_by_key(|p| !p.is_self);

            LiveTrackerSnapshot {
                match_id: match_id.clone(),
                phase: LiveMatchPhase::Pregame,
                map_name: map_name.clone(),
                queue_mode: queue_mode.clone(),
                self_puuid: ent_c.subject.clone(),
                allies,
                enemies: Vec::new(),
                ally_score: 0,
                enemy_score: 0,
                ally_started_attack: None,
                round_history: Vec::new(),
                mmr_loaded,
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            }
        };

        let missing_mmr = find_uncached_mmr_puuids(&puuids);
        emit_event(
            &tx_c,
            &waker_c,
            DetectorEvent::LiveTrackerUpdated(Some(build_snap(missing_mmr.is_empty()))),
        );

        if !missing_mmr.is_empty() {
            fetch_and_cache_mmrs(&api_c, &pd, &missing_mmr, &ent_c, &ver, &key).await;
            if tracker_has_key(&key) {
                emit_event(
                    &tx_c,
                    &waker_c,
                    DetectorEvent::LiveTrackerUpdated(Some(build_snap(true))),
                );
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn maybe_spawn_core_game_tracker(
    api: &RiotApiClient,
    ent: &EntitlementsResponse,
    log_info: &ValorantLogInfo,
    match_id: &str,
    prefetched_cg: Option<CoreGameMatchResponse>,
    fallback_map: &str,
    fallback_mode: &str,
    tx: &UnboundedSender<DetectorEvent>,
    waker: &Option<WakerCallback>,
) {
    let (Some(glz), Some(pd), Some(ver)) = (
        log_info.glz_base_url.clone(),
        resolve_pd_url(log_info),
        log_info.client_version.clone(),
    ) else {
        return;
    };

    let key = format!("ingame:{}", match_id);
    {
        let Ok(mut st) = tracker_state().lock() else {
            return;
        };
        if st.active_key.as_deref() == Some(key.as_str()) {
            return;
        }
        st.active_key = Some(key.clone());
        st.ally_score = 0;
        st.enemy_score = 0;
        st.ally_started_attack = None;
        st.round_history.clear();
        st.last_ingame_snapshot = None;
    }

    let api_c = api.clone();
    let ent_c = ent.clone();
    let match_id = match_id.to_string();
    let fallback_map = fallback_map.to_string();
    let fallback_mode = fallback_mode.to_string();
    let tx_c = tx.clone();
    let waker_c = waker.clone();

    tokio::spawn(async move {
        let cg = match prefetched_cg {
            Some(c) => c,
            None => match api_c
                .get_core_game_match_opt(&glz, &match_id, &ent_c, &ver)
                .await
            {
                Ok(Some(c)) => c,
                _ => {
                    if let Ok(mut st) = tracker_state().lock()
                        && st.active_key.as_deref() == Some(key.as_str())
                    {
                        st.active_key = None;
                    }
                    return;
                }
            },
        };

        if cg.players.is_empty() {
            if let Ok(mut st) = tracker_state().lock()
                && st.active_key.as_deref() == Some(key.as_str())
            {
                st.active_key = None;
            }
            return;
        }

        let map_name = if cg.map_id.is_empty() {
            fallback_map
        } else {
            map_display_name(&cg.map_id)
        };
        let queue_mode = {
            let q = cg
                .matchmaking_data
                .as_ref()
                .map(|m| m.queue_id.as_str())
                .unwrap_or("");
            if !q.is_empty() || !cg.provisioning_flow.is_empty() {
                ValorantQueueMode::from_queue_and_flow(q, &cg.provisioning_flow)
                    .display_name()
                    .to_string()
            } else {
                fallback_mode
            }
        };

        let self_team_id = cg
            .players
            .iter()
            .find(|p| p.subject == ent_c.subject)
            .map(|p| p.team_id.clone())
            .unwrap_or_default();

        // In Valorant CoreGame API, Red team attacks first half (R1-R12) and Blue defends first half.
        let started_attack = if self_team_id.eq_ignore_ascii_case("Red") {
            Some(true)
        } else if self_team_id.eq_ignore_ascii_case("Blue") {
            Some(false)
        } else {
            None
        };
        if let Ok(mut st) = tracker_state().lock()
            && st.active_key.as_deref() == Some(key.as_str())
        {
            st.ally_started_attack = started_attack;
            for r in &mut st.round_history {
                r.ally_attacking = compute_round_attacking(r.round_num, started_attack);
            }
        }

        let puuids: Vec<String> = cg.players.iter().map(|p| p.subject.clone()).collect();

        let build_and_store_snap = |mmr_loaded: bool| {
            let (names, mmrs) = snapshot_caches();
            let mut allies = Vec::new();
            let mut enemies = Vec::new();

            for p in &cg.players {
                let (gn, tl) = names.get(&p.subject).cloned().unwrap_or_default();
                let mmr = mmrs.get(&p.subject).cloned().unwrap_or_default();
                let ident = p.player_identity.as_ref();
                let is_self = p.subject == ent_c.subject;
                let is_ally = is_self
                    || (!self_team_id.is_empty()
                        && p.team_id.eq_ignore_ascii_case(&self_team_id));
                let agent = if p.character_id.is_empty() {
                    "Agent".to_string()
                } else {
                    agent_display_name(&p.character_id)
                };
                let player = LiveTrackerPlayer {
                    puuid: p.subject.clone(),
                    game_name: gn,
                    tag_line: tl,
                    is_self,
                    is_ally,
                    incognito: ident.is_some_and(|i| i.incognito),
                    agent_name: agent,
                    agent_locked: true,
                    account_level: ident.map(|i| i.account_level).unwrap_or(0),
                    current_tier: mmr.current_tier,
                    current_rr: mmr.current_rr,
                    last_rr_delta: mmr.last_rr_delta,
                    peak_tier: mmr.peak_tier,
                    season_wins: mmr.season_wins,
                    season_games: mmr.season_games,
                    leaderboard_rank: mmr.leaderboard_rank,
                };
                if is_ally {
                    allies.push(player);
                } else {
                    enemies.push(player);
                }
            }
            allies.sort_by_key(|p| !p.is_self);

            let (ally_score, enemy_score, ally_started_attack, round_history) = tracker_state()
                .lock()
                .map(|s| {
                    (
                        s.ally_score,
                        s.enemy_score,
                        s.ally_started_attack,
                        s.round_history.clone(),
                    )
                })
                .unwrap_or((0, 0, started_attack, Vec::new()));

            let snap = LiveTrackerSnapshot {
                match_id: match_id.clone(),
                phase: LiveMatchPhase::InGame,
                map_name: map_name.clone(),
                queue_mode: queue_mode.clone(),
                self_puuid: ent_c.subject.clone(),
                allies,
                enemies,
                ally_score,
                enemy_score,
                ally_started_attack,
                round_history,
                mmr_loaded,
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            };
            if let Ok(mut st) = tracker_state().lock()
                && st.active_key.as_deref() == Some(key.as_str())
            {
                st.last_ingame_snapshot = Some(snap.clone());
            }
            snap
        };

        // Emit immediately so Hold-TAB works even while names/MMRs are still loading.
        if tracker_has_key(&key) {
            emit_event(
                &tx_c,
                &waker_c,
                DetectorEvent::LiveTrackerUpdated(Some(build_and_store_snap(false))),
            );
        }

        fetch_and_cache_names(&api_c, &pd, &puuids, &ent_c, &ver).await;

        let missing_mmr = find_uncached_mmr_puuids(&puuids);
        if tracker_has_key(&key) {
            emit_event(
                &tx_c,
                &waker_c,
                DetectorEvent::LiveTrackerUpdated(Some(build_and_store_snap(
                    missing_mmr.is_empty(),
                ))),
            );
        }

        if !missing_mmr.is_empty() {
            fetch_and_cache_mmrs(&api_c, &pd, &missing_mmr, &ent_c, &ver, &key).await;
            if tracker_has_key(&key) {
                emit_event(
                    &tx_c,
                    &waker_c,
                    DetectorEvent::LiveTrackerUpdated(Some(build_and_store_snap(true))),
                );
            }
        }
    });
}

fn snapshot_caches() -> (
    HashMap<String, (String, String)>,
    HashMap<String, PlayerMmrSummary>,
) {
    tracker_state()
        .lock()
        .map(|s| (s.name_cache.clone(), s.mmr_cache.clone()))
        .unwrap_or_default()
}

fn find_uncached_mmr_puuids(puuids: &[String]) -> Vec<String> {
    let Ok(st) = tracker_state().lock() else {
        return puuids.to_vec();
    };
    puuids
        .iter()
        .filter(|id| !st.mmr_cache.contains_key(*id))
        .cloned()
        .collect()
}

async fn fetch_and_cache_names(
    api: &RiotApiClient,
    pd: &str,
    puuids: &[String],
    ent: &EntitlementsResponse,
    ver: &str,
) {
    let missing: Vec<String> = if let Ok(st) = tracker_state().lock() {
        puuids
            .iter()
            .filter(|id| !st.name_cache.contains_key(*id))
            .cloned()
            .collect()
    } else {
        puuids.to_vec()
    };

    if missing.is_empty() {
        return;
    }

    if let Ok(entries) = api.get_player_names(pd, &missing, ent, ver).await
        && let Ok(mut st) = tracker_state().lock()
    {
        for e in entries {
            st.name_cache.insert(e.subject, (e.game_name, e.tag_line));
        }
    }
}

async fn fetch_and_cache_mmrs(
    api: &RiotApiClient,
    pd: &str,
    puuids: &[String],
    ent: &EntitlementsResponse,
    ver: &str,
    expected_key: &str,
) {
    for (idx, puuid) in puuids.iter().enumerate() {
        if !tracker_has_key(expected_key) {
            break;
        }
        if idx > 0 {
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        if let Ok(Some(mmr)) = api.get_player_mmr_opt(pd, puuid, ent, ver).await {
            let summary = extract_player_mmr_summary(&mmr);
            if let Ok(mut st) = tracker_state().lock() {
                st.mmr_cache.insert(puuid.clone(), summary);
            }
        }
    }
}

fn apply_core_game_fields(
    cg: &crate::models::CoreGameMatchResponse,
    player_puuid: &str,
    map_name: &mut String,
    agent_name: &mut String,
    queue_mode: &mut ValorantQueueMode,
) {
    if !cg.map_id.is_empty() {
        *map_name = map_display_name(&cg.map_id);
    }
    let q = cg
        .matchmaking_data
        .as_ref()
        .map(|m| m.queue_id.as_str())
        .unwrap_or("");
    if !q.is_empty() || !cg.provisioning_flow.is_empty() {
        *queue_mode = ValorantQueueMode::from_queue_and_flow(q, &cg.provisioning_flow);
    } else if !cg.mode_id.is_empty()
        && let Some(mode) = ValorantQueueMode::from_game_mode_url(&cg.mode_id)
    {
        *queue_mode = mode;
    }
    if let Some(p) = cg.players.iter().find(|p| p.subject == player_puuid) {
        let name = agent_display_name(&p.character_id);
        if name != "Unknown" && !name.is_empty() {
            *agent_name = name;
        }
    }
}

async fn resolve_match_id_via_history(
    api: &RiotApiClient,
    pd: &str,
    glz: Option<&str>,
    ent: &EntitlementsResponse,
    ver: &str,
    started_at_ms: i64,
) -> Option<String> {
    if let Some(glz_url) = glz
        && let Ok(Some(live_id)) = api.get_core_game_match_id(glz_url, ent, ver).await
    {
        return Some(live_id);
    }
    let history = api.get_match_history(pd, &ent.subject, ent, ver).await.ok()?;
    history
        .history
        .into_iter()
        .filter(|entry| {
            entry.game_start_time > 0
                && entry.game_start_time <= started_at_ms + 45_000
                && started_at_ms - entry.game_start_time <= 45 * 60 * 1000
        })
        .min_by_key(|entry| (started_at_ms - entry.game_start_time).abs())
        .map(|entry| entry.match_id)
}

#[allow(clippy::too_many_arguments)]
async fn fetch_post_match_with_retry(
    api: RiotApiClient,
    ent: EntitlementsResponse,
    log_info: ValorantLogInfo,
    original_match_id: String,
    started_at_ms: i64,
    player_puuid: String,
    tx: UnboundedSender<DetectorEvent>,
    waker: Option<WakerCallback>,
) {
    let (Some(pd), Some(ver)) = (log_info.pd_base_url, log_info.client_version) else {
        return;
    };
    let mut current_ent = ent;
    let mut target_match_id = original_match_id.clone();
    let delays = [
        2u64, 5, 10, 15, 15, 15, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20,
        20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20, 20,
        20, 20, 20, 20, 20, 20, 20,
    ];
    for delay in delays {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        if let Ok(Some(lf)) = read_lockfile(&default_lockfile_path())
            && let Ok(fresh) = api.get_entitlements(&lf).await
        {
            current_ent = fresh;
        }
        if target_match_id.starts_with("local_")
            && let Some(found) = resolve_match_id_via_history(
                &api,
                &pd,
                log_info.glz_base_url.as_deref(),
                &current_ent,
                &ver,
                started_at_ms,
            )
            .await
        {
            target_match_id = found;
        }
        if target_match_id.starts_with("local_") {
            continue;
        }
        if let Ok(Some((details, skew))) = api
            .get_match_details_opt(&pd, &target_match_id, &current_ent, &ver)
            .await
            && details.match_info.is_completed
        {
            let puuid = if player_puuid.is_empty() {
                current_ent.subject.clone()
            } else {
                player_puuid
            };
            emit_event(
                &tx,
                &waker,
                DetectorEvent::MatchDetailsFetched {
                    match_id: original_match_id,
                    resolved_match_id: target_match_id,
                    player_puuid: puuid,
                    details,
                    clock_skew_ms: skew,
                },
            );
            return;
        }
    }
}

pub fn probe_match_details_blocking(match_id: &str, started_at_ms: i64) -> Result<MatchSyncStatus> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        let lf = read_lockfile(&default_lockfile_path())?
            .ok_or_else(|| anyhow::anyhow!("Riot Client is not running"))?;
        let log_info = read_shooter_log_info(&default_shooter_log_path())?;
        let (Some(pd), Some(ver)) = (log_info.pd_base_url, log_info.client_version) else {
            anyhow::bail!("Valorant log metadata missing");
        };
        let api = RiotApiClient::new()?;
        let ent = api
            .get_entitlements(&lf)
            .await
            .map_err(|_| anyhow::anyhow!("Riot Client is not running (open Riot Client to sync K/D/A)"))?;

        let mut resolved_id = match_id.to_string();
        if resolved_id.starts_with("local_")
            && let Some(found) = resolve_match_id_via_history(
                &api,
                &pd,
                log_info.glz_base_url.as_deref(),
                &ent,
                &ver,
                started_at_ms,
            )
            .await
        {
            resolved_id = found;
        }

        if resolved_id.starts_with("local_") {
            return Ok(MatchSyncStatus::NotReadyYet);
        }

        if let Some((details, skew)) = api
            .get_match_details_opt(&pd, &resolved_id, &ent, &ver)
            .await?
            && details.match_info.is_completed
        {
            return Ok(MatchSyncStatus::Completed {
                resolved_match_id: resolved_id,
                player_puuid: ent.subject,
                details,
                clock_skew_ms: skew,
            });
        }

        if let Some(glz) = &log_info.glz_base_url
            && let Ok(Some(cg)) = api
                .get_core_game_match_opt(glz, &resolved_id, &ent, &ver)
                .await
        {
            let mut map_name = String::new();
            let mut agent_name = String::new();
            let mut queue_mode = ValorantQueueMode::Custom;
            apply_core_game_fields(
                &cg,
                &ent.subject,
                &mut map_name,
                &mut agent_name,
                &mut queue_mode,
            );
            return Ok(MatchSyncStatus::StillInProgressOnServer {
                resolved_match_id: resolved_id,
                map_name: (!map_name.is_empty() && map_name != "Unknown Map")
                    .then_some(map_name),
                agent_name: (!agent_name.is_empty() && agent_name != "Unknown")
                    .then_some(agent_name),
                queue_mode: Some(queue_mode),
            });
        }

        Ok(MatchSyncStatus::NotReadyYet)
    })
}

pub fn fetch_match_details_once_blocking(
    match_id: &str,
) -> Result<(String, MatchDetailsResponse, i64)> {
    match probe_match_details_blocking(match_id, chrono::Utc::now().timestamp_millis())? {
        MatchSyncStatus::Completed {
            player_puuid,
            details,
            clock_skew_ms,
            ..
        } => Ok((player_puuid, details, clock_skew_ms)),
        MatchSyncStatus::StillInProgressOnServer { .. } => {
            anyhow::bail!("Match is still in progress on Riot server")
        }
        MatchSyncStatus::NotReadyYet => {
            anyhow::bail!("Match stats are not ready yet")
        }
    }
}

fn state_from_str(s: &str) -> SessionLoopState {
    match s.trim() {
        "PREGAME" => SessionLoopState::Pregame,
        "INGAME" => SessionLoopState::InGame,
        "MENUS" => SessionLoopState::Menus,
        _ => SessionLoopState::ClientIdle,
    }
}

fn extract_presence_from_ws(text: &str, puuid: &str) -> Option<PresencePrivate> {
    let val: serde_json::Value = serde_json::from_str(text).ok()?;
    let arr = val.as_array()?;
    let payload = arr.get(2)?;
    let data = payload.get("data")?;
    let pres_resp: PresencesResponse = serde_json::from_value(data.clone()).ok()?;
    for entry in pres_resp.presences {
        if entry.puuid == puuid
            && entry.product.eq_ignore_ascii_case("valorant")
            && let Some(priv_b64) = entry.private
            && let Ok(parsed) = decode_presence_private(&priv_b64)
        {
            return Some(parsed);
        }
    }
    None
}

fn setup_dir_watcher(
    file_path: &Path,
    notify_tx: UnboundedSender<()>,
) -> Option<RecommendedWatcher> {
    let watch_dir = file_path.parent()?.to_path_buf();
    let _ = std::fs::create_dir_all(&watch_dir);
    let mut watcher =
        notify::recommended_watcher(move |res: std::result::Result<Event, notify::Error>| {
            if res.is_ok() {
                let _ = notify_tx.send(());
            }
        })
        .ok()?;
    let _ = watcher.watch(&watch_dir, RecursiveMode::NonRecursive);
    Some(watcher)
}
