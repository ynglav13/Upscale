use riot_detector::{
    LiveMatchPhase, LiveTrackerPlayer, LiveTrackerSnapshot, rank_tier_name, rank_tier_rgb,
    rank_tier_short,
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
const HEADER_H: i32 = 54;
const SECTION_HEADER_H: i32 = 28;
const COL_HEADER_H: i32 = 22;
const ROW_H: i32 = 32;
const FOOTER_H: i32 = 30;
const MAX_ENEMY_ROWS: usize = 8;

const TAB_HEADER_H: i32 = 36;
const TAB_SUBHDR_H: i32 = 22;
const TAB_ROW_H: i32 = 30;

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

fn compute_tab_overlay_size(snap: &LiveTrackerSnapshot) -> (i32, i32) {
    let ally_rows = snap.allies.len().clamp(1, 5);
    let enemy_rows = snap.enemies.len().min(5);
    let rows = ally_rows.max(enemy_rows) as i32;
    let h = TAB_HEADER_H + 6 + TAB_SUBHDR_H + rows * TAB_ROW_H + 10;
    (TAB_OVERLAY_W, h)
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
    let mut cached_paint_key: Option<(RenderMode, String, i64, bool, String)> = None;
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

        let desired_mode = if !state.enabled || state.snapshot.is_none() {
            None
        } else if state.pinned_full {
            Some(RenderMode::Full)
        } else if state.pinned_tab_bar || tab_held {
            Some(RenderMode::TabDocked)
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
                        // Dock neatly right below Valorant's native TAB scoreboard, above the bottom HP/Ammo HUD.
                        RenderMode::TabDocked => {
                            ((screen_h * 63) / 100).min(screen_h - cur_h - 88).max(48)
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

/// Sleek 2-column Tracker.gg-style scoreboard companion bar shown while holding TAB in Valorant.
/// Docked neatly underneath Valorant's native scoreboard without covering KDA/Ult/Loadout.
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

    paint_card_backdrop(out_slice, w, h, 10.0, 236.0);

    let mut canvas = Canvas {
        out: out_slice,
        text: text_slice,
        text_dc,
        w,
        h,
    };

    // Compact top Tracker.gg-style header strip
    canvas.fill_rect(2, 2, w_i32 - 2, TAB_HEADER_H, (19, 23, 33), 235);
    canvas.fill_rect(2, 2, 6, TAB_HEADER_H, (255, 70, 85), 255);
    canvas.fill_rect(2, TAB_HEADER_H, w_i32 - 2, TAB_HEADER_H + 1, (255, 255, 255), 26);

    canvas.draw_text(
        16,
        2,
        196,
        TAB_HEADER_H,
        fonts.section,
        "UPSCALE TRACKER",
        (246, 248, 255),
        DT_LEFT,
    );

    let match_meta = format!("{}  ·  {}", snap.map_name.to_uppercase(), snap.queue_mode);
    canvas.draw_text(
        200,
        2,
        460,
        TAB_HEADER_H,
        fonts.compact_bold,
        &match_meta,
        (164, 174, 194),
        DT_LEFT,
    );

    // Team Average Rank comparison pills in top bar
    let ally_avg = snap
        .team_avg_tier(true)
        .map(rank_tier_short)
        .unwrap_or("UNR");
    let enemy_avg = snap
        .team_avg_tier(false)
        .map(rank_tier_short)
        .unwrap_or("UNR");
    let avg_summary = if snap.enemies.is_empty() {
        format!("TEAM AVG {}", ally_avg)
    } else {
        format!("ALLY AVG {}   vs   ENEMY AVG {}", ally_avg, enemy_avg)
    };
    let avg_rgb = if snap.mmr_loaded {
        (220, 228, 242)
    } else {
        (245, 183, 66)
    };
    let right_txt = if snap.mmr_loaded {
        avg_summary
    } else {
        "SYNCING RANKS...".to_string()
    };
    canvas.draw_text(
        464,
        2,
        w_i32 - 96,
        TAB_HEADER_H,
        fonts.compact_mono,
        &right_txt,
        avg_rgb,
        DT_RIGHT,
    );

    // Keycap badge [HOLD TAB]
    canvas.fill_rect(w_i32 - 86, 8, w_i32 - 14, TAB_HEADER_H - 6, (34, 40, 56), 240);
    canvas.draw_text(
        w_i32 - 86,
        8,
        w_i32 - 14,
        TAB_HEADER_H - 6,
        fonts.col_hdr,
        "HOLD TAB",
        (182, 192, 212),
        DT_CENTER,
    );

    let body_y = TAB_HEADER_H + 6;
    if snap.enemies.is_empty() {
        paint_compact_team_column(
            &mut canvas,
            fonts,
            12,
            w_i32 - 12,
            body_y,
            "MY TEAM",
            (43, 217, 138),
            &snap.allies[..snap.allies.len().min(5)],
            snap.mmr_loaded,
        );
    } else {
        let mid_x = w_i32 / 2;
        paint_compact_team_column(
            &mut canvas,
            fonts,
            12,
            mid_x - 6,
            body_y,
            "MY TEAM",
            (43, 217, 138),
            &snap.allies[..snap.allies.len().min(5)],
            snap.mmr_loaded,
        );

        // Center divider between Allies and Enemies
        canvas.fill_rect(mid_x, body_y, mid_x + 1, h_i32 - 10, (255, 255, 255), 22);

        // In 10+ player Deathmatch, display top 5 enemies by rank to stay compact under the scoreboard.
        let mut enemies_slice: Vec<LiveTrackerPlayer> = snap.enemies.clone();
        if enemies_slice.len() > 5 {
            enemies_slice.sort_by(|a, b| {
                b.current_tier
                    .cmp(&a.current_tier)
                    .then_with(|| b.current_rr.cmp(&a.current_rr))
            });
            enemies_slice.truncate(5);
        }
        paint_compact_team_column(
            &mut canvas,
            fonts,
            mid_x + 7,
            w_i32 - 12,
            body_y,
            "ENEMY TEAM",
            (255, 70, 85),
            &enemies_slice,
            snap.mmr_loaded,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_compact_team_column(
    canvas: &mut Canvas<'_>,
    fonts: &OverlayFonts,
    x_left: i32,
    x_right: i32,
    start_y: i32,
    title: &str,
    accent: (u8, u8, u8),
    players: &[LiveTrackerPlayer],
    mmr_loaded: bool,
) {
    let col_w = x_right - x_left;
    // Top team header line + column labels
    canvas.fill_rect(x_left, start_y, x_right, start_y + 2, accent, 220);
    canvas.fill_rect(x_left, start_y + 2, x_right, start_y + TAB_SUBHDR_H, accent, 22);

    let x_agent = x_left + 8;
    let x_name = x_left + 82;
    let x_rank = x_right - 224;
    let x_peak = x_right - 104;
    let x_wr = x_right - 48;

    let hdr_col = (146, 156, 176);
    canvas.draw_text(
        x_agent,
        start_y + 2,
        x_name - 4,
        start_y + TAB_SUBHDR_H,
        fonts.col_hdr,
        title,
        accent,
        DT_LEFT,
    );
    if col_w >= 420 {
        canvas.draw_text(
            x_name,
            start_y + 2,
            x_rank - 4,
            start_y + TAB_SUBHDR_H,
            fonts.col_hdr,
            "PLAYER",
            hdr_col,
            DT_LEFT,
        );
    }
    canvas.draw_text(
        x_rank,
        start_y + 2,
        x_peak - 4,
        start_y + TAB_SUBHDR_H,
        fonts.col_hdr,
        "RANK · RR",
        hdr_col,
        DT_LEFT,
    );
    canvas.draw_text(
        x_peak,
        start_y + 2,
        x_wr - 4,
        start_y + TAB_SUBHDR_H,
        fonts.col_hdr,
        "PEAK",
        hdr_col,
        DT_LEFT,
    );
    canvas.draw_text(
        x_wr,
        start_y + 2,
        x_right - 6,
        start_y + TAB_SUBHDR_H,
        fonts.col_hdr,
        "WIN%",
        hdr_col,
        DT_RIGHT,
    );

    let mut y = start_y + TAB_SUBHDR_H;
    for (idx, p) in players.iter().enumerate() {
        let row_bg = if p.is_self {
            (46, 54, 78)
        } else if idx % 2 == 0 {
            (22, 26, 38)
        } else {
            (17, 20, 30)
        };
        canvas.fill_rect(
            x_left,
            y,
            x_right,
            y + TAB_ROW_H - 2,
            row_bg,
            if p.is_self { 220 } else { 185 },
        );

        let bar_rgb = if p.is_self { (245, 195, 72) } else { accent };
        canvas.fill_rect(x_left, y + 3, x_left + 3, y + TAB_ROW_H - 5, bar_rgb, 240);

        // Agent
        let agent_rgb = if p.agent_locked {
            (218, 224, 238)
        } else {
            (145, 154, 172)
        };
        canvas.draw_text(
            x_agent,
            y,
            x_name - 4,
            y + TAB_ROW_H - 2,
            fonts.compact_bold,
            &p.agent_name,
            agent_rgb,
            DT_LEFT,
        );

        // Compact Player Name (Name only to keep 2-column layout crisp)
        let short_name = if p.game_name.is_empty() {
            if p.incognito {
                "Streamer".to_string()
            } else {
                "...".to_string()
            }
        } else if p.is_self {
            format!("{} ★", p.game_name)
        } else {
            p.game_name.clone()
        };
        let name_rgb = if p.is_self {
            (255, 226, 130)
        } else {
            (242, 246, 254)
        };
        canvas.draw_text(
            x_name,
            y,
            x_rank - 6,
            y + TAB_ROW_H - 2,
            fonts.compact_bold,
            &short_name,
            name_rgb,
            DT_LEFT,
        );

        // Current Rank + RR
        let tier_rgb = rank_tier_rgb(p.current_tier);
        let rank_rr = if !mmr_loaded && p.current_tier == 0 {
            "...".to_string()
        } else if p.current_tier >= 3 {
            format!("{} · {}", rank_tier_short(p.current_tier), p.current_rr)
        } else {
            "UNR".to_string()
        };
        canvas.fill_circle((x_rank + 5) as f32, (y + (TAB_ROW_H - 2) / 2) as f32, 3.8, tier_rgb);
        canvas.draw_text(
            x_rank + 14,
            y,
            x_peak - 4,
            y + TAB_ROW_H - 2,
            fonts.compact_mono,
            &rank_rr,
            tier_rgb,
            DT_LEFT,
        );

        // Peak Rank
        let peak_rgb = rank_tier_rgb(p.peak_tier);
        let peak_str = if p.peak_tier >= 3 {
            rank_tier_short(p.peak_tier)
        } else {
            "-"
        };
        canvas.draw_text(
            x_peak,
            y,
            x_wr - 4,
            y + TAB_ROW_H - 2,
            fonts.compact_bold,
            peak_str,
            peak_rgb,
            DT_LEFT,
        );

        // Win%
        if let Some(wr) = p.win_rate_pct() {
            let wr_str = format!("{:.0}%", wr);
            let wr_rgb = if wr >= 53.0 {
                (62, 224, 146)
            } else if wr < 46.0 {
                (255, 92, 108)
            } else {
                (212, 218, 230)
            };
            canvas.draw_text(
                x_wr,
                y,
                x_right - 6,
                y + TAB_ROW_H - 2,
                fonts.compact_mono,
                &wr_str,
                wr_rgb,
                DT_RIGHT,
            );
        } else {
            canvas.draw_text(
                x_wr,
                y,
                x_right - 6,
                y + TAB_ROW_H - 2,
                fonts.compact_mono,
                "-",
                (118, 126, 144),
                DT_RIGHT,
            );
        }

        y += TAB_ROW_H;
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
