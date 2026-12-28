use anyhow::{Context, Result, anyhow};
use app_config::YouTubeStreamSettings;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BUILTIN_YT_CLIENT_ID: Option<&str> = option_env!("UPSCALE_YOUTUBE_CLIENT_ID");
const BUILTIN_YT_CLIENT_SECRET: Option<&str> = option_env!("UPSCALE_YOUTUBE_CLIENT_SECRET");

#[derive(Debug, Clone)]
pub struct OAuthSignInResult {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_epoch: i64,
    pub channel_title: String,
}

#[derive(Debug, Clone)]
pub struct ActiveBroadcast {
    pub broadcast_id: String,
    pub title: String,
    pub watch_url: String,
    pub rtmp_url: String,
    pub stream_key: String,
    pub access_token: String,
    pub expires_at_epoch: i64,
}

pub fn has_builtin_oauth_client() -> bool {
    BUILTIN_YT_CLIENT_ID.is_some_and(|s| !s.trim().is_empty())
}

pub fn resolve_oauth_client(yt: &YouTubeStreamSettings) -> Option<(String, String)> {
    let custom_id = yt.custom_oauth_client_id.trim();
    if !custom_id.is_empty() {
        return Some((
            custom_id.to_string(),
            yt.custom_oauth_client_secret.trim().to_string(),
        ));
    }
    if let Some(id) = BUILTIN_YT_CLIENT_ID
        && !id.trim().is_empty()
    {
        return Some((
            id.trim().to_string(),
            BUILTIN_YT_CLIENT_SECRET.unwrap_or("").trim().to_string(),
        ));
    }
    None
}

fn generate_pkce_pair() -> (String, String) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut h1 = Sha256::new();
    h1.update(nanos.to_le_bytes());
    h1.update(pid.to_le_bytes());
    h1.update(b"upscale-yt-pkce-v1");
    let d1 = h1.finalize();
    let mut h2 = Sha256::new();
    h2.update(d1);
    h2.update(nanos.to_be_bytes());
    let d2 = h2.finalize();
    let mut raw = [0u8; 48];
    raw[..32].copy_from_slice(&d1);
    raw[32..].copy_from_slice(&d2[..16]);
    let verifier = URL_SAFE_NO_PAD.encode(raw);

    let challenge_hash = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(challenge_hash);
    (verifier, challenge)
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn open_browser_url(url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lpoperation: *const u16,
                lpfile: *const u16,
                lpparameters: *const u16,
                lpdirectory: *const u16,
                nshowcmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = std::ffi::OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let file: Vec<u16> = std::ffi::OsStr::new(url)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SW_SHOWNORMAL = 1; return value > 32 indicates success
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if rc <= 32 {
            return Err(anyhow!("Failed to launch default browser (ShellExecuteW rc={})", rc));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
    Ok(())
}

/// Interactive Google OAuth 2.0 PKCE loopback sign-in for YouTube Live API.
pub fn sign_in_with_google(client_id: &str, client_secret: &str) -> Result<OAuthSignInResult> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .context("Failed to bind local OAuth callback port")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{}/callback", port);
    let (verifier, challenge) = generate_pkce_pair();

    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&code_challenge={}&code_challenge_method=S256",
        url_encode(client_id),
        url_encode(&redirect_uri),
        url_encode("https://www.googleapis.com/auth/youtube"),
        url_encode(&challenge),
    );
    open_browser_url(&auth_url)?;

    listener.set_nonblocking(true)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err(anyhow!("Google Sign-In timed out after 3 minutes"));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(e.into()),
        }
    };

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).unwrap_or(0);
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");

    let mut code = None;
    let mut oauth_err = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "code" {
                code = Some(percent_decode(v));
            } else if k == "error" {
                oauth_err = Some(percent_decode(v));
            }
        }
    }

    let (status_line, body) = if code.is_some() {
        (
            "HTTP/1.1 200 OK",
            "<html><body style='background:#121215;color:#ededef;font-family:Segoe UI,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2>Signed in to YouTube</h2><p style='color:#9e9ea8'>You can close this tab and return to Upscale.</p></div></body></html>",
        )
    } else {
        (
            "HTTP/1.1 400 Bad Request",
            "<html><body style='background:#121215;color:#ededef;font-family:Segoe UI,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'><div style='text-align:center'><h2>Sign-In Cancelled</h2><p style='color:#9e9ea8'>Return to Upscale and try again.</p></div></body></html>",
        )
    };
    let resp = format!(
        "{}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status_line,
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();

    if let Some(err) = oauth_err {
        return Err(anyhow!("Google OAuth error: {}", err));
    }
    let code = code.ok_or_else(|| anyhow!("No authorization code received from Google"))?;

    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;
    let mut form = vec![
        ("code", code.as_str()),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri.as_str()),
        ("grant_type", "authorization_code"),
        ("code_verifier", verifier.as_str()),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }

    let form_body: String = form
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let tok_val: Value = client
        .post("https://oauth2.googleapis.com/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body)
        .send()
        .context("Token exchange request failed")?
        .json()
        .context("Failed to parse token JSON")?;

    if let Some(err) = tok_val.get("error").and_then(Value::as_str) {
        let desc = tok_val
            .get("error_description")
            .and_then(Value::as_str)
            .unwrap_or("");
        return Err(anyhow!("Google token error: {} {}", err, desc));
    }

    let access_token = tok_val
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing access_token"))?
        .to_string();
    let refresh_token = tok_val
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let expires_in = tok_val
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let expires_at_epoch = Utc::now().timestamp() + expires_in;

    let channel_title = fetch_channel_title(&client, &access_token)
        .unwrap_or_else(|_| "YouTube Account".to_string());

    Ok(OAuthSignInResult {
        access_token,
        refresh_token,
        expires_at_epoch,
        channel_title,
    })
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        } else if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn fetch_channel_title(client: &Client, access_token: &str) -> Result<String> {
    let val: Value = client
        .get("https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true")
        .bearer_auth(access_token)
        .send()?
        .json()?;
    val.get("items")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("snippet"))
        .and_then(|s| s.get("title"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Channel title not found"))
}

pub fn ensure_fresh_access_token(yt: &YouTubeStreamSettings) -> Result<(String, i64)> {
    let now = Utc::now().timestamp();
    if !yt.oauth_access_token.trim().is_empty() && now + 90 < yt.oauth_expires_at_epoch {
        return Ok((yt.oauth_access_token.clone(), yt.oauth_expires_at_epoch));
    }
    if yt.oauth_refresh_token.trim().is_empty() {
        return Err(anyhow!("YouTube session expired — please Sign in with Google again"));
    }
    let (client_id, client_secret) = resolve_oauth_client(yt)
        .ok_or_else(|| anyhow!("Missing Google OAuth Client ID for token refresh"))?;

    let client = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let mut form = vec![
        ("client_id", client_id.as_str()),
        ("refresh_token", yt.oauth_refresh_token.trim()),
        ("grant_type", "refresh_token"),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret.as_str()));
    }
    let form_body: String = form
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let tok: Value = client
        .post("https://oauth2.googleapis.com/token")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body)
        .send()?
        .json()?;
    if let Some(err) = tok.get("error").and_then(Value::as_str) {
        return Err(anyhow!("YouTube token refresh failed: {}", err));
    }
    let access = tok
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing refreshed access_token"))?
        .to_string();
    let expires_in = tok.get("expires_in").and_then(Value::as_i64).unwrap_or(3600);
    Ok((access, now + expires_in))
}

/// Creates a dedicated YouTube Live Broadcast with the session's title & privacy,
/// binds it to a reusable RTMP LiveStream, and returns its ingest URL + Stream Key.
pub fn create_session_broadcast(
    yt: &YouTubeStreamSettings,
    title: &str,
    description: &str,
) -> Result<ActiveBroadcast> {
    let (access_token, expires_at_epoch) = ensure_fresh_access_token(yt)?;
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;

    let clean_title: String = title.chars().take(98).collect();
    let bcast_body = json!({
        "snippet": {
            "title": clean_title,
            "description": description,
            "scheduledStartTime": Utc::now().to_rfc3339(),
        },
        "status": {
            "privacyStatus": yt.privacy.api_str(),
            "selfDeclaredMadeForKids": false,
        },
        "contentDetails": {
            "enableAutoStart": true,
            "enableAutoStop": true,
            "enableDvr": true,
        }
    });

    let bcast_resp: Value = client
        .post("https://www.googleapis.com/youtube/v3/liveBroadcasts?part=snippet,status,contentDetails")
        .bearer_auth(&access_token)
        .json(&bcast_body)
        .send()
        .context("Failed to create YouTube broadcast")?
        .json()?;
    if let Some(msg) = extract_yt_error(&bcast_resp) {
        return Err(anyhow!("YouTube Broadcast error: {}", msg));
    }
    let broadcast_id = bcast_resp
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("YouTube did not return a broadcast ID"))?
        .to_string();

    // Reuse an existing LiveStream if available, otherwise create one.
    let (stream_id, rtmp_url, stream_key) = get_or_create_live_stream(&client, &access_token)?;

    // Bind broadcast to stream
    let bind_url = format!(
        "https://www.googleapis.com/youtube/v3/liveBroadcasts/bind?id={}&part=id,contentDetails&streamId={}",
        url_encode(&broadcast_id),
        url_encode(&stream_id),
    );
    let bind_resp: Value = client
        .post(&bind_url)
        .bearer_auth(&access_token)
        .send()
        .context("Failed to bind YouTube broadcast to stream")?
        .json()?;
    if let Some(msg) = extract_yt_error(&bind_resp) {
        return Err(anyhow!("YouTube Bind error: {}", msg));
    }

    Ok(ActiveBroadcast {
        watch_url: format!("https://youtu.be/{}", broadcast_id),
        broadcast_id,
        title: clean_title,
        rtmp_url,
        stream_key,
        access_token,
        expires_at_epoch,
    })
}

fn get_or_create_live_stream(client: &Client, access_token: &str) -> Result<(String, String, String)> {
    let list_val: Value = client
        .get("https://www.googleapis.com/youtube/v3/liveStreams?part=snippet,cdn&mine=true")
        .bearer_auth(access_token)
        .send()?
        .json()?;
    if let Some(items) = list_val.get("items").and_then(Value::as_array) {
        let preferred = items
            .iter()
            .find(|it| {
                it.get("snippet")
                    .and_then(|s| s.get("title"))
                    .and_then(Value::as_str)
                    == Some("Upscale Live Stream")
            })
            .or_else(|| items.first());
        if let Some(item) = preferred
            && let (Some(id), Some(addr), Some(key)) = (
                item.get("id").and_then(Value::as_str),
                item.pointer("/cdn/ingestionInfo/ingestionAddress")
                    .and_then(Value::as_str),
                item.pointer("/cdn/ingestionInfo/streamName")
                    .and_then(Value::as_str),
            )
        {
            return Ok((id.to_string(), addr.to_string(), key.to_string()));
        }
    }

    let create_body = json!({
        "snippet": {
            "title": "Upscale Live Stream",
            "description": "Reusable RTMP ingest stream managed by Upscale"
        },
        "cdn": {
            "frameRate": "variable",
            "ingestionType": "rtmp",
            "resolution": "variable"
        }
    });
    let created: Value = client
        .post("https://www.googleapis.com/youtube/v3/liveStreams?part=snippet,cdn")
        .bearer_auth(access_token)
        .json(&create_body)
        .send()?
        .json()?;
    if let Some(msg) = extract_yt_error(&created) {
        return Err(anyhow!("YouTube LiveStream error: {}", msg));
    }
    let id = created
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing liveStream id"))?
        .to_string();
    let addr = created
        .pointer("/cdn/ingestionInfo/ingestionAddress")
        .and_then(Value::as_str)
        .unwrap_or("rtmp://a.rtmp.youtube.com/live2")
        .to_string();
    let key = created
        .pointer("/cdn/ingestionInfo/streamName")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing liveStream key"))?
        .to_string();
    Ok((id, addr, key))
}

/// Marks the broadcast complete and writes YouTube Chapters (timestamps) into the video description.
/// Waits 15s before sealing the broadcast so YouTube's ingest pipeline finishes processing the final
/// RTMP frames and never chops off the end of the match.
pub fn finish_broadcast_with_chapters(
    yt: &YouTubeStreamSettings,
    broadcast_id: &str,
    title: &str,
    highlights: &[(i64, String)],
) -> Result<String> {
    std::thread::sleep(Duration::from_secs(15));
    let (access_token, _) = ensure_fresh_access_token(yt)?;
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;

    // Best-effort transition to complete (YouTube may also auto-stop via enableAutoStop)
    let trans_url = format!(
        "https://www.googleapis.com/youtube/v3/liveBroadcasts/transition?broadcastStatus=complete&id={}&part=status",
        url_encode(broadcast_id),
    );
    let _ = client.post(&trans_url).bearer_auth(&access_token).send();

    let description = format_youtube_chapters(highlights);
    let bcast_update = json!({
        "id": broadcast_id,
        "snippet": {
            "title": title,
            "description": description,
            "scheduledStartTime": Utc::now().to_rfc3339(),
        }
    });
    let _ = client
        .put("https://www.googleapis.com/youtube/v3/liveBroadcasts?part=snippet")
        .bearer_auth(&access_token)
        .json(&bcast_update)
        .send();

    let update_body = json!({
        "id": broadcast_id,
        "snippet": {
            "title": title,
            "description": description,
            "categoryId": "20",
        }
    });
    let upd: Value = client
        .put("https://www.googleapis.com/youtube/v3/videos?part=snippet")
        .bearer_auth(&access_token)
        .json(&update_body)
        .send()
        .context("Failed to update YouTube video chapters")?
        .json()?;
    if let Some(msg) = extract_yt_error(&upd) {
        log::warn!("YouTube chapters update warning: {}", msg);
    }

    Ok(format!("https://youtu.be/{}", broadcast_id))
}

/// Formats highlights into YouTube-compliant Chapters:
/// - Starts at `00:00 Start`
/// - Ensures every consecutive chapter is at least 10 seconds apart (YouTube's strict rule),
///   merging events that occur within <10s onto the same chapter line.
pub fn format_youtube_chapters(highlights: &[(i64, String)]) -> String {
    let mut sorted: Vec<(i64, String)> = highlights
        .iter()
        .map(|(ms, label)| ((*ms).max(0), label.trim().to_string()))
        .filter(|(_, label)| !label.is_empty())
        .collect();
    sorted.sort_by_key(|(ms, _)| *ms);

    let mut chapters: Vec<(i64, Vec<String>)> = vec![(0, vec!["Start".to_string()])];
    for (ms, label) in sorted {
        let sec = ms / 1000;
        if sec < 10 {
            // Merge early (<10s) events into the opening chapter so 00:00 -> next chapter is >= 10s
            if let Some((_, labels)) = chapters.last_mut()
                && !labels.iter().any(|l| l == &label)
                && labels.len() < 4
            {
                labels.push(label);
            }
            continue;
        }
        if let Some((last_sec, labels)) = chapters.last_mut()
            && sec - *last_sec < 10
        {
            if !labels.iter().any(|l| l == &label) && labels.len() < 4 {
                labels.push(label);
            }
        } else {
            chapters.push((sec, vec![label]));
        }
    }

    let mut lines: Vec<String> = chapters
        .into_iter()
        .map(|(sec, labels)| format!("{} {}", format_chapter_time(sec), labels.join(" · ")))
        .collect();
    lines.push(String::new());
    lines.push("Streamed live with Upscale".to_string());
    lines.join("\n")
}

fn format_chapter_time(total_sec: i64) -> String {
    let h = total_sec / 3600;
    let m = (total_sec % 3600) / 60;
    let s = total_sec % 60;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

fn extract_yt_error(val: &Value) -> Option<String> {
    let err = val.get("error")?;
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("Unknown YouTube API error");
    Some(msg.to_string())
}
