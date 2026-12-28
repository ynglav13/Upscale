use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const REQUIRED_PLUGINS: &[&str] = &[
    "win-capture",
    "win-wasapi",
    "obs-nvenc",
    "obs-ffmpeg",
    "obs-x264",
    "obs-qsv11",
    "obs-outputs",
    "obs-filters",
    "rtmp-services",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../installer/upscale.ico");
    println!("cargo:rerun-if-env-changed=UPSCALE_OBS_SOURCE");
    println!("cargo:rerun-if-env-changed=UPSCALE_UPDATE_MANIFEST_URL");
    println!("cargo:rerun-if-env-changed=UPSCALE_YOUTUBE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=UPSCALE_YOUTUBE_CLIENT_SECRET");

    embed_windows_icon();

    let obs_root = env::var("UPSCALE_OBS_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Program Files\obs-studio"));

    if !obs_root.join("bin").join("64bit").join("obs.dll").is_file() {
        println!(
            "cargo:warning=OBS Studio khong ton tai tai {}, bo qua stage runtime",
            obs_root.display()
        );
        return;
    }

    let Some(profile_dir) = resolve_profile_dir() else {
        return;
    };

    if profile_dir.join("data").join("libobs").is_dir()
        && profile_dir.join("obs-ffmpeg-mux.exe").is_file()
        && profile_dir
            .join("obs-plugins")
            .join("64bit")
            .join("obs-nvenc.dll")
            .is_file()
        && profile_dir
            .join("obs-plugins")
            .join("64bit")
            .join("obs-filters.dll")
            .is_file()
        && profile_dir
            .join("obs-plugins")
            .join("64bit")
            .join("rtmp-services.dll")
            .is_file()
    {
        return;
    }

    stage_obs_runtime(&obs_root, &profile_dir).expect("stage minimal OBS runtime");
}

fn resolve_profile_dir() -> Option<PathBuf> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR")?);
    out_dir
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
}

fn stage_obs_runtime(obs_root: &Path, dst: &Path) -> std::io::Result<()> {
    let bin_src = obs_root.join("bin").join("64bit");
    for entry in fs::read_dir(&bin_src)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        let is_excluded_dll = name.starts_with("Qt6")
            || name.eq_ignore_ascii_case("obs-frontend-api.dll")
            || name.eq_ignore_ascii_case("obs-scripting.dll");
        let is_needed_dll = name.ends_with(".dll") && !is_excluded_dll;
        let is_needed_exe = name.eq_ignore_ascii_case("obs-ffmpeg-mux.exe")
            || name.eq_ignore_ascii_case("obs-nvenc-test.exe");

        if is_needed_dll || is_needed_exe {
            copy_if_different(&path, &dst.join(name))?;
        }
    }

    let data_libobs_src = obs_root.join("data").join("libobs");
    let data_libobs_dst = dst.join("data").join("libobs");
    copy_dir_recursive(&data_libobs_src, &data_libobs_dst)?;

    let plugins_src = obs_root.join("obs-plugins").join("64bit");
    let plugins_dst = dst.join("obs-plugins").join("64bit");
    fs::create_dir_all(&plugins_dst)?;

    let plugin_data_src = obs_root.join("data").join("obs-plugins");
    let plugin_data_dst = dst.join("data").join("obs-plugins");

    for plugin in REQUIRED_PLUGINS {
        let dll_name = format!("{plugin}.dll");
        let src_dll = plugins_src.join(&dll_name);
        if src_dll.is_file() {
            copy_if_different(&src_dll, &plugins_dst.join(&dll_name))?;
        }

        let src_data = plugin_data_src.join(plugin);
        if src_data.is_dir() {
            copy_dir_recursive(&src_data, &plugin_data_dst.join(plugin))?;
        }
    }

    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if src_path.is_file() {
            copy_if_different(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn copy_if_different(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst))
        && sm.len() == dm.len()
    {
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    Ok(())
}

fn embed_windows_icon() {
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let ico_path = PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .join("installer")
        .join("upscale.ico");
    if !ico_path.is_file() {
        return;
    }
    let out = PathBuf::from(out_dir);
    let rc_path = out.join("upscale_icon.rc");
    let res_path = out.join("upscale_icon.res");
    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    let rc_content = format!("1 ICON \"{}\"\n", ico_escaped);
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let ok = if target_env == "msvc" {
        std::process::Command::new("rc.exe")
            .args([
                "/nologo",
                "/fo",
                res_path.to_string_lossy().as_ref(),
                rc_path.to_string_lossy().as_ref(),
            ])
            .status()
            .is_ok_and(|s| s.success())
            || std::process::Command::new("windres")
                .args([
                    "-O",
                    "coff",
                    "-i",
                    rc_path.to_string_lossy().as_ref(),
                    "-o",
                    res_path.to_string_lossy().as_ref(),
                ])
                .status()
                .is_ok_and(|s| s.success())
    } else {
        std::process::Command::new("windres")
            .args([
                "-O",
                "coff",
                "-i",
                rc_path.to_string_lossy().as_ref(),
                "-o",
                res_path.to_string_lossy().as_ref(),
            ])
            .status()
            .is_ok_and(|s| s.success())
    };
    if ok && res_path.is_file() {
        println!("cargo:rustc-link-arg={}", res_path.display());
    }
}
