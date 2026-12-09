use crate::client::{RiotApiClient, decode_presence_private};
use crate::lockfile::{LockfileData, default_lockfile_path, read_lockfile};
use crate::log_info::{
    ValorantLogInfo, default_shooter_log_path, is_shooter_log_fresh, read_shooter_log_info,
};
use crate::models::{
    EntitlementsResponse, MatchDetailsResponse, PresencePrivate, PresencesResponse,
    SessionLoopState, ValorantQueueMode, agent_display_name, map_display_name,
};
use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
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
                state,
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
                        }
                    }
                }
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
                if needs_id || needs_agent || needs_map {
                    let fresh_log =
                        read_shooter_log_info(log_path).unwrap_or_else(|_| log_info.clone());
                    let mut updated = current.clone();
                    let mut changed = false;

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
                        }
                    }

                    if changed {
                        *current = updated.clone();
                        emit_event(tx, waker, DetectorEvent::MatchMetadataUpdated(updated));
                    }
                }
            }
        }
        SessionLoopState::Menus | SessionLoopState::ClientIdle | SessionLoopState::Offline => {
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
        _ => {}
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
