#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 1;

mod coordinator;
mod cs2_gsi;
mod dota2_gsi;
mod discord_rpc;
mod i18n;
mod lol_bridge;
mod mic_test;
mod player_view;
mod ron_bridge;
mod share;
mod single_instance;
mod theme;
mod thumbnails;
mod ui;
mod updater;
mod youtube_live;

use anyhow::Result;
use app_config::AppSettings;
use coordinator::Coordinator;
use recorder_core::RecorderEngine;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

fn crash_log_path() -> PathBuf {
    app_config::app_data_dir().join("crash.log")
}

fn append_crash_log(text: &str) {
    let path = crash_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = f.write_all(text.as_bytes());
        let _ = f.flush();
    }
}

#[cfg(target_os = "windows")]
unsafe fn log_native_exception(
    kind: &str,
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
    only_fatal: bool,
) -> i32 {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::EXCEPTION_CONTINUE_SEARCH;
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    let mut code = 0u32;
    let mut addr = 0usize;
    let mut module_desc = String::from("<unknown>");

    if !info.is_null() {
        let rec = unsafe { (*info).ExceptionRecord };
        if !rec.is_null() {
            code = unsafe { (*rec).ExceptionCode.0 as u32 };
            if only_fatal {
                let is_fatal = matches!(
                    code,
                    0xC000_0005 // ACCESS_VIOLATION
                    | 0xC000_001D // ILLEGAL_INSTRUCTION
                    | 0xC000_00FD // STACK_OVERFLOW
                    | 0xC000_0409 // STACK_BUFFER_OVERRUN / FAST_FAIL
                    | 0xC000_0094 // INT_DIVIDE_BY_ZERO
                    | 0xC000_0096 // PRIV_INSTRUCTION
                    | 0xC000_0374 // STATUS_HEAP_CORRUPTION
                );
                if !is_fatal {
                    return EXCEPTION_CONTINUE_SEARCH;
                }
            }
            addr = unsafe { (*rec).ExceptionAddress as usize };
            let mut hmod = HMODULE::default();
            let got = unsafe {
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                        | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                    PCWSTR(addr as *const u16),
                    &mut hmod,
                )
            };
            if got.is_ok() && !hmod.0.is_null() {
                let mut buf = [0u16; 512];
                let len = unsafe { GetModuleFileNameW(Some(hmod), &mut buf) } as usize;
                if len > 0 {
                    let mod_path = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
                    let offset = addr.saturating_sub(hmod.0 as usize);
                    module_desc = format!("{} + 0x{:X}", mod_path, offset);
                }
            }
        }
    }

    let report = format!(
        "\n=== {} v{} ({}) ===\nExceptionCode: 0x{:08X}\nAddress: 0x{:016X}\nModule: {}\n",
        kind,
        env!("CARGO_PKG_VERSION"),
        chrono::Utc::now().to_rfc3339(),
        code,
        addr,
        module_desc,
    );
    append_crash_log(&report);
    EXCEPTION_CONTINUE_SEARCH
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn seh_crash_handler(
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    unsafe { log_native_exception("SEH CRASH", info, false) }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn veh_crash_handler(
    info: *mut windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    unsafe { log_native_exception("VEH FATAL CRASH", info as *const _, true) }
}

fn install_crash_and_log_handlers() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let tname = thread.name().unwrap_or("<unnamed>");
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<non-string panic>".to_string()
        };
        let bt = std::backtrace::Backtrace::force_capture();
        let report = format!(
            "\n=== RUST PANIC v{} ({}) ===\nThread: {}\nLocation: {}\nMessage: {}\nBacktrace:\n{}\n",
            env!("CARGO_PKG_VERSION"),
            chrono::Utc::now().to_rfc3339(),
            tname,
            loc,
            payload,
            bt,
        );
        append_crash_log(&report);
    }));

    #[cfg(target_os = "windows")]
    unsafe {
        windows::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler(
            1,
            Some(veh_crash_handler),
        );
        windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(
            seh_crash_handler,
        ));
    }

    // Write runtime logs to %LOCALAPPDATA%\Upscale\upscale.log so GUI builds always keep breadcrumbs.
    let log_path = app_config::app_data_dir().join("upscale.log");
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if log_path.exists() {
        let prev_log = app_config::app_data_dir().join("upscale.prev.log");
        let _ = std::fs::rename(&log_path, &prev_log);
    }
    let mut builder =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if let Ok(file) = std::fs::File::create(&log_path) {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    builder.init();
    log::info!(
        "Upscale v{} starting (log={})",
        env!("CARGO_PKG_VERSION"),
        log_path.display()
    );
}

fn main() -> Result<()> {
    install_crash_and_log_handlers();
    updater::cleanup_old_exe_on_startup();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(cmd) = args.first().map(String::as_str) {
        match cmd {
            "--list-capabilities" => return run_list_capabilities(),
            "--test-record" => {
                let secs = args
                    .get(1)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(3)
                    .clamp(1, 30);
                return run_test_record(secs);
            }
            "--probe-riot" => return run_probe_riot(),
            "--test-playback" => {
                let path = args.get(1).map(PathBuf::from).unwrap_or_else(|| {
                    app_config::app_data_dir()
                        .join("test_clips")
                        .join("test_nvenc.mkv")
                });
                let (w, h, info) = player_view::probe_playback_headlessly(&path)?;
                println!("Playback OK: {}x{} ({})", w, h, info);
                return Ok(());
            }
            "--smoke-test-init" => {
                let mut coord = Coordinator::init(false, None)?;
                println!(
                    "Smoke OK: encoders={} mics={} matches={} clips={}",
                    coord.capabilities.video_encoders.len(),
                    coord.capabilities.mic_devices.len(),
                    coord.matches.len(),
                    coord.clips.len()
                );
                coord.shutdown();
                return Ok(());
            }
            "--test-toast" => {
                let toast = ui::toast_overlay::ToastOverlay::spawn();
                toast.show(
                    ui::toast_overlay::ToastKind::RecordingStarted,
                    "Recording Started",
                    "Summit · Deathmatch · NVENC AV1",
                );
                std::thread::sleep(Duration::from_millis(700));
                toast.show(
                    ui::toast_overlay::ToastKind::RecordingSaved,
                    "Recording Saved",
                    "Summit · 08:42 · Syncing highlights...",
                );
                std::thread::sleep(Duration::from_millis(700));
                toast.shutdown();
                println!("Toast OK");
                return Ok(());
            }
            _ => {}
        }
    }

    let wait_for_relaunch = args.iter().any(|a| a == "--relaunch");
    let start_minimized = args.iter().any(|a| a == "--minimized" || a == "--tray");
    let single_instance = match single_instance::acquire(wait_for_relaunch) {
        single_instance::AcquireOutcome::Primary(guard) => guard,
        single_instance::AcquireOutcome::AlreadyRunning => {
            log::info!("Upscale is already running; signaled existing window to focus.");
            return Ok(());
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("Upscale v{}", env!("CARGO_PKG_VERSION")))
            .with_icon(build_window_icon())
            .with_inner_size([1240.0, 760.0])
            .with_min_inner_size([960.0, 600.0])
            .with_visible(!start_minimized),
        multisampling: 4,
        ..Default::default()
    };

    eframe::run_native(
        "Upscale",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::UpscaleApp::new(
                cc,
                single_instance,
                start_minimized,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {}", e))
}

pub fn is_windows_startup_enabled() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "Upscale",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn set_windows_startup(enabled: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if enabled {
            let exe = std::env::current_exe()?;
            let val = format!("\"{}\" --minimized", exe.display());
            let out = std::process::Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "Upscale",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &val,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()?;
            if !out.status.success() {
                return Err(anyhow::anyhow!(
                    "Failed to enable Windows startup: {}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        } else {
            let _ = std::process::Command::new("reg")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "Upscale",
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
    }
}

fn build_window_icon() -> egui::IconData {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    let mut set_px = |x: usize, y: usize, r: u8, g: u8, b: u8, a: u8| {
        if x < size && y < size {
            let idx = (y * size + x) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    };
    for y in 0..size {
        for x in 0..size {
            let dx = 0i32.max(10 - x as i32).max(x as i32 - (size as i32 - 11));
            let dy = 0i32.max(10 - y as i32).max(y as i32 - (size as i32 - 11));
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            if dist <= 10.5 {
                if dist >= 8.5 || x == 2 || x == size - 3 || y == 2 || y == size - 3 {
                    set_px(x, y, 255, 70, 85, 255);
                } else {
                    set_px(x, y, 12, 14, 18, 255);
                }
            }
        }
    }
    for y in 16..46 {
        for x in 18..26 {
            set_px(x, y, 255, 70, 85, 255);
        }
        for x in 38..46 {
            set_px(x, y, 255, 70, 85, 255);
        }
    }
    for y in 42..50 {
        for x in 20..44 {
            set_px(x, y, 255, 70, 85, 255);
        }
    }
    for y in 14..24 {
        for x in 38..46 {
            if x + y >= 56 {
                set_px(x, y, 255, 255, 255, 255);
            }
        }
    }
    egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

fn run_list_capabilities() -> Result<()> {
    let settings = AppSettings::load();
    let engine = RecorderEngine::new(&settings)?;
    let caps = engine.probe_capabilities()?;

    println!("=== Video Encoders ({}) ===", caps.video_encoders.len());
    for enc in &caps.video_encoders {
        println!(
            "  - {} [{}] codec={} hw={}",
            enc.id, enc.display_name, enc.codec, enc.hardware
        );
    }

    println!("=== Microphones ({}) ===", caps.mic_devices.len());
    for mic in &caps.mic_devices {
        println!("  - {} ({})", mic.name, mic.id);
    }

    println!("=== Capturable Windows ({}) ===", caps.windows.len());
    for w in caps.windows.iter().take(15) {
        println!(
            "  - [{}] {} ({}x{}) -> {}",
            w.exe_name, w.title, w.width, w.height, w.obs_id
        );
    }
    Ok(())
}

fn run_test_record(secs: u64) -> Result<()> {
    let mut settings = AppSettings::load();
    settings.audio.capture_game_audio_only = false;
    let mut engine = RecorderEngine::new(&settings)?;

    let out_path = app_config::app_data_dir()
        .join("test_clips")
        .join("test_nvenc.mkv");
    let _ = std::fs::remove_file(&out_path);

    let session = engine.start_recording(&settings, &out_path, false, None)?;
    println!(
        "Dang quay {} giay | encoder={} | source={} | file={}",
        secs,
        session.encoder_id,
        session.capture_source,
        session.output_path.display()
    );
    std::thread::sleep(Duration::from_secs(secs));

    let stopped = engine.stop_recording()?;
    drop(engine);

    let meta = std::fs::metadata(&out_path)?;
    println!(
        "Da dung quay | size={} bytes | path={}",
        meta.len(),
        stopped
            .map(|s| s.output_path.display().to_string())
            .unwrap_or_default()
    );
    if meta.len() < 30 * 1024 {
        anyhow::bail!("File quay qua nho: {} bytes", meta.len());
    }
    Ok(())
}

fn run_probe_riot() -> Result<()> {
    let log_path = riot_detector::default_shooter_log_path();
    let lock_path = riot_detector::default_lockfile_path();

    println!("ShooterGame.log path: {}", log_path.display());
    let log_info = riot_detector::read_shooter_log_info(&log_path)?;
    println!("  client_version = {:?}", log_info.client_version);
    println!("  glz_base_url   = {:?}", log_info.glz_base_url);
    println!("  pd_base_url    = {:?}", log_info.pd_base_url);
    println!("  puuid          = {:?}", log_info.puuid);
    println!("  last_loop      = {:?}", log_info.last_loop_state);
    println!("  last_map_raw   = {:?}", log_info.last_map_raw);
    println!("  last_match_id  = {:?}", log_info.last_core_match_id);
    println!("  valorant_win   = {}", riot_detector::is_valorant_window_present());

    println!("Riot lockfile path: {}", lock_path.display());
    match riot_detector::read_lockfile(&lock_path)? {
        Some(lf) => println!(
            "  Riot Client dang chay: pid={} port={} protocol={}",
            lf.pid, lf.port, lf.protocol
        ),
        None => println!("  Riot Client hien khong chay (khong co lockfile)"),
    }
    Ok(())
}
