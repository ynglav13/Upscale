use anyhow::{Result, anyhow};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockfileData {
    pub name: String,
    pub pid: u32,
    pub port: u16,
    pub password: String,
    pub protocol: String,
}

impl LockfileData {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() < 5 {
            return Err(anyhow!("Lockfile khong hop le: {}", trimmed));
        }
        let pid = parts[1].parse::<u32>()?;
        let port = parts[2].parse::<u16>()?;
        Ok(Self {
            name: parts[0].to_string(),
            pid,
            port,
            password: parts[3].to_string(),
            protocol: parts[4].to_string(),
        })
    }

    pub fn base_url(&self) -> String {
        format!("{}://127.0.0.1:{}", self.protocol, self.port)
    }

    pub fn ws_url(&self) -> String {
        let scheme = if self.protocol == "https" { "wss" } else { "ws" };
        format!("{}://127.0.0.1:{}", scheme, self.port)
    }
}

pub fn default_lockfile_path() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(local)
        .join("Riot Games")
        .join("Riot Client")
        .join("Config")
        .join("lockfile")
}

pub fn read_lockfile(path: &Path) -> Result<Option<LockfileData>> {
    if !path.exists() {
        return Ok(None);
    }
    // Riot Client keeps lockfile open exclusively without FILE_SHARE_DELETE if using std::fs::read_to_string.
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1 | 2 | 4)
        .open(path)?;
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    if content.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(LockfileData::parse(&content)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_lockfile() {
        let parsed = LockfileData::parse("Riot Client:14280:50650:AbCdEf123456:https\r\n").unwrap();
        assert_eq!(parsed.name, "Riot Client");
        assert_eq!(parsed.pid, 14280);
        assert_eq!(parsed.port, 50650);
        assert_eq!(parsed.password, "AbCdEf123456");
        assert_eq!(parsed.protocol, "https");
        assert_eq!(parsed.base_url(), "https://127.0.0.1:50650");
        assert_eq!(parsed.ws_url(), "wss://127.0.0.1:50650");
    }

    #[test]
    fn reject_invalid_lockfile() {
        assert!(LockfileData::parse("bad:data").is_err());
    }
}
