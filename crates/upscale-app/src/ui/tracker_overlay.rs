use riot_detector::{
    LiveMatchPhase, LiveRoundOutcome, LiveTrackerPlayer, LiveTrackerSnapshot, RoundEndReason,
    rank_tier_name, rank_tier_rgb, rank_tier_short,
};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, HBITMAP,
    HDC, HFONT, LOGFONTW, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClassNameW,
    GetForegroundWindow, GetSystemMetrics, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, PWSTR};

const FULL_OVERLAY_W: i32 = 900;
const TAB_OVERLAY_W: i32 = 960;
const TAB_OVERLAY_H: i32 = 128;
const HEADER_H: i32 = 54;
const SECTION_HEADER_H: i32 = 28;
const COL_HEADER_H: i32 = 22;
const ROW_H: i32 = 32;
const FOOTER_H: i32 = 30;
const MAX_ENEMY_ROWS: usize = 8;

const TAB_HEADER_H: i32 = 38;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenderMode {
    Full,
    TabDocked,
}

#[derive(Debug, Clone)]
pub struct TrackerOverlayState {
    pub snapshot: Option<LiveTrackerSnapshot>,
    pub enabled: bool,
    pub pinned_full: bool,
    pub pinned_tab_bar: bool,
    pub hold_tab_enabled: bool,
    pub hotkey_label: String,
}

impl Default for TrackerOverlayState {
    fn default() -> Self {
        Self {
            snapshot: None,
            enabled: true,
            pinned_full: false,
            pinned_tab_bar: false,
            hold_tab_enabled: true,
            hotkey_label: "Alt+T".to_string(),
        }
    }
}

enum OverlayCommand {
    Update(TrackerOverlayState),
    Shutdown,
}

pub struct TrackerOverlay {
    tx: Sender<OverlayCommand>,
    handle: Option<JoinHandle<()>>,
}

impl TrackerOverlay {
    pub fn spawn() -> Self {
        let (tx, rx) = channel();
        let handle = std::thread::Builder::new()
            .name("upscale-tracker-overlay".to_string())
            .spawn(move || overlay_thread(rx))
            .ok();
        Self { tx, handle }
    }

    pub fn update(&self, state: TrackerOverlayState) {
        let _ = self.tx.send(OverlayCommand::Update(state));
    }

    pub fn shutdown(mut self) {
        let _ = self.tx.send(OverlayCommand::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for TrackerOverlay {
    fn drop(&mut self) {
        let _ = self.tx.send(OverlayCommand::Shutdown);
    }
}

unsafe extern "system" fn tracker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pump_messages() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn is_tab_held_in_valorant() -> bool {
    unsafe {
        let tab_down = (GetAsyncKeyState(VK_TAB.0 as i32) as u16 & 0x8000) != 0;
        if !tab_down {
            return false;
        }
        // Ignore Alt+Tab task switching so the tracker never flashes when switching windows.
        let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        if alt_down {
            return false;
        }
    }
    is_valorant_foreground()
}

fn is_valorant_foreground() -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return false;
    }

    let mut class_buf = [0u16; 64];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if class_len > 0 {
        let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
        if class_name == "UnrealWindow" {
            let mut title_buf = [0u16; 128];
            let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
            if title_len > 0 {
                let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
                if title.starts_with("VALORANT") {
                    return true;
                }
            }
        }
    }

    // Fallback: match by foreground process executable name (handles any window title/class variations).
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return false;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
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
    if ok.is_err() || size == 0 {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..size as usize]);
    path.to_ascii_lowercase()
        .ends_with("valorant-win64-shipping.exe")
}

fn create_dib(hdc: HDC, w: i32, h: i32) -> Option<(HBITMAP, *mut u8)> {
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbmp =
        unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        let _ = unsafe { DeleteObject(hbmp.into()) };
        return None;
    }
    Some((hbmp, bits as *mut u8))
}

fn create_font(face: &str, height: i32, weight: i32) -> HFONT {
    let mut lf = LOGFONTW {
        lfHeight: height,
        lfWeight: weight,
        lfCharSet: DEFAULT_CHARSET,
        lfOutPrecision: OUT_DEFAULT_PRECIS,
        lfClipPrecision: CLIP_DEFAULT_PRECIS,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    for (i, ch) in face.encode_utf16().take(31).enumerate() {
        lf.lfFaceName[i] = ch;
    }
    unsafe { CreateFontIndirectW(&lf) }
}

fn compute_full_overlay_size(snap: &LiveTrackerSnapshot) -> (i32, i32) {
    let ally_rows = snap.allies.len().clamp(1, 5) as i32;
    let enemy_rows = snap.enemies.len().min(MAX_ENEMY_ROWS) as i32;
    let mut h = HEADER_H + 10 + SECTION_HEADER_H + COL_HEADER_H + ally_rows * ROW_H + 10;
    if enemy_rows > 0 {
        h += 8 + SECTION_HEADER_H + COL_HEADER_H + enemy_rows * ROW_H + 10;
    }
    (FULL_OVERLAY_W, h + FOOTER_H)
}

fn compute_tab_overlay_size(_snap: &LiveTrackerSnapshot) -> (i32, i32) {
    (TAB_OVERLAY_W, TAB_OVERLAY_H)
}

struct OverlayFonts {
    title: HFONT,
    section: HFONT,
    col_hdr: HFONT,
    row_bold: HFONT,
    row_reg: HFONT,
    mono: HFONT,
    compact_bold: HFONT,
    compact_mono: HFONT,
}

impl OverlayFonts {
    fn new() -> Self {
        Self {
            title: create_font("Segoe UI Semibold", -18, 700),
            section: create_font("Segoe UI Semibold", -13, 700),
            col_hdr: create_font("Segoe UI Semibold", -11, 600),
            row_bold: create_font("Segoe UI Semibold", -14, 600),
            row_reg: create_font("Segoe UI", -13, 400),
            mono: create_font("Consolas", -13, 600),
            compact_bold: create_font("Segoe UI Semibold", -13, 600),
            compact_mono: create_font("Consolas", -12, 600),
        }
    }

    fn destroy(self) {
        unsafe {
            let _ = DeleteObject(self.title.into());
            let _ = DeleteObject(self.section.into());
            let _ = DeleteObject(self.col_hdr.into());
            let _ = DeleteObject(self.row_bold.into());
            let _ = DeleteObject(self.row_reg.into());
            let _ = DeleteObject(self.mono.into());
            let _ = DeleteObject(self.compact_bold.into());
            let _ = DeleteObject(self.compact_mono.into());
        }
    }
}

fn overlay_thread(rx: std::sync::mpsc::Receiver<OverlayCommand>) {
    let class_name = to_wide("UpscaleTrackerOverlayWnd");
    let hinst = unsafe { GetModuleHandleW(None) }.ok();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tracker_wnd_proc),
        hInstance: hinst.unwrap_or_default().into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_LAYERED
                | WS_EX_TOPMOST
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide("Upscale Live Tracker").as_ptr()),
            WS_POPUP,
            0,
            0,
            FULL_OVERLAY_W,
            320,
            None,
            None,
            hinst.map(Into::into),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    let mem_dc = unsafe { CreateCompatibleDC(None) };
    let text_dc = unsafe { CreateCompatibleDC(None) };
    let fonts = OverlayFonts::new();

    let mut cur_w = 0i32;
    let mut cur_h = 0i32;
    let mut out_dib: Option<(HBITMAP, *mut u8)> = None;
    let mut text_dib: Option<(HBITMAP, *mut u8)> = None;
    let mut state = TrackerOverlayState::default();
    let mut is_shown = false;
    let mut cached_paint_key: Option<(RenderMode, String, i64, bool, u32, u32, usize, String)> =
        None;
    let mut last_shown_mode: Option<RenderMode> = None;
    let mut last_topmost_refresh = std::time::Instant::now();
    let mut last_pos = (0i32, 0i32);

    loop {
        // Poll at ~60Hz while a live match is active with Hold-TAB enabled for instant response;
        // sleep longer when idle to keep CPU usage near zero.
        let poll_timeout =
            if state.enabled && state.hold_tab_enabled && state.snapshot.is_some() {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(60)
            };

        let mut shutdown = false;
        match rx.recv_timeout(poll_timeout) {
            Ok(OverlayCommand::Shutdown) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
            Ok(OverlayCommand::Update(next)) => {
                state = next;
                while let Ok(more) = rx.try_recv() {
                    match more {
                        OverlayCommand::Update(s) => state = s,
                        OverlayCommand::Shutdown => {
                            shutdown = true;
                            break;
                        }
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if shutdown {
            break;
        }

        let tab_held = state.enabled
            && state.hold_tab_enabled
            && state.snapshot.is_some()
            && is_tab_held_in_valorant();

        // Always prioritize Hold-TAB / TAB preview over pinned Alt+T so holding TAB in-game
        // reliably reveals the compact Round Timeline Bar right underneath the scoreboard.
        let desired_mode = if !state.enabled || state.snapshot.is_none() {
            None
        } else if state.pinned_tab_bar || tab_held {
            Some(RenderMode::TabDocked)
        } else if state.pinned_full {
            Some(RenderMode::Full)
        } else {
            None
        };

        match (desired_mode, state.snapshot.as_ref()) {
            (None, _) | (_, None) => {
                if is_shown {
                    unsafe {
                        let _ =
                            windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_HIDE);
                    }
                    is_shown = false;
                    last_shown_mode = None;
                }
            }
            (Some(mode), Some(snap)) => {
                let paint_key = (
                    mode,
                    snap.match_id.clone(),
                    snap.updated_at_ms,
                    snap.mmr_loaded,
                    snap.ally_score,
                    snap.enemy_score,
                    snap.round_history.len(),
                    state.hotkey_label.clone(),
                );
                let needs_repaint = cached_paint_key.as_ref() != Some(&paint_key);

                if needs_repaint {
                    let (desired_w, desired_h) = match mode {
                        RenderMode::Full => compute_full_overlay_size(snap),
                        RenderMode::TabDocked => compute_tab_overlay_size(snap),
                    };
                    if desired_w != cur_w || desired_h != cur_h || out_dib.is_none() {
                        if let Some((hbmp, _)) = out_dib.take() {
                            let _ = unsafe { DeleteObject(hbmp.into()) };
                        }
                        if let Some((hbmp, _)) = text_dib.take() {
                            let _ = unsafe { DeleteObject(hbmp.into()) };
                        }
                        out_dib = create_dib(mem_dc, desired_w, desired_h);
                        text_dib = create_dib(text_dc, desired_w, desired_h);
                        if let Some((hbmp, _)) = out_dib {
                            unsafe { SelectObject(mem_dc, hbmp.into()) };
                        }
                        if let Some((hbmp, _)) = text_dib {
                            unsafe { SelectObject(text_dc, hbmp.into()) };
                        }
                        cur_w = desired_w;
                        cur_h = desired_h;
                    }

                    if let (Some((_, out_bits)), Some((_, text_bits))) = (out_dib, text_dib) {
                        match mode {
                            RenderMode::Full => paint_full_overlay(
                                out_bits,
                                text_bits,
                                text_dc,
                                &fonts,
                                cur_w,
                                cur_h,
                                snap,
                                &state.hotkey_label,
                            ),
                            RenderMode::TabDocked => paint_tab_docked_overlay(
                                out_bits,
                                text_bits,
                                text_dc,
                                &fonts,
                                cur_w,
                                cur_h,
                                snap,
                            ),
                        }
                        cached_paint_key = Some(paint_key);
                    }
                }

                if needs_repaint || !is_shown || last_shown_mode != Some(mode) {
                    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1280);
                    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(720);
                    let pos_x = ((screen_w - cur_w) / 2).max(16);
                    let pos_y = match mode {
                        RenderMode::Full => ((screen_h - cur_h) / 3).max(48),
                        // Dock right below Valorant's native TAB scoreboard, cleanly above the bottom HUD.
                        RenderMode::TabDocked => {
                            ((screen_h * 66) / 100).min(screen_h - cur_h - 90).max(48)
                        }
                    };
                    last_pos = (pos_x, pos_y);

                    let pt_dst = POINT { x: pos_x, y: pos_y };
                    let sz = SIZE {
                        cx: cur_w,
                        cy: cur_h,
                    };
                    let pt_src = POINT { x: 0, y: 0 };
                    let blend = BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 255,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    };

                    unsafe {
                        // Match toast_overlay's proven order: show + assert topmost BEFORE UpdateLayeredWindow.
                        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                            hwnd,
                            SW_SHOWNOACTIVATE,
                        );
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            pos_x,
                            pos_y,
                            cur_w,
                            cur_h,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        let _ = UpdateLayeredWindow(
                            hwnd,
                            None,
                            Some(&pt_dst),
                            Some(&sz),
                            Some(mem_dc),
                            Some(&pt_src),
                            COLORREF(0),
                            Some(&blend),
                            ULW_ALPHA,
                        );
                    }
                    is_shown = true;
                    last_shown_mode = Some(mode);
                    last_topmost_refresh = std::time::Instant::now();
                } else if is_shown && last_topmost_refresh.elapsed() >= Duration::from_millis(120) {
                    // Re-assert topmost Z-order periodically so borderless game focus never covers the overlay.
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            last_pos.0,
                            last_pos.1,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                    }
                    last_topmost_refresh = std::time::Instant::now();
                }
            }
        }

        pump_messages();
    }

    fonts.destroy();
    if let Some((hbmp, _)) = out_dib {
        let _ = unsafe { DeleteObject(hbmp.into()) };
    }
    if let Some((hbmp, _)) = text_dib {
        let _ = unsafe { DeleteObject(hbmp.into()) };
    }
    unsafe {
        let _ = DeleteDC(mem_dc);
        let _ = DeleteDC(text_dc);
        let _ = DestroyWindow(hwnd);
    }
}

struct Canvas<'a> {
    out: &'a mut [u8],
    text: &'a mut [u8],
    text_dc: HDC,
    w: usize,
    h: usize,
}

impl<'a> Canvas<'a> {
    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rgb: (u8, u8, u8), alpha: u8) {
        let x0 = x0.clamp(0, self.w as i32) as usize;
        let x1 = x1.clamp(0, self.w as i32) as usize;
        let y0 = y0.clamp(0, self.h as i32) as usize;
        let y1 = y1.clamp(0, self.h as i32) as usize;
        let sa = (alpha as f32) / 255.0;
        let inv = 1.0 - sa;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = (y * self.w + x) * 4;
                let dst_b = self.out[idx] as f32;
                let dst_g = self.out[idx + 1] as f32;
                let dst_r = self.out[idx + 2] as f32;
                let dst_a = self.out[idx + 3] as f32;
                let out_a = (sa * 255.0 + dst_a * inv).clamp(0.0, 255.0);
                self.out[idx] = (rgb.2 as f32 * sa + dst_b * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 1] = (rgb.1 as f32 * sa + dst_g * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 2] = (rgb.0 as f32 * sa + dst_r * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 3] = out_a as u8;
            }
        }
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, rgb: (u8, u8, u8)) {
        let x0 = ((cx - radius - 1.0).floor() as i32).max(0) as usize;
        let x1 = ((cx + radius + 1.0).ceil() as i32).min(self.w as i32) as usize;
        let y0 = ((cy - radius - 1.0).floor() as i32).max(0) as usize;
        let y1 = ((cy + radius + 1.0).ceil() as i32).min(self.h as i32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let dy = (y as f32 + 0.5) - cy;
                let cov = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                if cov <= 0.001 {
                    continue;
                }
                let idx = (y * self.w + x) * 4;
                let inv = 1.0 - cov;
                self.out[idx] =
                    (rgb.2 as f32 * cov + self.out[idx] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 1] =
                    (rgb.1 as f32 * cov + self.out[idx + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 2] =
                    (rgb.0 as f32 * cov + self.out[idx + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 3] =
                    (255.0 * cov + self.out[idx + 3] as f32 * inv).clamp(0.0, 255.0) as u8;
            }
        }
    }

    fn draw_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        rgb: (u8, u8, u8),
    ) {
        let half = (thickness * 0.5).max(0.5);
        let pad = half + 1.5;
        let min_x = (x0.min(x1) - pad).floor().max(0.0) as usize;
        let max_x = (x0.max(x1) + pad).ceil().min(self.w as f32) as usize;
        let min_y = (y0.min(y1) - pad).floor().max(0.0) as usize;
        let max_y = (y0.max(y1) + pad).ceil().min(self.h as f32) as usize;
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;

        for y in min_y..max_y {
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let t = if len_sq > 1e-5 {
                    (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x0 + t * dx;
                let cy = y0 + t * dy;
                let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.001 {
                    continue;
                }
                let idx = (y * self.w + x) * 4;
                let inv = 1.0 - cov;
                self.out[idx] =
                    (rgb.2 as f32 * cov + self.out[idx] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 1] =
                    (rgb.1 as f32 * cov + self.out[idx + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 2] =
                    (rgb.0 as f32 * cov + self.out[idx + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 3] =
                    (255.0 * cov + self.out[idx + 3] as f32 * inv).clamp(0.0, 255.0) as u8;
            }
        }
    }

    fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, rgb: (u8, u8, u8)) {
        let half = (thickness * 0.5).max(0.5);
        let pad = radius + half + 1.5;
        let x0 = ((cx - pad).floor() as i32).max(0) as usize;
        let x1 = ((cx + pad).ceil() as i32).min(self.w as i32) as usize;
        let y0 = ((cy - pad).floor() as i32).max(0) as usize;
        let y1 = ((cy + pad).ceil() as i32).min(self.h as i32) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let dy = (y as f32 + 0.5) - cy;
                let dist = ((dx * dx + dy * dy).sqrt() - radius).abs();
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov <= 0.001 {
                    continue;
                }
                let idx = (y * self.w + x) * 4;
                let inv = 1.0 - cov;
                self.out[idx] =
                    (rgb.2 as f32 * cov + self.out[idx] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 1] =
                    (rgb.1 as f32 * cov + self.out[idx + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 2] =
                    (rgb.0 as f32 * cov + self.out[idx + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 3] =
                    (255.0 * cov + self.out[idx + 3] as f32 * inv).clamp(0.0, 255.0) as u8;
            }
        }
    }

    /// Draws a crisp pixel-aligned vector icon representing how a round was decided (or side icon mid-match).
    fn draw_round_icon(&mut self, cx: f32, cy: f32, outcome: &LiveRoundOutcome, rgb: (u8, u8, u8)) {
        match outcome.reason {
            RoundEndReason::Elimination => {
                // Crosshair / Elimination icon
                self.stroke_circle(cx, cy, 4.8, 1.4, rgb);
                self.fill_circle(cx, cy, 1.3, rgb);
                self.draw_line(cx, cy - 7.5, cx, cy - 3.6, 1.4, rgb);
                self.draw_line(cx, cy + 3.6, cx, cy + 7.5, 1.4, rgb);
                self.draw_line(cx - 7.5, cy, cx - 3.6, cy, 1.4, rgb);
                self.draw_line(cx + 3.6, cy, cx + 7.5, cy, 1.4, rgb);
            }
            RoundEndReason::SpikeDetonated => {
                // Starburst / Spike Explosion icon
                self.fill_circle(cx, cy, 2.3, rgb);
                for i in 0..8 {
                    let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let outer_r = if i % 2 == 0 { 7.4 } else { 5.4 };
                    let sx = cx + angle.cos() * 2.4;
                    let sy = cy + angle.sin() * 2.4;
                    let ex = cx + angle.cos() * outer_r;
                    let ey = cy + angle.sin() * outer_r;
                    self.draw_line(sx, sy, ex, ey, 1.45, rgb);
                }
            }
            RoundEndReason::SpikeDefused => {
                // Defuse ring + bold checkmark
                self.stroke_circle(cx, cy, 6.2, 1.3, rgb);
                self.draw_line(cx - 3.0, cy + 0.3, cx - 0.6, cy + 2.8, 1.65, rgb);
                self.draw_line(cx - 0.6, cy + 2.8, cx + 3.4, cy - 2.4, 1.65, rgb);
            }
            RoundEndReason::TimeExpired => {
                // Clock face + hands
                self.stroke_circle(cx, cy, 6.0, 1.4, rgb);
                self.draw_line(cx, cy, cx, cy - 3.6, 1.4, rgb);
                self.draw_line(cx, cy, cx + 2.8, cy + 1.6, 1.4, rgb);
            }
            RoundEndReason::Surrender => {
                // Surrender flag
                self.draw_line(cx - 3.2, cy - 6.0, cx - 3.2, cy + 6.2, 1.5, rgb);
                self.draw_line(cx - 3.0, cy - 5.5, cx + 4.2, cy - 2.8, 1.5, rgb);
                self.draw_line(cx + 4.2, cy - 2.8, cx - 3.0, cy + 0.2, 1.5, rgb);
            }
            RoundEndReason::Unknown => {
                // Live mid-match fallback: draw winning side icon (Attack Blade vs Defense Shield)
                let winner_attacking = if outcome.ally_won {
                    outcome.ally_attacking
                } else {
                    !outcome.ally_attacking
                };
                if winner_attacking {
                    // Attack sword / spear tip pointing up-right
                    self.draw_line(cx - 4.8, cy + 4.8, cx + 4.6, cy - 4.6, 1.7, rgb);
                    self.draw_line(cx + 0.8, cy - 4.8, cx + 4.8, cy - 4.8, 1.5, rgb);
                    self.draw_line(cx + 4.8, cy - 4.8, cx + 4.8, cy - 0.8, 1.5, rgb);
                    self.draw_line(cx - 4.4, cy + 1.2, cx - 1.2, cy + 4.4, 1.5, rgb);
                } else {
                    // Defense shield outline
                    self.draw_line(cx - 4.8, cy - 4.8, cx + 4.8, cy - 4.8, 1.5, rgb);
                    self.draw_line(cx - 4.8, cy - 4.8, cx - 4.8, cy + 0.6, 1.5, rgb);
                    self.draw_line(cx + 4.8, cy - 4.8, cx + 4.8, cy + 0.6, 1.5, rgb);
                    self.draw_line(cx - 4.8, cy + 0.6, cx, cy + 6.0, 1.5, rgb);
                    self.draw_line(cx + 4.8, cy + 0.6, cx, cy + 6.0, 1.5, rgb);
                    self.draw_line(cx, cy - 2.6, cx, cy + 3.0, 1.2, rgb);
                }
            }
        }
    }

    /// Draws the half-time side-swap circular arrow icon (↻) between Round 12 and Round 13.
    fn draw_swap_icon(&mut self, cx: f32, cy: f32, rgb: (u8, u8, u8)) {
        let r = 6.0f32;
        let steps = 10;
        // Upper arc: -155 deg .. -20 deg
        for i in 0..steps {
            let a0 = (-155.0 + (135.0 * i as f32 / steps as f32)).to_radians();
            let a1 = (-155.0 + (135.0 * (i + 1) as f32 / steps as f32)).to_radians();
            self.draw_line(
                cx + a0.cos() * r,
                cy + a0.sin() * r,
                cx + a1.cos() * r,
                cy + a1.sin() * r,
                1.4,
                rgb,
            );
        }
        // Upper-right arrowhead
        let tip1_x = cx + (-20.0f32).to_radians().cos() * r;
        let tip1_y = cy + (-20.0f32).to_radians().sin() * r;
        self.draw_line(tip1_x, tip1_y, tip1_x - 3.2, tip1_y - 0.8, 1.35, rgb);
        self.draw_line(tip1_x, tip1_y, tip1_x - 0.3, tip1_y - 3.3, 1.35, rgb);

        // Lower arc: +25 deg .. +160 deg
        for i in 0..steps {
            let a0 = (25.0 + (135.0 * i as f32 / steps as f32)).to_radians();
            let a1 = (25.0 + (135.0 * (i + 1) as f32 / steps as f32)).to_radians();
            self.draw_line(
                cx + a0.cos() * r,
                cy + a0.sin() * r,
                cx + a1.cos() * r,
                cy + a1.sin() * r,
                1.4,
                rgb,
            );
        }
        // Lower-left arrowhead
        let tip2_x = cx + (160.0f32).to_radians().cos() * r;
        let tip2_y = cy + (160.0f32).to_radians().sin() * r;
        self.draw_line(tip2_x, tip2_y, tip2_x + 3.2, tip2_y + 0.8, 1.35, rgb);
        self.draw_line(tip2_x, tip2_y, tip2_x + 0.3, tip2_y + 3.3, 1.35, rgb);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        font: HFONT,
        text: &str,
        rgb: (u8, u8, u8),
        flags: DRAW_TEXT_FORMAT,
    ) {
        if text.is_empty() {
            return;
        }
        let cx0 = x0.clamp(0, self.w as i32) as usize;
        let cx1 = x1.clamp(0, self.w as i32) as usize;
        let cy0 = y0.clamp(0, self.h as i32) as usize;
        let cy1 = y1.clamp(0, self.h as i32) as usize;
        if cx0 >= cx1 || cy0 >= cy1 {
            return;
        }

        for y in cy0..cy1 {
            let row_start = (y * self.w + cx0) * 4;
            let row_end = (y * self.w + cx1) * 4;
            self.text[row_start..row_end].fill(0);
        }

        let mut u16_buf: Vec<u16> = text.encode_utf16().collect();
        let mut rc = RECT {
            left: x0,
            top: y0,
            right: x1,
            bottom: y1,
        };
        unsafe {
            let _ = SetBkMode(self.text_dc, TRANSPARENT);
            let _ = SetTextColor(self.text_dc, COLORREF(0x00FF_FFFF));
            let old_f = SelectObject(self.text_dc, font.into());
            let _ = DrawTextW(
                self.text_dc,
                &mut u16_buf,
                &mut rc,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(self.text_dc, old_f);
        }

        for y in cy0..cy1 {
            for x in cx0..cx1 {
                let idx = (y * self.w + x) * 4;
                let cov_u8 = self.text[idx + 1];
                if cov_u8 == 0 {
                    continue;
                }
                let cov = (cov_u8 as f32) / 255.0;
                let inv = 1.0 - cov;
                let dst_b = self.out[idx] as f32;
                let dst_g = self.out[idx + 1] as f32;
                let dst_r = self.out[idx + 2] as f32;
                let dst_a = self.out[idx + 3] as f32;
                self.out[idx] = (rgb.2 as f32 * cov + dst_b * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 1] = (rgb.1 as f32 * cov + dst_g * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 2] = (rgb.0 as f32 * cov + dst_r * inv).clamp(0.0, 255.0) as u8;
                self.out[idx + 3] = (255.0 * cov + dst_a * inv).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn rounded_rect_alpha(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let dx = (px + 0.5 - cx).abs() - (cx - r);
    let dy = (py + 0.5 - cy).abs() - (cy - r);
    let dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

fn paint_card_backdrop(out_slice: &mut [u8], w: usize, h: usize, radius: f32, max_alpha: f32) {
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let cov = rounded_rect_alpha(x as f32, y as f32, wf, hf, radius);
            if cov <= 0.001 {
                out_slice[idx] = 0;
                out_slice[idx + 1] = 0;
                out_slice[idx + 2] = 0;
                out_slice[idx + 3] = 0;
                continue;
            }
            let inner = rounded_rect_alpha(
                x as f32 - 1.0,
                y as f32 - 1.0,
                wf - 2.0,
                hf - 2.0,
                (radius - 1.0).max(2.0),
            );
            let border = (cov - inner).clamp(0.0, 1.0);
            let mut r = 13.0f32;
            let mut g = 15.0f32;
            let mut b = 22.0f32;
            if border > 0.05 {
                r = r + (255.0 - r) * (border * 0.16);
                g = g + (255.0 - g) * (border * 0.16);
                b = b + (255.0 - b) * (border * 0.18);
            }
            let alpha = (cov * max_alpha).clamp(0.0, 255.0);
            let premul = alpha / 255.0;
            out_slice[idx] = (b * premul) as u8;
            out_slice[idx + 1] = (g * premul) as u8;
            out_slice[idx + 2] = (r * premul) as u8;
            out_slice[idx + 3] = alpha as u8;
        }
    }
}

/// Tracker.gg-style horizontal Round-by-Round Match Timeline Bar shown while holding TAB in Valorant.
/// Docked neatly underneath Valorant's native scoreboard, showing live score, current round/side,
/// half scores, streak, and a 1..12 [↻] 13..24 [OT] win/loss timeline with crisp icons.
#[allow(clippy::too_many_arguments)]
fn paint_tab_docked_overlay(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    fonts: &OverlayFonts,
    w_i32: i32,
    h_i32: i32,
    snap: &LiveTrackerSnapshot,
) {
    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let len = w * h * 4;
    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts_mut(text_bits, len) };

    paint_card_backdrop(out_slice, w, h, 10.0, 238.0);

    let mut canvas = Canvas {
        out: out_slice,
        text: text_slice,
        text_dc,
        w,
        h,
    };

    const TEAL: (u8, u8, u8) = (52, 224, 150);
    const CRIMSON: (u8, u8, u8) = (255, 76, 92);
    const GOLD: (u8, u8, u8) = (245, 192, 74);

    // ── Top Header Strip (y: 2..38) ─────────────────────────────────────────
    canvas.fill_rect(2, 2, w_i32 - 2, TAB_HEADER_H, (19, 23, 33), 238);
    canvas.fill_rect(2, 2, 6, TAB_HEADER_H, CRIMSON, 255);
    canvas.fill_rect(2, TAB_HEADER_H, w_i32 - 2, TAB_HEADER_H + 1, (255, 255, 255), 26);

    canvas.draw_text(
        16,
        2,
        168,
        TAB_HEADER_H,
        fonts.section,
        "UPSCALE TRACKER",
        (246, 248, 255),
        DT_LEFT,
    );

    let match_meta = format!("{}  ·  {}", snap.map_name.to_uppercase(), snap.queue_mode);
    canvas.draw_text(
        172,
        2,
        356,
        TAB_HEADER_H,
        fonts.compact_bold,
        &match_meta,
        (158, 168, 190),
        DT_LEFT,
    );

    if snap.phase == LiveMatchPhase::InGame {
        // Live Score Pill: [ 9 : 6 ]
        canvas.fill_rect(364, 7, 444, TAB_HEADER_H - 5, (27, 32, 46), 245);
        canvas.draw_text(
            366,
            7,
            398,
            TAB_HEADER_H - 5,
            fonts.row_bold,
            &snap.ally_score.to_string(),
            TEAL,
            DT_RIGHT,
        );
        canvas.draw_text(
            398,
            7,
            410,
            TAB_HEADER_H - 5,
            fonts.compact_bold,
            ":",
            (150, 160, 182),
            DT_CENTER,
        );
        canvas.draw_text(
            410,
            7,
            442,
            TAB_HEADER_H - 5,
            fonts.row_bold,
            &snap.enemy_score.to_string(),
            CRIMSON,
            DT_LEFT,
        );

        // Current Round + Side Pill: [ R16 ] [ DEF ]
        let cur_round = snap.current_round();
        let rd_label = if cur_round > 24 {
            format!("OT R{}", cur_round)
        } else {
            format!("ROUND {}", cur_round)
        };
        canvas.draw_text(
            454,
            2,
            524,
            TAB_HEADER_H,
            fonts.compact_mono,
            &rd_label,
            (230, 236, 248),
            DT_LEFT,
        );

        if let Some(is_atk) = snap.is_ally_attacking_round(cur_round) {
            let (side_txt, side_rgb) = if is_atk {
                ("ATK", CRIMSON)
            } else {
                ("DEF", TEAL)
            };
            canvas.fill_rect(528, 9, 566, TAB_HEADER_H - 7, side_rgb, 42);
            canvas.draw_text(
                528,
                9,
                566,
                TAB_HEADER_H - 7,
                fonts.col_hdr,
                side_txt,
                side_rgb,
                DT_CENTER,
            );
        }

        // Half Scores
        let (h1_a, h1_e) = snap.first_half_score();
        let half_txt = if cur_round > 12 {
            let (h2_a, h2_e) = snap.second_half_score();
            format!("1H {}-{}  ·  2H {}-{}", h1_a, h1_e, h2_a, h2_e)
        } else {
            format!("1ST HALF  {}-{}", h1_a, h1_e)
        };
        canvas.draw_text(
            578,
            2,
            702,
            TAB_HEADER_H,
            fonts.compact_mono,
            &half_txt,
            (178, 188, 208),
            DT_LEFT,
        );

        // Streak or Lobby Avg
        if let Some((win_streak, count)) = snap.current_streak()
            && count >= 2
        {
            let (st_txt, st_rgb) = if win_streak {
                (format!("{}W STREAK", count), TEAL)
            } else {
                (format!("{}L STREAK", count), CRIMSON)
            };
            canvas.fill_rect(708, 9, 782, TAB_HEADER_H - 7, st_rgb, 34);
            canvas.draw_text(
                708,
                9,
                782,
                TAB_HEADER_H - 7,
                fonts.col_hdr,
                &st_txt,
                st_rgb,
                DT_CENTER,
            );
        } else {
            let ally_avg = snap
                .team_avg_tier(true)
                .map(rank_tier_short)
                .unwrap_or("UNR");
            let enemy_avg = snap
                .team_avg_tier(false)
                .map(rank_tier_short)
                .unwrap_or("UNR");
            let avg_txt = if snap.mmr_loaded {
                format!("{} v {}", ally_avg, enemy_avg)
            } else {
                "SYNCING...".to_string()
            };
            canvas.draw_text(
                706,
                2,
                784,
                TAB_HEADER_H,
                fonts.compact_mono,
                &avg_txt,
                if snap.mmr_loaded { (172, 182, 204) } else { GOLD },
                DT_CENTER,
            );
        }
    } else {
        canvas.fill_rect(364, 9, 466, TAB_HEADER_H - 7, GOLD, 42);
        canvas.draw_text(
            364,
            9,
            466,
            TAB_HEADER_H - 7,
            fonts.col_hdr,
            "AGENT SELECT",
            GOLD,
            DT_CENTER,
        );
    }

    // Right hint + [HOLD TAB] keycap badge
    canvas.draw_text(
        786,
        2,
        864,
        TAB_HEADER_H,
        fonts.col_hdr,
        "Alt+T Ranks",
        (132, 142, 164),
        DT_RIGHT,
    );
    canvas.fill_rect(w_i32 - 88, 8, w_i32 - 14, TAB_HEADER_H - 6, (34, 40, 56), 240);
    canvas.draw_text(
        w_i32 - 88,
        8,
        w_i32 - 14,
        TAB_HEADER_H - 6,
        fonts.col_hdr,
        "HOLD TAB",
        (188, 198, 218),
        DT_CENTER,
    );

    // ── Round Timeline Body (y: 39..126) ────────────────────────────────────
    if snap.phase == LiveMatchPhase::Pregame {
        canvas.fill_circle(162.0, 82.0, 4.0, GOLD);
        canvas.draw_text(
            174,
            48,
            w_i32 - 24,
            116,
            fonts.compact_bold,
            "Match round timeline starts automatically on Round 1  —  Press Alt+T anytime to inspect full lobby ranks",
            (188, 198, 218),
            DT_LEFT,
        );
        return;
    }

    // Left Team Lane Labels (x: 12..54)
    let center_y = 74;
    canvas.fill_rect(12, 46, 15, center_y - 4, TEAL, 230);
    canvas.draw_text(19, 44, 54, center_y - 2, fonts.col_hdr, "WIN", TEAL, DT_LEFT);

    canvas.fill_rect(12, center_y + 4, 15, 102, CRIMSON, 230);
    canvas.draw_text(
        19,
        center_y + 2,
        54,
        104,
        fonts.col_hdr,
        "LOSS",
        CRIMSON,
        DT_LEFT,
    );

    canvas.draw_text(
        14,
        104,
        54,
        122,
        fonts.col_hdr,
        "RD",
        (114, 124, 146),
        DT_LEFT,
    );

    // 26 horizontal slots: R1..R12 (12), Swap (1), R13..R24 (12), OT (1)
    // Start x = 58, slot_w = 34 -> total width = 884 (ends at x = 942)
    let timeline_x0 = 58;
    let slot_w = 34;
    let timeline_x1 = timeline_x0 + 26 * slot_w;

    // Horizontal center divider line splitting Ally Wins (top) & Enemy Wins (bottom)
    canvas.fill_rect(timeline_x0, center_y, timeline_x1, center_y + 1, (255, 255, 255), 36);

    let current_round = snap.current_round();

    for slot_idx in 0..26i32 {
        let sx = timeline_x0 + slot_idx * slot_w;
        let cx = sx as f32 + (slot_w as f32) * 0.5;

        // Slot 12: Half-time Side-Swap Divider
        if slot_idx == 12 {
            canvas.fill_rect(sx + slot_w / 2, 44, sx + slot_w / 2 + 1, 63, (255, 255, 255), 26);
            canvas.fill_rect(sx + slot_w / 2, 85, sx + slot_w / 2 + 1, 104, (255, 255, 255), 26);
            canvas.draw_swap_icon(cx, center_y as f32, (164, 176, 200));
            canvas.draw_text(
                sx,
                104,
                sx + slot_w,
                122,
                fonts.col_hdr,
                "HALF",
                (118, 128, 150),
                DT_CENTER,
            );
            continue;
        }

        // Map slot index to round number / OT
        let is_ot_slot = slot_idx == 25;
        let round_num: u32 = if slot_idx < 12 {
            (slot_idx + 1) as u32
        } else if slot_idx < 25 {
            slot_idx as u32 // slot 13 -> R13 .. slot 24 -> R24
        } else {
            25
        };

        let outcome: Option<&LiveRoundOutcome> = if is_ot_slot {
            snap.round_history.iter().rev().find(|r| r.round_num >= 25)
        } else {
            snap.round_history.iter().find(|r| r.round_num == round_num)
        };

        let is_current = if is_ot_slot {
            current_round >= 25
        } else {
            round_num == current_round
        };

        if let Some(o) = outcome {
            if o.ally_won {
                canvas.fill_rect(sx + 3, 45, sx + slot_w - 3, center_y - 1, TEAL, 26);
                canvas.fill_rect(sx + 3, center_y - 2, sx + slot_w - 3, center_y, TEAL, 220);
                canvas.draw_round_icon(cx, 58.0, o, TEAL);
            } else {
                canvas.fill_rect(sx + 3, center_y + 2, sx + slot_w - 3, 102, CRIMSON, 26);
                canvas.fill_rect(sx + 3, center_y + 1, sx + slot_w - 3, center_y + 3, CRIMSON, 220);
                canvas.draw_round_icon(cx, 88.5, o, CRIMSON);
            }
        } else if is_current {
            canvas.fill_rect(sx + 3, 45, sx + slot_w - 3, 102, GOLD, 18);
            canvas.fill_circle(cx, center_y as f32 + 0.5, 3.0, GOLD);
        } else {
            canvas.fill_circle(cx, center_y as f32 + 0.5, 1.4, (78, 86, 104));
        }

        // Bottom round number label
        let lbl = if is_ot_slot {
            "OT".to_string()
        } else {
            round_num.to_string()
        };
        if is_current {
            canvas.fill_rect(sx + 4, 105, sx + slot_w - 4, 121, GOLD, 44);
            canvas.draw_text(
                sx,
                104,
                sx + slot_w,
                122,
                fonts.compact_mono,
                &lbl,
                (255, 224, 128),
                DT_CENTER,
            );
        } else {
            let num_col = if outcome.is_some() {
                (206, 214, 230)
            } else {
                (92, 102, 124)
            };
            canvas.draw_text(
                sx,
                104,
                sx + slot_w,
                122,
                fonts.compact_mono,
                &lbl,
                num_col,
                DT_CENTER,
            );
        }
    }
}

/// Full detailed Tracker.gg overlay toggled via Alt+T (or auto-shown during Agent Select).
#[allow(clippy::too_many_arguments)]
fn paint_full_overlay(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    fonts: &OverlayFonts,
    w_i32: i32,
    h_i32: i32,
    snap: &LiveTrackerSnapshot,
    hotkey_label: &str,
) {
    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let len = w * h * 4;
    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts_mut(text_bits, len) };

    paint_card_backdrop(out_slice, w, h, 14.0, 238.0);

    let mut canvas = Canvas {
        out: out_slice,
        text: text_slice,
        text_dc,
        w,
        h,
    };

    // Header bar background
    canvas.fill_rect(2, 2, w_i32 - 2, HEADER_H, (19, 22, 32), 230);
    canvas.fill_rect(2, HEADER_H, w_i32 - 2, HEADER_H + 1, (255, 255, 255), 24);

    // Phase pill
    let (pill_rgb, pill_text_rgb) = match snap.phase {
        LiveMatchPhase::Pregame => ((245, 183, 66), (14, 16, 22)),
        LiveMatchPhase::InGame => ((255, 70, 85), (255, 255, 255)),
    };
    canvas.fill_rect(18, 15, 134, 39, pill_rgb, 240);
    canvas.draw_text(
        18,
        15,
        134,
        39,
        fonts.col_hdr,
        snap.phase.label(),
        pill_text_rgb,
        DT_CENTER,
    );

    // Map + Queue title
    let title = format!("{}  ·  {}", snap.map_name.to_uppercase(), snap.queue_mode);
    canvas.draw_text(
        148,
        12,
        620,
        42,
        fonts.title,
        &title,
        (244, 246, 252),
        DT_LEFT,
    );

    // Right side status / branding
    let status_lbl = if snap.mmr_loaded {
        "UPSCALE TRACKER".to_string()
    } else {
        "LOADING RANKS...".to_string()
    };
    let status_rgb = if snap.mmr_loaded {
        (160, 168, 186)
    } else {
        (245, 183, 66)
    };
    canvas.draw_text(
        630,
        12,
        w_i32 - 18,
        42,
        fonts.section,
        &status_lbl,
        status_rgb,
        DT_RIGHT,
    );

    // Draw Ally team section
    let mut y = HEADER_H + 10;
    let ally_avg = snap
        .team_avg_tier(true)
        .map(|t| format!("AVG {}", rank_tier_short(t)))
        .unwrap_or_else(|| "UNRANKED".to_string());
    let ally_banner = format!("MY TEAM ({})  ·  {}", snap.allies.len(), ally_avg);
    y = paint_team_section(
        &mut canvas,
        fonts,
        w_i32,
        y,
        &ally_banner,
        (43, 217, 138),
        &snap.allies[..snap.allies.len().min(5)],
        snap.mmr_loaded,
    );

    // Draw Enemy team section if present
    if !snap.enemies.is_empty() {
        y += 8;
        let enemy_avg = snap
            .team_avg_tier(false)
            .map(|t| format!("AVG {}", rank_tier_short(t)))
            .unwrap_or_else(|| "UNRANKED".to_string());
        let enemy_banner = format!("ENEMY TEAM ({})  ·  {}", snap.enemies.len(), enemy_avg);
        let _ = paint_team_section(
            &mut canvas,
            fonts,
            w_i32,
            y,
            &enemy_banner,
            (255, 70, 85),
            &snap.enemies[..snap.enemies.len().min(MAX_ENEMY_ROWS)],
            snap.mmr_loaded,
        );
    }

    // Footer bar
    let footer_y = h_i32 - FOOTER_H;
    canvas.fill_rect(2, footer_y, w_i32 - 2, footer_y + 1, (255, 255, 255), 18);
    let hint = format!(
        "Hold TAB in-game for scoreboard bar   ·   Press {} to toggle full view",
        hotkey_label
    );
    canvas.draw_text(
        18,
        footer_y + 2,
        w_i32 - 18,
        h_i32 - 2,
        fonts.col_hdr,
        &hint,
        (134, 142, 160),
        DT_CENTER,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_team_section(
    canvas: &mut Canvas<'_>,
    fonts: &OverlayFonts,
    w: i32,
    start_y: i32,
    banner_title: &str,
    accent: (u8, u8, u8),
    players: &[LiveTrackerPlayer],
    mmr_loaded: bool,
) -> i32 {
    let mut y = start_y;

    // Section banner
    canvas.fill_rect(14, y, w - 14, y + SECTION_HEADER_H, accent, 32);
    canvas.fill_rect(14, y, 18, y + SECTION_HEADER_H, accent, 235);
    canvas.draw_text(
        28,
        y,
        w - 24,
        y + SECTION_HEADER_H,
        fonts.section,
        banner_title,
        accent,
        DT_LEFT,
    );
    y += SECTION_HEADER_H;

    // Column headers
    let hdr_col = (128, 136, 154);
    canvas.draw_text(26, y, 128, y + COL_HEADER_H, fonts.col_hdr, "AGENT", hdr_col, DT_LEFT);
    canvas.draw_text(132, y, 368, y + COL_HEADER_H, fonts.col_hdr, "PLAYER", hdr_col, DT_LEFT);
    canvas.draw_text(372, y, 434, y + COL_HEADER_H, fonts.col_hdr, "LEVEL", hdr_col, DT_CENTER);
    canvas.draw_text(442, y, 606, y + COL_HEADER_H, fonts.col_hdr, "CURRENT RANK", hdr_col, DT_LEFT);
    canvas.draw_text(612, y, 706, y + COL_HEADER_H, fonts.col_hdr, "RR / LAST", hdr_col, DT_LEFT);
    canvas.draw_text(712, y, 804, y + COL_HEADER_H, fonts.col_hdr, "PEAK", hdr_col, DT_LEFT);
    canvas.draw_text(808, y, w - 20, y + COL_HEADER_H, fonts.col_hdr, "ACT WIN%", hdr_col, DT_RIGHT);
    y += COL_HEADER_H;

    for (idx, p) in players.iter().enumerate() {
        let row_bg = if p.is_self {
            (46, 52, 74)
        } else if idx % 2 == 0 {
            (22, 25, 36)
        } else {
            (17, 20, 29)
        };
        canvas.fill_rect(
            14,
            y,
            w - 14,
            y + ROW_H - 2,
            row_bg,
            if p.is_self { 210 } else { 180 },
        );

        let bar_rgb = if p.is_self { (245, 195, 72) } else { accent };
        canvas.fill_rect(14, y + 3, 17, y + ROW_H - 5, bar_rgb, 240);

        // Agent
        let agent_rgb = if p.agent_locked {
            (224, 228, 240)
        } else {
            (150, 158, 176)
        };
        canvas.draw_text(
            26,
            y,
            128,
            y + ROW_H - 2,
            fonts.row_bold,
            &p.agent_name,
            agent_rgb,
            DT_LEFT,
        );

        // Player Name#Tag
        let mut display_name = p.riot_id();
        if p.is_self {
            display_name.push_str("  [YOU]");
        } else if p.incognito {
            display_name.push_str("  [S]");
        }
        let name_rgb = if p.is_self {
            (255, 226, 130)
        } else {
            (242, 245, 252)
        };
        canvas.draw_text(
            132,
            y,
            368,
            y + ROW_H - 2,
            fonts.row_bold,
            &display_name,
            name_rgb,
            DT_LEFT,
        );

        // Account Level
        let lvl_str = if p.account_level > 0 {
            format!("Lv.{}", p.account_level)
        } else {
            "-".to_string()
        };
        canvas.draw_text(
            372,
            y,
            434,
            y + ROW_H - 2,
            fonts.mono,
            &lvl_str,
            (156, 164, 182),
            DT_CENTER,
        );

        // Current Rank + colored dot
        let tier_rgb = rank_tier_rgb(p.current_tier);
        let rank_str = if !mmr_loaded && p.current_tier == 0 {
            "...".to_string()
        } else if p.leaderboard_rank > 0 {
            format!("{} #{}", rank_tier_name(p.current_tier), p.leaderboard_rank)
        } else {
            rank_tier_name(p.current_tier).to_string()
        };
        canvas.fill_circle(450.0, (y + (ROW_H - 2) / 2) as f32, 4.5, tier_rgb);
        canvas.draw_text(
            462,
            y,
            606,
            y + ROW_H - 2,
            fonts.row_bold,
            &rank_str,
            tier_rgb,
            DT_LEFT,
        );

        // RR + last match delta
        if p.current_tier >= 3 {
            let rr_str = format!("{} RR", p.current_rr);
            canvas.draw_text(
                612,
                y,
                664,
                y + ROW_H - 2,
                fonts.mono,
                &rr_str,
                (224, 228, 238),
                DT_LEFT,
            );
            if let Some(delta) = p.last_rr_delta {
                let (d_str, d_rgb) = if delta >= 0 {
                    (format!("+{}", delta), (62, 224, 146))
                } else {
                    (format!("{}", delta), (255, 92, 108))
                };
                canvas.draw_text(
                    664,
                    y,
                    708,
                    y + ROW_H - 2,
                    fonts.mono,
                    &d_str,
                    d_rgb,
                    DT_LEFT,
                );
            }
        } else {
            canvas.draw_text(
                612,
                y,
                706,
                y + ROW_H - 2,
                fonts.mono,
                "-",
                (118, 126, 144),
                DT_LEFT,
            );
        }

        // Peak Rank
        let peak_rgb = rank_tier_rgb(p.peak_tier);
        let peak_str = if p.peak_tier >= 3 {
            rank_tier_short(p.peak_tier).to_string()
        } else if !mmr_loaded {
            "...".to_string()
        } else {
            "-".to_string()
        };
        canvas.draw_text(
            712,
            y,
            804,
            y + ROW_H - 2,
            fonts.row_bold,
            &peak_str,
            peak_rgb,
            DT_LEFT,
        );

        // Win Rate
        if let Some(wr) = p.win_rate_pct() {
            let wr_str = format!("{:.0}% ({}W)", wr, p.season_wins);
            let wr_rgb = if wr >= 53.0 {
                (62, 224, 146)
            } else if wr < 46.0 {
                (255, 92, 108)
            } else {
                (212, 218, 230)
            };
            canvas.draw_text(
                808,
                y,
                w - 20,
                y + ROW_H - 2,
                fonts.mono,
                &wr_str,
                wr_rgb,
                DT_RIGHT,
            );
        } else {
            canvas.draw_text(
                808,
                y,
                w - 20,
                y + ROW_H - 2,
                fonts.row_reg,
                "-",
                (118, 126, 144),
                DT_RIGHT,
            );
        }

        y += ROW_H;
    }

    y + 10
}
