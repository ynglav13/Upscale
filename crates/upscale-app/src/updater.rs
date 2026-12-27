use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn default_update_manifest_url() -> String {
    option_env!("UPSCALE_UPDATE_MANIFEST_URL")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("https://github.com/ynglav13/Upscale/releases/latest/download/latest.json")
        .to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub setup_url: String,
    pub setup_sha256: String,
    #[serde(default)]
    pub exe_url: Option<String>,
    #[serde(default)]
    pub exe_sha256: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateManifest),
    Downloading,
    #[allow(dead_code)]
    Error(String),
}

#[derive(Debug, Clone)]
pub enum PreparedUpdate {
    QuickExe(PathBuf),
    Installer(PathBuf),
}

pub fn cleanup_old_exe_on_startup() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub fn check_for_updates_blocking(manifest_url: &str) -> Result<Option<UpdateManifest>> {
    let url = manifest_url.trim();
    if url.is_empty() {
        return Err(anyhow!("Update manifest URL is not configured"));
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let manifest: UpdateManifest = rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .build()?;
        let text = client.get(url).send().await?.error_for_status()?.text().await?;
        let clean = text.trim_start_matches('\u{feff}').trim();
        Ok::<UpdateManifest, anyhow::Error>(serde_json::from_str::<UpdateManifest>(clean)?)
    })?;

    if is_newer_version(APP_VERSION, &manifest.version) {
        Ok(Some(manifest))
    } else {
        Ok(None)
    }
}

fn has_required_runtime_plugins(install_dir: &Path) -> bool {
    install_dir
        .join("obs-plugins")
        .join("64bit")
        .join("obs-filters.dll")
        .is_file()
        && install_dir
            .join("data")
            .join("obs-plugins")
            .join("obs-filters")
            .is_dir()
        && install_dir
            .join("obs-plugins")
            .join("64bit")
            .join("win-wasapi.dll")
            .is_file()
}

pub fn download_and_prepare_update_blocking(manifest: &UpdateManifest) -> Result<PreparedUpdate> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    if let (Some(exe_url), Some(exe_sha)) = (&manifest.exe_url, &manifest.exe_sha256)
        && !exe_url.trim().is_empty()
        && !exe_sha.trim().is_empty()
        && let Ok(current_exe) = std::env::current_exe()
        && let Some(install_dir) = current_exe.parent()
    {
        if !has_required_runtime_plugins(install_dir) {
            log::info!(
                "Required OBS runtime plugins (obs-filters.dll / data) missing in {}; using full Setup installer instead of QuickExe",
                install_dir.display()
            );
        } else {
            let staged = install_dir.join("upscale_update.exe");
            let backup = current_exe.with_extension("exe.old");
            let download_res = rt.block_on(download_and_verify(exe_url, exe_sha, &staged));
            if download_res.is_ok() {
                let _ = std::fs::remove_file(&backup);
                if std::fs::rename(&current_exe, &backup).is_ok() {
                    if std::fs::rename(&staged, &current_exe).is_ok() {
                        return Ok(PreparedUpdate::QuickExe(current_exe));
                    }
                    let _ = std::fs::rename(&backup, &current_exe);
                }
                let _ = std::fs::remove_file(&staged);
            }
        }
    }

    let setup_url = manifest.setup_url.trim();
    if setup_url.is_empty() {
        return Err(anyhow!("No valid update package URL in manifest"));
    }
    let setup_path = std::env::temp_dir().join(format!("Upscale-Setup-{}.exe", manifest.version));
    rt.block_on(download_and_verify(
        setup_url,
        &manifest.setup_sha256,
        &setup_path,
    ))?;
    Ok(PreparedUpdate::Installer(setup_path))
}

pub fn apply_prepared_update_and_relaunch(prepared: &PreparedUpdate) -> Result<()> {
    match prepared {
        PreparedUpdate::QuickExe(exe_path) => {
            Command::new(exe_path).arg("--relaunch").spawn()?;
        }
        PreparedUpdate::Installer(setup_path) => {
            Command::new(setup_path)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/CLOSEAPPLICATIONS",
                    "/RESTARTAPPLICATIONS",
                ])
                .spawn()?;
        }
    }
    Ok(())
}

async fn download_and_verify(url: &str, expected_sha256: &str, dest: &Path) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()?;
    let bytes = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let actual_hash = sha256_hex(&bytes);
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if !expected.is_empty() && actual_hash != expected {
        return Err(anyhow!(
            "SHA-256 mismatch (expected {}, got {})",
            expected,
            actual_hash
        ));
    }

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dest, &bytes)?;
    Ok(())
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{:02x}", byte));
    }
    out
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    parse_semver(candidate) > parse_semver(current)
}

fn parse_semver(s: &str) -> (u64, u64, u64) {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next().unwrap_or(clean);
    let mut parts = core.split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares_semver() {
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
    }

    #[test]
    fn verifies_sha256_hex() {
        assert_eq!(
            sha256_hex(b"upscale"),
            "d2c4f1b5a53698640ea320bebee33badb35ca092357041b42c180ef4ccb45080"
        );
    }
}
