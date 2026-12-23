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
pub struct RpcActivity {
    pub details: String,
    pub state: String,
    pub start_epoch_secs: Option<i64>,
    pub large_image: String,
    pub large_text: String,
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

    loop {
        match rx.try_recv() {
            Ok(RpcCommand::Update {
                enabled,
                client_id,
                activity,
            }) => {
                if !enabled || client_id.is_empty() {
                    pending = None;
                    close_pipe(&mut pipe, pid, &mut nonce);
                    connected_client_id.clear();
                } else {
                    if connected_client_id != client_id {
                        close_pipe(&mut pipe, pid, &mut nonce);
                        connected_client_id.clear();
                        last_attempt = None;
                    }
                    pending = Some((client_id, activity));
                }
            }
            Ok(RpcCommand::Shutdown) | Err(TryRecvError::Disconnected) => {
                close_pipe(&mut pipe, pid, &mut nonce);
                break;
            }
            Err(TryRecvError::Empty) => {}
        }

        if let Some((client_id, activity)) = &pending {
            let needs_connect = pipe.is_none();
            if needs_connect {
                let can_try =
                    last_attempt.is_none_or(|t| t.elapsed() >= Duration::from_secs(10));
                if can_try {
                    last_attempt = Some(Instant::now());
                    if let Some(p) = connect_and_handshake(client_id) {
                        connected_client_id = client_id.clone();
                        pipe = Some(p);
                    }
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

        thread::sleep(Duration::from_millis(250));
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
            large_text: "Upscale v0.2.8".to_string(),
        };
        let raw = build_set_activity_payload(4242, &activity, "1");
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["cmd"], "SET_ACTIVITY");
        assert_eq!(parsed["args"]["pid"], 4242);
        assert_eq!(parsed["args"]["activity"]["details"], "Recording · Ascent");
        assert_eq!(parsed["args"]["activity"]["state"], "Competitive · Jett");
        assert_eq!(parsed["args"]["activity"]["timestamps"]["start"], 1_700_000_000);
        assert_eq!(parsed["args"]["activity"]["assets"]["large_image"], "upscale_logo");
        assert_eq!(parsed["nonce"], "1");
    }
}
