use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const OPCODE_HANDSHAKE: u32 = 0;
const OPCODE_FRAME: u32 = 1;
const OPCODE_CLOSE: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcButton {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcActivity {
    pub details: String,
    pub state: String,
    pub start_epoch_secs: Option<i64>,
    pub large_image: String,
    pub large_text: String,
    pub buttons: Vec<RpcButton>,
}

enum RpcCommand {
    Update {
        enabled: bool,
        client_id: String,
        activity: RpcActivity,
    },
    Shutdown,
}

pub struct DiscordRpc {
    tx: Sender<RpcCommand>,
    worker: Option<JoinHandle<()>>,
    last_sent: Option<(bool, String, RpcActivity)>,
}

impl DiscordRpc {
    pub fn spawn() -> Self {
        let (tx, rx) = channel();
        let worker = thread::spawn(move || rpc_worker_loop(rx));
        Self {
            tx,
            worker: Some(worker),
            last_sent: None,
        }
    }

    pub fn update(&mut self, enabled: bool, client_id: &str, activity: RpcActivity) {
        let trimmed = client_id.trim();
        let active = enabled && !trimmed.is_empty();
        if let Some((prev_active, prev_id, prev_act)) = &self.last_sent
            && *prev_active == active
            && prev_id == trimmed
            && *prev_act == activity
        {
            return;
        }
        self.last_sent = Some((active, trimmed.to_string(), activity.clone()));
        let _ = self.tx.send(RpcCommand::Update {
            enabled: active,
            client_id: trimmed.to_string(),
            activity,
        });
    }
}

impl Drop for DiscordRpc {
    fn drop(&mut self) {
        let _ = self.tx.send(RpcCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

pub fn encode_ipc_frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut frame = Vec::with_capacity(8 + bytes.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(bytes);
    frame
}

pub fn build_set_activity_payload(pid: u32, activity: &RpcActivity, nonce: &str) -> String {
    let mut act = serde_json::Map::new();
    act.insert("type".to_string(), Value::from(0));
    if !activity.details.is_empty() {
        act.insert("details".to_string(), Value::from(activity.details.clone()));
    }
    if !activity.state.is_empty() {
        act.insert("state".to_string(), Value::from(activity.state.clone()));
    }
    if let Some(ts) = activity.start_epoch_secs {
        act.insert("timestamps".to_string(), json!({ "start": ts }));
    }
    if !activity.large_image.is_empty() {
        act.insert(
            "assets".to_string(),
            json!({
                "large_image": activity.large_image,
                "large_text": activity.large_text,
            }),
        );
    }
    let buttons: Vec<Value> = activity
        .buttons
        .iter()
        .filter_map(|b| {
            let label = b.label.trim();
            let url = b.url.trim();
            if label.is_empty()
                || label.len() > 32
                || !(url.starts_with("http://") || url.starts_with("https://"))
            {
                return None;
            }
            Some(json!({
                "label": label,
                "url": url,
            }))
        })
        .take(2)
        .collect();
    if !buttons.is_empty() {
        act.insert("buttons".to_string(), Value::Array(buttons));
    }
    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": Value::Object(act),
        },
        "nonce": nonce,
    })
    .to_string()
}

fn build_clear_activity_payload(pid: u32, nonce: &str) -> String {
    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": Value::Null,
        },
        "nonce": nonce,
    })
    .to_string()
}

fn open_discord_pipe() -> Option<File> {
    for idx in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{}", idx);
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) {
            return Some(file);
        }
    }
    None
}

fn write_and_drain(pipe: &mut File, opcode: u32, payload: &str) -> bool {
    let frame = encode_ipc_frame(opcode, payload);
    if pipe.write_all(&frame).is_err() || pipe.flush().is_err() {
        return false;
    }
    let mut header = [0u8; 8];
    if pipe.read_exact(&mut header).is_err() {
        return false;
    }
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > 1024 * 1024 {
        return false;
    }
    let mut body = vec![0u8; len];
    pipe.read_exact(&mut body).is_ok()
}

fn connect_and_handshake(client_id: &str) -> Option<File> {
    let mut pipe = open_discord_pipe()?;
    let handshake = json!({
        "v": 1,
        "client_id": client_id,
    })
    .to_string();
    if write_and_drain(&mut pipe, OPCODE_HANDSHAKE, &handshake) {
        Some(pipe)
    } else {
        None
    }
}

fn close_pipe(pipe: &mut Option<File>, pid: u32, nonce: &mut u64) {
    if let Some(mut p) = pipe.take() {
        *nonce += 1;
        let clear = build_clear_activity_payload(pid, &nonce.to_string());
        let _ = write_and_drain(&mut p, OPCODE_FRAME, &clear);
        let close_frame = encode_ipc_frame(OPCODE_CLOSE, "{}");
        let _ = p.write_all(&close_frame);
        let _ = p.flush();
    }
}

fn rpc_worker_loop(rx: Receiver<RpcCommand>) {
    let pid = std::process::id();
    let mut pipe: Option<File> = None;
    let mut connected_client_id = String::new();
    let mut pending: Option<(String, RpcActivity)> = None;
    let mut last_attempt: Option<Instant> = None;
    let mut nonce: u64 = 0;

    let apply_cmd = |cmd: RpcCommand,
                         pipe: &mut Option<File>,
                         connected_client_id: &mut String,
                         pending: &mut Option<(String, RpcActivity)>,
                         last_attempt: &mut Option<Instant>,
                         nonce: &mut u64|
     -> bool {
        match cmd {
            RpcCommand::Update {
                enabled,
                client_id,
                activity,
            } => {
                if !enabled || client_id.is_empty() {
                    *pending = None;
                    close_pipe(pipe, pid, nonce);
                    connected_client_id.clear();
                } else {
                    if *connected_client_id != client_id {
                        close_pipe(pipe, pid, nonce);
                        connected_client_id.clear();
                        *last_attempt = None;
                    }
                    *pending = Some((client_id, activity));
                }
                true
            }
            RpcCommand::Shutdown => {
                close_pipe(pipe, pid, nonce);
                false
            }
        }
    };

    loop {
        // Sleep completely when nothing is pending; otherwise wait until next 10s reconnect window
        let recv_res = if pending.is_none() {
            rx.recv()
                .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
        } else {
            let wait = last_attempt
                .map(|t| Duration::from_secs(10).saturating_sub(t.elapsed()))
                .unwrap_or(Duration::ZERO);
            if wait.is_zero() {
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            } else {
                rx.recv_timeout(wait)
            }
        };

        match recv_res {
            Ok(cmd) => {
                if !apply_cmd(
                    cmd,
                    &mut pipe,
                    &mut connected_client_id,
                    &mut pending,
                    &mut last_attempt,
                    &mut nonce,
                ) {
                    break;
                }
                // Coalesce any newer queued updates before talking to Discord
                loop {
                    match rx.try_recv() {
                        Ok(newer) => {
                            if !apply_cmd(
                                newer,
                                &mut pipe,
                                &mut connected_client_id,
                                &mut pending,
                                &mut last_attempt,
                                &mut nonce,
                            ) {
                                return;
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            close_pipe(&mut pipe, pid, &mut nonce);
                            return;
                        }
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                close_pipe(&mut pipe, pid, &mut nonce);
                break;
            }
        }

        if let Some((client_id, activity)) = &pending {
            if pipe.is_none()
                && last_attempt.is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
            {
                last_attempt = Some(Instant::now());
                if let Some(p) = connect_and_handshake(client_id) {
                    connected_client_id = client_id.clone();
                    pipe = Some(p);
                }
            }

            if let Some(p) = pipe.as_mut() {
                nonce += 1;
                let payload = build_set_activity_payload(pid, activity, &nonce.to_string());
                if write_and_drain(p, OPCODE_FRAME, &payload) {
                    pending = None;
                } else {
                    pipe = None;
                    connected_client_id.clear();
                    last_attempt = Some(Instant::now());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ipc_frame_with_little_endian_header() {
        let payload = r#"{"v":1}"#;
        let frame = encode_ipc_frame(OPCODE_HANDSHAKE, payload);
        assert_eq!(&frame[0..4], &0u32.to_le_bytes());
        assert_eq!(&frame[4..8], &(payload.len() as u32).to_le_bytes());
        assert_eq!(&frame[8..], payload.as_bytes());
    }

    #[test]
    fn builds_set_activity_payload_with_fields() {
        let activity = RpcActivity {
            details: "Recording · Ascent".to_string(),
            state: "Competitive · Jett".to_string(),
            start_epoch_secs: Some(1_700_000_000),
            large_image: "upscale_logo".to_string(),
            large_text: "Upscale v0.2.11".to_string(),
            buttons: vec![
                RpcButton {
                    label: "Get Upscale (GitHub)".to_string(),
                    url: "https://github.com/ynglav13/Upscale".to_string(),
                },
                RpcButton {
                    label: "Download Latest".to_string(),
                    url: "https://github.com/ynglav13/Upscale/releases/latest".to_string(),
                },
                RpcButton {
                    label: "Ignored Third".to_string(),
                    url: "https://example.com".to_string(),
                },
            ],
        };
        let raw = build_set_activity_payload(4242, &activity, "1");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["cmd"], "SET_ACTIVITY");
        assert_eq!(parsed["args"]["pid"], 4242);
        assert_eq!(parsed["args"]["activity"]["details"], "Recording · Ascent");
        assert_eq!(parsed["args"]["activity"]["state"], "Competitive · Jett");
        assert_eq!(parsed["args"]["activity"]["timestamps"]["start"], 1_700_000_000);
        assert_eq!(parsed["args"]["activity"]["assets"]["large_image"], "upscale_logo");
        let btns = parsed["args"]["activity"]["buttons"].as_array().unwrap();
        assert_eq!(btns.len(), 2);
        assert_eq!(btns[0]["label"], "Get Upscale (GitHub)");
        assert_eq!(btns[0]["url"], "https://github.com/ynglav13/Upscale");
        assert_eq!(btns[1]["label"], "Download Latest");
        assert_eq!(btns[1]["url"], "https://github.com/ynglav13/Upscale/releases/latest");
        assert_eq!(parsed["nonce"], "1");
    }

    #[test]
    fn omits_empty_or_invalid_buttons() {
        let activity = RpcActivity {
            details: "Waiting for Valorant".to_string(),
            state: "1080p · 60fps".to_string(),
            start_epoch_secs: None,
            large_image: String::new(),
            large_text: String::new(),
            buttons: vec![
                RpcButton {
                    label: "".to_string(),
                    url: "https://github.com/ynglav13/Upscale".to_string(),
                },
                RpcButton {
                    label: "Bad URL".to_string(),
                    url: "ftp://example.com".to_string(),
                },
            ],
        };
        let raw = build_set_activity_payload(4242, &activity, "2");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed["args"]["activity"].get("buttons").is_none());
    }
}
