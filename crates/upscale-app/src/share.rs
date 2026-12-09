use anyhow::{Result, anyhow};
use std::path::Path;

pub fn copy_file_to_clipboard(path: &Path) -> Result<()> {
    if !path.exists() {
        return Err(anyhow!("File does not exist"));
    }

    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::{HANDLE, HGLOBAL};
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

        #[repr(C)]
        struct DropFiles {
            p_files: u32,
            pt_x: i32,
            pt_y: i32,
            f_nc: i32,
            f_wide: i32,
        }

        const CF_HDROP: u32 = 15;

        let mut wide: Vec<u16> = OsStr::new(path).encode_wide().collect();
        wide.push(0);
        wide.push(0);

        let header_size = std::mem::size_of::<DropFiles>();
        let data_bytes = wide.len() * std::mem::size_of::<u16>();
        let total_size = header_size + data_bytes;

        unsafe {
            let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, total_size)?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                return Err(anyhow!("GlobalLock failed"));
            }

            let dropfiles = DropFiles {
                p_files: header_size as u32,
                pt_x: 0,
                pt_y: 0,
                f_nc: 0,
                f_wide: 1,
            };
            std::ptr::copy_nonoverlapping(
                &dropfiles as *const DropFiles as *const u8,
                ptr,
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                ptr.add(header_size),
                data_bytes,
            );
            let _ = GlobalUnlock(hmem);

            OpenClipboard(None)?;
            if EmptyClipboard().is_err() {
                let _ = CloseClipboard();
                return Err(anyhow!("EmptyClipboard failed"));
            }
            if SetClipboardData(CF_HDROP, Some(HANDLE(hmem.0))).is_err() {
                let _ = CloseClipboard();
                return Err(anyhow!("SetClipboardData failed"));
            }
            let _ = CloseClipboard();
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = path;
        Err(anyhow!("Clipboard file copy is only supported on Windows"))
    }
}

pub fn upload_to_discord_webhook(webhook_url: &str, file_path: &Path, title: &str) -> Result<()> {
    let url = webhook_url.trim();
    if url.is_empty() {
        return Err(anyhow!("Discord webhook URL is empty"));
    }
    if !file_path.exists() {
        return Err(anyhow!("Clip file not found"));
    }

    let size_bytes = std::fs::metadata(file_path)?.len();
    if size_bytes > 25 * 1024 * 1024 {
        return Err(anyhow!(
            "File is {:.1} MB (exceeds standard 25 MB Discord limit)",
            (size_bytes as f64) / (1024.0 * 1024.0)
        ));
    }

    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("clip.mp4")
        .to_string();

    let form = reqwest::blocking::multipart::Form::new()
        .text("content", format!("**{}** — Captured with Upscale", title))
        .file("file", file_path)?;

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let resp = client.post(url).multipart(form).send()?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().unwrap_or_default();
        return Err(anyhow!("Discord returned {}: {} ({})", status, body, file_name));
    }
    Ok(())
}
