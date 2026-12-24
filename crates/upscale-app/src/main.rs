#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 1;

mod coordinator;
mod discord_rpc;
mod player_view;
mod share;
mod single_instance;
mod theme;
mod ui;
mod updater;

use anyhow::Result;
use app_config::AppSettings;
use coordinator::Coordinator;
use recorder_core::RecorderEngine;
use std::path::PathBuf;
use std::time::Duration;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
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
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Upscale",
        options,
        Box::new(move |cc| Ok(Box::new(ui::UpscaleApp::new(cc, single_instance)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {}", e))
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
