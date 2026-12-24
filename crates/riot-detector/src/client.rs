use crate::lockfile::LockfileData;
use crate::models::{
    CoreGameMatchResponse, CoreGamePlayerResponse, EntitlementsResponse, MatchDetailsResponse,
    MatchHistoryResponse, NameServiceEntry, PlayerMmrResponse, PregameMatchResponse,
    PregamePlayerResponse, PresencePrivate, PresencesResponse,
};
use anyhow::{Result, anyhow};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use reqwest::Client;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};

const DEFAULT_CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIlVua25vd24iDQp9";

#[derive(Clone)]
pub struct RiotApiClient {
    http: Client,
}

impl RiotApiClient {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(std::time::Duration::from_secs(6))
            .build()?;
        Ok(Self { http })
    }

    pub fn basic_auth_header(lockfile: &LockfileData) -> String {
        let token = STANDARD.encode(format!("riot:{}", lockfile.password));
        format!("Basic {}", token)
    }

    pub async fn get_entitlements(&self, lockfile: &LockfileData) -> Result<EntitlementsResponse> {
        let url = format!("{}/entitlements/v1/token", lockfile.base_url());
        let resp = self
            .http
            .get(url)
            .header(AUTHORIZATION, Self::basic_auth_header(lockfile))
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json::<EntitlementsResponse>().await?)
    }

    pub async fn get_valorant_presence(
        &self,
        lockfile: &LockfileData,
        puuid: &str,
    ) -> Result<Option<PresencePrivate>> {
        let url = format!("{}/chat/v4/presences", lockfile.base_url());
        let resp = self
            .http
            .get(url)
            .header(AUTHORIZATION, Self::basic_auth_header(lockfile))
            .send()
            .await?
            .error_for_status()?;
        let body: PresencesResponse = resp.json().await?;
        for entry in body.presences {
            if entry.puuid == puuid
                && entry.product.eq_ignore_ascii_case("valorant")
                && let Some(priv_b64) = entry.private
                && let Ok(parsed) = decode_presence_private(&priv_b64)
            {
                return Ok(Some(parsed));
            }
        }
        Ok(None)
    }

    pub async fn get_pregame_match_id(
        &self,
        glz_base_url: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<String>> {
        let url = format!("{}/pregame/v1/players/{}", glz_base_url, ent.subject);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;
        let data: PregamePlayerResponse = ok.json().await?;
        Ok(Some(data.match_id))
    }

    pub async fn get_pregame_match_opt(
        &self,
        glz_base_url: &str,
        match_id: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<PregameMatchResponse>> {
        let url = format!("{}/pregame/v1/matches/{}", glz_base_url, match_id);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;
        Ok(Some(ok.json::<PregameMatchResponse>().await?))
    }

    pub async fn get_core_game_match_id(
        &self,
        glz_base_url: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<String>> {
        let url = format!("{}/core-game/v1/players/{}", glz_base_url, ent.subject);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;
        let data: CoreGamePlayerResponse = ok.json().await?;
        Ok(Some(data.match_id))
    }

    pub async fn get_core_game_match(
        &self,
        glz_base_url: &str,
        match_id: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<CoreGameMatchResponse> {
        let url = format!("{}/core-game/v1/matches/{}", glz_base_url, match_id);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json::<CoreGameMatchResponse>().await?)
    }

    pub async fn get_core_game_match_opt(
        &self,
        glz_base_url: &str,
        match_id: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<CoreGameMatchResponse>> {
        let url = format!("{}/core-game/v1/matches/{}", glz_base_url, match_id);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;
        Ok(Some(ok.json::<CoreGameMatchResponse>().await?))
    }

    pub async fn get_player_names(
        &self,
        pd_base_url: &str,
        puuids: &[String],
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Vec<NameServiceEntry>> {
        if puuids.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/name-service/v2/players", pd_base_url);
        let resp = self
            .http
            .put(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .json(puuids)
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json::<Vec<NameServiceEntry>>().await?)
    }

    pub async fn get_player_mmr_opt(
        &self,
        pd_base_url: &str,
        puuid: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<PlayerMmrResponse>> {
        let url = format!("{}/mmr/v1/players/{}", pd_base_url, puuid);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if matches!(resp.status().as_u16(), 404 | 429) {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;
        Ok(Some(ok.json::<PlayerMmrResponse>().await?))
    }

    pub async fn get_match_details(
        &self,
        pd_base_url: &str,
        match_id: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<(MatchDetailsResponse, i64)> {
        let url = format!("{}/match-details/v1/matches/{}", pd_base_url, match_id);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?
            .error_for_status()?;

        let skew_ms = resp
            .headers()
            .get("date")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| DateTime::parse_from_rfc2822(s).ok())
            .map(|server_dt| Utc::now().timestamp_millis() - server_dt.timestamp_millis())
            .unwrap_or(0);

        let details = resp.json::<MatchDetailsResponse>().await?;
        Ok((details, skew_ms))
    }

    pub async fn get_match_details_opt(
        &self,
        pd_base_url: &str,
        match_id: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<Option<(MatchDetailsResponse, i64)>> {
        let url = format!("{}/match-details/v1/matches/{}", pd_base_url, match_id);
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        let ok = resp.error_for_status()?;

        let skew_ms = ok
            .headers()
            .get("date")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| DateTime::parse_from_rfc2822(s).ok())
            .map(|server_dt| Utc::now().timestamp_millis() - server_dt.timestamp_millis())
            .unwrap_or(0);

        let details = ok.json::<MatchDetailsResponse>().await?;
        Ok(Some((details, skew_ms)))
    }

    pub async fn get_match_history(
        &self,
        pd_base_url: &str,
        puuid: &str,
        ent: &EntitlementsResponse,
        client_version: &str,
    ) -> Result<MatchHistoryResponse> {
        let url = format!(
            "{}/match-history/v1/history/{}?startIndex=0&endIndex=10",
            pd_base_url, puuid
        );
        let resp = self
            .http
            .get(url)
            .headers(riot_remote_headers(ent, client_version)?)
            .send()
            .await?
            .error_for_status()?;
        Ok(resp.json::<MatchHistoryResponse>().await?)
    }
}

pub fn decode_presence_private(b64: &str) -> Result<PresencePrivate> {
    let trimmed = b64.trim();
    let clean = trimmed.trim_end_matches('=');
    let bytes = STANDARD_NO_PAD
        .decode(clean)
        .or_else(|_| URL_SAFE_NO_PAD.decode(clean))
        .or_else(|_| STANDARD.decode(trimmed))?;
    let parsed = serde_json::from_slice::<PresencePrivate>(&bytes)?;
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::map_display_name;

    #[test]
    fn decode_nested_valorant_13_11_presence_unpadded() {
        let json = r#"{"isValid":true,"matchPresenceData":{"sessionLoopState":"INGAME","matchMap":"/Game/Maps/Plummet/Plummet","queueId":"deathmatch","provisioningFlow":"Matchmaking"}}"#;
        let b64 = STANDARD_NO_PAD.encode(json.as_bytes());
        let parsed = decode_presence_private(&b64).unwrap();
        assert_eq!(parsed.effective_loop_state(), "INGAME");
        assert_eq!(parsed.effective_queue_id(), "deathmatch");
        assert_eq!(parsed.effective_provisioning_flow(), "Matchmaking");
        assert_eq!(map_display_name(parsed.effective_match_map()), "Summit");
    }

    #[test]
    fn decode_legacy_flat_presence() {
        let json = r#"{"sessionLoopState":"PREGAME","queueId":"competitive"}"#;
        let b64 = STANDARD.encode(json.as_bytes());
        let parsed = decode_presence_private(&b64).unwrap();
        assert_eq!(parsed.effective_loop_state(), "PREGAME");
        assert_eq!(parsed.effective_queue_id(), "competitive");
    }
}

fn riot_remote_headers(ent: &EntitlementsResponse, client_version: &str) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", ent.access_token))?,
    );
    headers.insert(
        "X-Riot-Entitlements-JWT",
        HeaderValue::from_str(&ent.token).map_err(|e| anyhow!("{e}"))?,
    );
    headers.insert(
        "X-Riot-ClientPlatform",
        HeaderValue::from_static(DEFAULT_CLIENT_PLATFORM),
    );
    headers.insert(
        "X-Riot-ClientVersion",
        HeaderValue::from_str(client_version).map_err(|e| anyhow!("{e}"))?,
    );
    Ok(headers)
}
