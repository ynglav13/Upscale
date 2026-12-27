use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, GWL_EXSTYLE, GWL_STYLE, IsIconic, IsWindowVisible,
    WS_CHILD, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

#[derive(Debug, Clone)]
pub struct CapturableWindow {
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub exe_name: String,
    pub obs_id: String,
    pub width: u32,
    pub height: u32,
}

struct EnumParams {
    windows: Vec<CapturableWindow>,
    include_minimized_valorant: bool,
}

fn encode_obs_part(s: &str) -> String {
    s.replace('#', "#22").replace(':', "#3A")
}

pub fn list_capturable_windows() -> Vec<CapturableWindow> {
    let mut params = EnumParams {
        windows: Vec::new(),
        include_minimized_valorant: false,
    };
    let ptr = &mut params as *mut EnumParams as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window_proc), LPARAM(ptr));
    }
    params.windows
}

pub fn find_valorant_window() -> Option<CapturableWindow> {
    let mut params = EnumParams {
        windows: Vec::new(),
        include_minimized_valorant: true,
    };
    let ptr = &mut params as *mut EnumParams as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window_proc), LPARAM(ptr));
    }
    params.windows.into_iter().find(|w| {
        w.exe_name.eq_ignore_ascii_case("VALORANT-Win64-Shipping.exe")
            || (w.class_name == "UnrealWindow" && w.title.starts_with("VALORANT"))
    })
}

pub fn find_discord_window() -> Option<CapturableWindow> {
    let mut params = EnumParams {
        windows: Vec::new(),
        include_minimized_valorant: true,
    };
    let ptr = &mut params as *mut EnumParams as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window_proc), LPARAM(ptr));
    }
    params.windows.into_iter().find(|w| {
        w.exe_name.eq_ignore_ascii_case("Discord.exe")
            || w.exe_name.eq_ignore_ascii_case("DiscordPTB.exe")
            || w.exe_name.eq_ignore_ascii_case("DiscordCanary.exe")
    })
}

pub fn find_window_for_profile(
    exe_names: &[String],
    title_keywords: &[String],
) -> Option<CapturableWindow> {
    list_capturable_windows().into_iter().find(|w| {
        if exe_names
            .iter()
            .any(|e| !e.is_empty() && w.exe_name.eq_ignore_ascii_case(e))
        {
            return true;
        }
        if app_config::is_non_game_process(&w.exe_name) {
            return false;
        }
        let allow_title_fallback = exe_names.is_empty()
            || w.exe_name.eq_ignore_ascii_case("javaw.exe")
            || w.exe_name.eq_ignore_ascii_case("java.exe");
        if !allow_title_fallback {
            return false;
        }
        let lower_title = w.title.to_ascii_lowercase();
        title_keywords
            .iter()
            .any(|kw| !kw.is_empty() && lower_title.contains(&kw.to_ascii_lowercase()))
    })
}

pub fn find_foreground_window() -> Option<CapturableWindow> {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let title = read_window_title(fg);
    let class_name = read_window_class(fg);
    let exe_name = read_process_exe_name(pid)?;
    if exe_name.eq_ignore_ascii_case("upscale.exe")
        || exe_name.eq_ignore_ascii_case("explorer.exe")
    {
        return None;
    }
    let mut rect = RECT::default();
    let (width, height) = if unsafe { GetClientRect(fg, &mut rect) }.is_ok() {
        (
            (rect.right - rect.left).max(0) as u32,
            (rect.bottom - rect.top).max(0) as u32,
        )
    } else {
        (1920, 1080)
    };
    if width < 320 || height < 240 {
        return None;
    }
    let obs_id = format!(
        "{}:{}:{}",
        encode_obs_part(&title),
        encode_obs_part(&class_name),
        encode_obs_part(&exe_name)
    );
    Some(CapturableWindow {
        pid,
        title,
        class_name,
        exe_name,
        obs_id,
        width,
        height,
    })
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let params = unsafe { &mut *(lparam.0 as *mut EnumParams) };

    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return true.into();
    }

    let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
    if is_iconic && !params.include_minimized_valorant {
        return true.into();
    }

    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if (style & WS_CHILD.0) != 0 || (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return true.into();
    }

    let mut cloaked: u32 = 0;
    let cloak_res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    if cloak_res.is_ok() && cloaked != 0 && !is_iconic {
        return true.into();
    }

    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return true.into();
    }

    let title = read_window_title(hwnd);
    if title.is_empty() {
        return true.into();
    }
    let class_name = read_window_class(hwnd);
    let is_valorant_candidate = class_name == "UnrealWindow" && title.starts_with("VALORANT");

    let exe_name = read_process_exe_name(pid).unwrap_or_else(|| {
        if is_valorant_candidate {
            "VALORANT-Win64-Shipping.exe".to_string()
        } else {
            String::new()
        }
    });
    if exe_name.is_empty() {
        return true.into();
    }

    let is_discord_candidate = exe_name.eq_ignore_ascii_case("Discord.exe")
        || exe_name.eq_ignore_ascii_case("DiscordPTB.exe")
        || exe_name.eq_ignore_ascii_case("DiscordCanary.exe");
    let is_minimized_allowed_target = is_valorant_candidate || is_discord_candidate;

    if is_iconic && (!params.include_minimized_valorant || !is_minimized_allowed_target) {
        return true.into();
    }

    let mut rect = RECT::default();
    let mut width = 0u32;
    let mut height = 0u32;
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
        width = (rect.right - rect.left).max(0) as u32;
        height = (rect.bottom - rect.top).max(0) as u32;
    }
    if width < 64 || height < 64 {
        if params.include_minimized_valorant && is_minimized_allowed_target {
            width = 1920;
            height = 1080;
        } else {
            return true.into();
        }
    }

    let obs_id = format!(
        "{}:{}:{}",
        encode_obs_part(&title),
        encode_obs_part(&class_name),
        encode_obs_part(&exe_name)
    );

    params.windows.push(CapturableWindow {
        pid,
        title,
        class_name,
        exe_name,
        obs_id,
        width,
        height,
    });

    true.into()
}

fn read_window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 2];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

fn read_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let copied = unsafe { GetClassNameW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

fn read_process_exe_name(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok.ok()?;
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    Path::new(&full)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string())
}
