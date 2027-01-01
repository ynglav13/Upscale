use riot_detector::{
    LiveMatchPhase, LiveRoundOutcome, LiveTrackerPlayer, LiveTrackerSnapshot, RoundEndReason,
    rank_tier_name, rank_tier_rgb, rank_tier_short,
};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateCompatibleDC, CreateDIBSection,
    CreateFontIndirectW, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, HBITMAP, HDC, HFONT, LOGFONTW, OUT_DEFAULT_PRECIS, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GW_HWNDPREV, GetClassNameW,
    GetClientRect, GetForegroundWindow, GetSystemMetrics, GetWindow, GetWindowTextW,
    GetWindowThreadProcessId, HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, PWSTR};

const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_NCHITTEST: u32 = 0x0084;
const HTTRANSPARENT: isize = -1;
const MA_NOACTIVATE: isize = 3;

const BASE_PREGAME_W: f32 = 660.0;
const BASE_FULL_W: f32 = 900.0;
const BASE_TAB_W: f32 = 960.0;
const BASE_TAB_H: f32 = 128.0;
const MAX_ENEMY_ROWS: usize = 8;
const MAX_VISIBLE_OT_ROUNDS: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GameViewport {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl GameViewport {
    fn primary_monitor() -> Self {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
        Self { x: 0, y: 0, w, h }
    }
}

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
    pub hold_tab_enabled: bool,
    pub hotkey_label: String,
}

impl Default for TrackerOverlayState {
    fn default() -> Self {
        Self {
            snapshot: None,
            enabled: true,
            pinned_full: false,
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
    match msg {
        // Double-guarantee click-through and zero focus/mouse stealing on Windows 10/11.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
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

struct ForegroundCache {
    hwnd_raw: isize,
    is_valorant: bool,
    last_checked: Option<Instant>,
    viewport: GameViewport,
}

impl ForegroundCache {
    fn new() -> Self {
        Self {
            hwnd_raw: 0,
            is_valorant: false,
            last_checked: None,
            viewport: GameViewport::primary_monitor(),
        }
    }

    /// Checks whether Valorant is foreground and returns its client viewport, caching the
    /// expensive process-name lookup so holding TAB never spams OpenProcess syscalls.
    fn refresh(&mut self) -> (bool, GameViewport) {
        let hwnd = unsafe { GetForegroundWindow() };
        let raw = hwnd.0 as isize;

        if raw == self.hwnd_raw
            && self
                .last_checked
                .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            return (self.is_valorant, self.viewport);
        }

        let need_proc_check = raw != self.hwnd_raw || self.last_checked.is_none();
        self.hwnd_raw = raw;
        self.last_checked = Some(Instant::now());

        if hwnd.0.is_null() {
            self.is_valorant = false;
            self.viewport = GameViewport::primary_monitor();
            return (false, self.viewport);
        }

        if need_proc_check {
            self.is_valorant = detect_valorant_hwnd(hwnd);
        }

        if self.is_valorant {
            self.viewport = query_client_viewport(hwnd).unwrap_or_else(GameViewport::primary_monitor);
        } else {
            self.viewport = GameViewport::primary_monitor();
        }
        (self.is_valorant, self.viewport)
    }
}

fn query_client_viewport(hwnd: HWND) -> Option<GameViewport> {
    let mut rc = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rc) }.ok()?;
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w < 640 || h < 480 {
        return None;
    }
    let mut origin = POINT { x: 0, y: 0 };
    if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
        return None;
    }
    Some(GameViewport {
        x: origin.x,
        y: origin.y,
        w,
        h,
    })
}

fn detect_valorant_hwnd(hwnd: HWND) -> bool {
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

fn is_tab_key_down_without_alt() -> bool {
    unsafe {
        let tab_down = (GetAsyncKeyState(VK_TAB.0 as i32) as u16 & 0x8000) != 0;
        if !tab_down {
            return false;
        }
        // Ignore Alt+Tab task switching so the tracker never flashes when switching windows.
        let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        !alt_down
    }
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

/// Computes `(width, height, scale, pos_x, pos_y)` for the Hold-TAB Match Round Timeline Bar,
/// adapting smoothly to 4:3, 5:4, 16:10, 16:9, and 21:9+ resolutions from 800x600 to 4K.
fn compute_tab_layout(vp: GameViewport) -> (i32, i32, f32, i32, i32) {
    let aspect = (vp.w as f32) / (vp.h.max(1) as f32);
    let is_narrow = aspect < 1.48; // 4:3 (1.333), 5:4 (1.25)

    let target_w = if is_narrow {
        ((vp.w as f32) * 0.78).round() as i32
    } else {
        let logical_w = vp.w.min(((vp.h as f32) * 1.78).round() as i32);
        ((logical_w as f32) * 0.56).round() as i32
    };

    let bar_w = target_w.clamp(440, 960).min((vp.w - 20).max(320));
    let scale = (bar_w as f32 / BASE_TAB_W).clamp(0.55, 1.15);
    let bar_h = (114.0 * scale).round().clamp(76.0, 126.0) as i32;

    let pos_x = vp.x + ((vp.w - bar_w) / 2).max(4);
    let bottom_hud_margin = ((vp.h as f32) * 0.082).round() as i32;
    let dock_ratio = if is_narrow { 0.71 } else { 0.68 };
    let desired_y = vp.y + ((vp.h as f32) * dock_ratio).round() as i32;
    let max_y = vp.y + vp.h - bar_h - bottom_hud_margin;
    let pos_y = desired_y.min(max_y).max(vp.y + 16);

    (bar_w, bar_h, scale, pos_x, pos_y)
}

fn is_pregame_compact(snap: &LiveTrackerSnapshot) -> bool {
    snap.phase != LiveMatchPhase::InGame && snap.enemies.is_empty()
}

/// Computes `(width, height, scale, pos_x, pos_y)` for the full Alt+T Lobby Rank Overlay
/// (compact TRN-style centered card during Agent Select; full 2-team table in-game).
fn compute_full_layout(snap: &LiveTrackerSnapshot, vp: GameViewport) -> (i32, i32, f32, i32, i32) {
    let ally_rows = snap.allies.len().clamp(1, 5) as f32;
    if is_pregame_compact(snap) {
        let base_h = 38.0 + 24.0 + ally_rows * 40.0 + 4.0;
        let max_w = (vp.w as f32 * 0.44).max(340.0);
        let max_h = (vp.h as f32 * 0.44).max(180.0);
        let scale = (vp.w as f32 / 1920.0)
            .min(max_w / BASE_PREGAME_W)
            .min(max_h / base_h)
            .clamp(0.55, 1.35);
        let w = (BASE_PREGAME_W * scale).round() as i32;
        let h = (base_h * scale).round() as i32;
        // Centered horizontally, resting cleanly right above the "60 / LOCK IN" timer
        let pos_x = vp.x + ((vp.w - w) / 2).max(8);
        let pos_y = vp.y + ((vp.h as f32 * 0.275).round() as i32).max(24);
        return (w, h, scale, pos_x, pos_y);
    }

    let enemy_rows = snap.enemies.len().min(MAX_ENEMY_ROWS) as f32;
    let mut base_h = 54.0 + 10.0 + 28.0 + 22.0 + ally_rows * 32.0 + 10.0;
    if enemy_rows > 0.0 {
        base_h += 8.0 + 28.0 + 22.0 + enemy_rows * 32.0 + 10.0;
    }
    base_h += 30.0;

    let max_w = ((vp.w - 32).max(320) as f32).min(1160.0);
    let max_h = ((vp.h - 48).max(240) as f32).min(820.0);
    let scale = (vp.w as f32 / 1920.0)
        .min(max_w / BASE_FULL_W)
        .min(max_h / base_h)
        .clamp(0.50, 1.15);

    let w = (BASE_FULL_W * scale).round() as i32;
    let h = (base_h * scale).round() as i32;
    let pos_x = vp.x + ((vp.w - w) / 2).max(8);
    let pos_y = vp.y + ((vp.h - h) / 3).max(24);
    (w, h, scale, pos_x, pos_y)
}

#[inline]
fn sc(val: f32, scale: f32) -> i32 {
    (val * scale).round() as i32
}

struct OverlayFonts {
    scale_pct: u32,
    title: HFONT,
    section: HFONT,
    col_hdr: HFONT,
    row_bold: HFONT,
    row_reg: HFONT,
    mono: HFONT,
    compact_bold: HFONT,
    compact_mono: HFONT,
    tiny: HFONT,
}

impl OverlayFonts {
    fn new(scale: f32) -> Self {
        let s = scale.clamp(0.52, 1.50);
        let px = |base: f32| -((base * s).round().max(8.0) as i32);
        Self {
            scale_pct: (s * 100.0).round() as u32,
            title: create_font("Segoe UI Semibold", px(18.0), 700),
            section: create_font("Segoe UI Semibold", px(13.0), 700),
            col_hdr: create_font("Segoe UI Semibold", px(11.0), 600),
            row_bold: create_font("Segoe UI Semibold", px(14.0), 600),
            row_reg: create_font("Segoe UI", px(13.0), 400),
            mono: create_font("Consolas", px(13.0), 600),
            compact_bold: create_font("Segoe UI Semibold", px(13.0), 600),
            compact_mono: create_font("Consolas", px(12.0), 600),
            tiny: create_font("Consolas", px(10.5), 600),
        }
    }

    fn ensure_scale(&mut self, scale: f32) {
        // Quantize to 5% steps so minor resizes never thrash GDI font creation.
        let quantized = ((scale.clamp(0.52, 1.50) * 20.0).round() * 5.0) as u32;
        if self.scale_pct != quantized {
            let old = std::mem::replace(self, Self::new(quantized as f32 / 100.0));
            old.destroy();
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
            let _ = DeleteObject(self.tiny.into());
        }
    }
}

#[derive(PartialEq, Eq)]
struct PaintKey {
    mode: RenderMode,
    match_id: String,
    updated_at_ms: i64,
    mmr_loaded: bool,
    ally_score: u32,
    enemy_score: u32,
    round_count: usize,
    vp_w: i32,
    vp_h: i32,
    hotkey_label: String,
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
            BASE_TAB_W as i32,
            BASE_TAB_H as i32,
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
    let mut fonts = OverlayFonts::new(1.0);
    let mut fg_cache = ForegroundCache::new();

    let mut cur_w = 0i32;
    let mut cur_h = 0i32;
    let mut out_dib: Option<(HBITMAP, *mut u8)> = None;
    let mut text_dib: Option<(HBITMAP, *mut u8)> = None;
    let mut default_out_obj = None;
    let mut default_text_obj = None;
    let mut state = TrackerOverlayState::default();
    let mut is_shown = false;
    let mut cached_paint_key: Option<PaintKey> = None;
    let mut last_shown_mode: Option<RenderMode> = None;
    let mut last_topmost_check = Instant::now();
    let mut last_pos = (0i32, 0i32);

    loop {
        // Low-overhead polling: only check ~60Hz when a match is active with Hold-TAB enabled.
        let poll_timeout = if state.enabled && state.hold_tab_enabled && state.snapshot.is_some() {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(80)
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

        let (is_val_fg, vp) = if state.enabled && state.snapshot.is_some() {
            if (state.hold_tab_enabled && is_tab_key_down_without_alt()) || state.pinned_full {
                fg_cache.refresh()
            } else {
                (false, fg_cache.viewport)
            }
        } else {
            (false, fg_cache.viewport)
        };

        let tab_held = state.enabled
            && state.hold_tab_enabled
            && state.snapshot.is_some()
            && is_tab_key_down_without_alt()
            && is_val_fg;

        let desired_mode = if !state.enabled || state.snapshot.is_none() {
            None
        } else if tab_held {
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
                let (desired_w, desired_h, scale, pos_x, pos_y) = match mode {
                    RenderMode::Full => compute_full_layout(snap, vp),
                    RenderMode::TabDocked => compute_tab_layout(vp),
                };

                let paint_key = PaintKey {
                    mode,
                    match_id: snap.match_id.clone(),
                    updated_at_ms: snap.updated_at_ms,
                    mmr_loaded: snap.mmr_loaded,
                    ally_score: snap.ally_score,
                    enemy_score: snap.enemy_score,
                    round_count: snap.round_history.len(),
                    vp_w: desired_w,
                    vp_h: desired_h,
                    hotkey_label: state.hotkey_label.clone(),
                };
                let needs_repaint = cached_paint_key.as_ref() != Some(&paint_key);

                if needs_repaint {
                    fonts.ensure_scale(scale);
                    if desired_w != cur_w || desired_h != cur_h || out_dib.is_none() {
                        // Deselect previous bitmaps before deleting so GDI never leaks or corrupts DC state.
                        if let Some(old_obj) = default_out_obj {
                            unsafe { SelectObject(mem_dc, old_obj) };
                        }
                        if let Some(old_obj) = default_text_obj {
                            unsafe { SelectObject(text_dc, old_obj) };
                        }
                        if let Some((hbmp, _)) = out_dib.take() {
                            let _ = unsafe { DeleteObject(hbmp.into()) };
                        }
                        if let Some((hbmp, _)) = text_dib.take() {
                            let _ = unsafe { DeleteObject(hbmp.into()) };
                        }
                        out_dib = create_dib(mem_dc, desired_w, desired_h);
                        text_dib = create_dib(text_dc, desired_w, desired_h);
                        if let Some((hbmp, _)) = out_dib {
                            let prev = unsafe { SelectObject(mem_dc, hbmp.into()) };
                            if default_out_obj.is_none() {
                                default_out_obj = Some(prev);
                            }
                        }
                        if let Some((hbmp, _)) = text_dib {
                            let prev = unsafe { SelectObject(text_dc, hbmp.into()) };
                            if default_text_obj.is_none() {
                                default_text_obj = Some(prev);
                            }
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
                                scale,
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
                                scale,
                                snap,
                            ),
                        }
                        cached_paint_key = Some(paint_key);
                    }
                }

                let pos_changed = last_pos != (pos_x, pos_y);
                if needs_repaint || !is_shown || last_shown_mode != Some(mode) || pos_changed {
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
                        if !is_shown {
                            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                hwnd,
                                SW_SHOWNOACTIVATE,
                            );
                        }
                        let swp_flags = if is_shown {
                            SWP_NOACTIVATE
                        } else {
                            SWP_NOACTIVATE | SWP_SHOWWINDOW
                        };
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            pos_x,
                            pos_y,
                            cur_w,
                            cur_h,
                            swp_flags,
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
                    last_topmost_check = Instant::now();
                } else if is_shown && last_topmost_check.elapsed() >= Duration::from_millis(500) {
                    // Only re-assert HWND_TOPMOST when another window is actually above us —
                    // prevents needless DWM compositor churn / micro-stutter in-game.
                    unsafe {
                        let prev = GetWindow(hwnd, GW_HWNDPREV).ok();
                        if prev.is_some_and(|p| !p.0.is_null()) {
                            let _ = SetWindowPos(
                                hwnd,
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                            );
                        }
                    }
                    last_topmost_check = Instant::now();
                }
            }
        }

        pump_messages();
    }

    fonts.destroy();
    if let Some(old_obj) = default_out_obj {
        unsafe { SelectObject(mem_dc, old_obj) };
    }
    if let Some(old_obj) = default_text_obj {
        unsafe { SelectObject(text_dc, old_obj) };
    }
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
        if x0 >= x1 || y0 >= y1 || alpha == 0 {
            return;
        }
        let sa = alpha as u32;
        let inv = 255 - sa;
        let sr = rgb.0 as u32;
        let sg = rgb.1 as u32;
        let sb = rgb.2 as u32;
        for y in y0..y1 {
            let row = y * self.w;
            for x in x0..x1 {
                let idx = (row + x) * 4;
                let dst_b = self.out[idx] as u32;
                let dst_g = self.out[idx + 1] as u32;
                let dst_r = self.out[idx + 2] as u32;
                let dst_a = self.out[idx + 3] as u32;
                self.out[idx] = ((sb * sa + dst_b * inv + 127) / 255).min(255) as u8;
                self.out[idx + 1] = ((sg * sa + dst_g * inv + 127) / 255).min(255) as u8;
                self.out[idx + 2] = ((sr * sa + dst_r * inv + 127) / 255).min(255) as u8;
                self.out[idx + 3] = (sa + (dst_a * inv + 127) / 255).min(255) as u8;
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
    fn draw_round_icon(
        &mut self,
        cx: f32,
        cy: f32,
        icon_scale: f32,
        outcome: &LiveRoundOutcome,
        rgb: (u8, u8, u8),
    ) {
        let s = icon_scale.clamp(0.50, 1.60);
        let lw = (1.4 * s).max(1.0);
        match outcome.reason {
            RoundEndReason::Elimination => {
                self.stroke_circle(cx, cy, 4.8 * s, lw, rgb);
                self.fill_circle(cx, cy, (1.3 * s).max(0.9), rgb);
                self.draw_line(cx, cy - 7.5 * s, cx, cy - 3.6 * s, lw, rgb);
                self.draw_line(cx, cy + 3.6 * s, cx, cy + 7.5 * s, lw, rgb);
                self.draw_line(cx - 7.5 * s, cy, cx - 3.6 * s, cy, lw, rgb);
                self.draw_line(cx + 3.6 * s, cy, cx + 7.5 * s, cy, lw, rgb);
            }
            RoundEndReason::SpikeDetonated => {
                self.fill_circle(cx, cy, (2.3 * s).max(1.2), rgb);
                for i in 0..8 {
                    let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let outer_r = if i % 2 == 0 { 7.4 * s } else { 5.4 * s };
                    let sx = cx + angle.cos() * 2.4 * s;
                    let sy = cy + angle.sin() * 2.4 * s;
                    let ex = cx + angle.cos() * outer_r;
                    let ey = cy + angle.sin() * outer_r;
                    self.draw_line(sx, sy, ex, ey, (1.45 * s).max(1.0), rgb);
                }
            }
            RoundEndReason::SpikeDefused => {
                self.stroke_circle(cx, cy, 6.2 * s, (1.3 * s).max(1.0), rgb);
                self.draw_line(
                    cx - 3.0 * s,
                    cy + 0.3 * s,
                    cx - 0.6 * s,
                    cy + 2.8 * s,
                    (1.65 * s).max(1.1),
                    rgb,
                );
                self.draw_line(
                    cx - 0.6 * s,
                    cy + 2.8 * s,
                    cx + 3.4 * s,
                    cy - 2.4 * s,
                    (1.65 * s).max(1.1),
                    rgb,
                );
            }
            RoundEndReason::TimeExpired => {
                self.stroke_circle(cx, cy, 6.0 * s, lw, rgb);
                self.draw_line(cx, cy, cx, cy - 3.6 * s, lw, rgb);
                self.draw_line(cx, cy, cx + 2.8 * s, cy + 1.6 * s, lw, rgb);
            }
            RoundEndReason::Surrender => {
                self.draw_line(
                    cx - 3.2 * s,
                    cy - 6.0 * s,
                    cx - 3.2 * s,
                    cy + 6.2 * s,
                    (1.5 * s).max(1.0),
                    rgb,
                );
                self.draw_line(
                    cx - 3.0 * s,
                    cy - 5.5 * s,
                    cx + 4.2 * s,
                    cy - 2.8 * s,
                    (1.5 * s).max(1.0),
                    rgb,
                );
                self.draw_line(
                    cx + 4.2 * s,
                    cy - 2.8 * s,
                    cx - 3.0 * s,
                    cy + 0.2 * s,
                    (1.5 * s).max(1.0),
                    rgb,
                );
            }
            RoundEndReason::Unknown => {
                let winner_attacking = if outcome.ally_won {
                    outcome.ally_attacking
                } else {
                    !outcome.ally_attacking
                };
                if winner_attacking {
                    self.draw_line(
                        cx - 4.8 * s,
                        cy + 4.8 * s,
                        cx + 4.6 * s,
                        cy - 4.6 * s,
                        (1.7 * s).max(1.1),
                        rgb,
                    );
                    self.draw_line(
                        cx + 0.8 * s,
                        cy - 4.8 * s,
                        cx + 4.8 * s,
                        cy - 4.8 * s,
                        (1.5 * s).max(1.0),
                        rgb,
                    );
                    self.draw_line(
                        cx + 4.8 * s,
                        cy - 4.8 * s,
                        cx + 4.8 * s,
                        cy - 0.8 * s,
                        (1.5 * s).max(1.0),
                        rgb,
                    );
                    self.draw_line(
                        cx - 4.4 * s,
                        cy + 1.2 * s,
                        cx - 1.2 * s,
                        cy + 4.4 * s,
                        (1.5 * s).max(1.0),
                        rgb,
                    );
                } else {
                    self.draw_line(cx - 4.8 * s, cy - 4.8 * s, cx + 4.8 * s, cy - 4.8 * s, lw, rgb);
                    self.draw_line(cx - 4.8 * s, cy - 4.8 * s, cx - 4.8 * s, cy + 0.6 * s, lw, rgb);
                    self.draw_line(cx + 4.8 * s, cy - 4.8 * s, cx + 4.8 * s, cy + 0.6 * s, lw, rgb);
                    self.draw_line(cx - 4.8 * s, cy + 0.6 * s, cx, cy + 6.0 * s, lw, rgb);
                    self.draw_line(cx + 4.8 * s, cy + 0.6 * s, cx, cy + 6.0 * s, lw, rgb);
                    self.draw_line(cx, cy - 2.6 * s, cx, cy + 3.0 * s, (1.2 * s).max(0.9), rgb);
                }
            }
        }
    }

    /// Draws the half-time / OT side-swap circular arrow icon (↻).
    fn draw_swap_icon(&mut self, cx: f32, cy: f32, icon_scale: f32, rgb: (u8, u8, u8)) {
        let s = icon_scale.clamp(0.50, 1.50);
        let r = 6.0 * s;
        let lw = (1.4 * s).max(1.0);
        let steps = 8;
        for i in 0..steps {
            let a0 = (-155.0 + (135.0 * i as f32 / steps as f32)).to_radians();
            let a1 = (-155.0 + (135.0 * (i + 1) as f32 / steps as f32)).to_radians();
            self.draw_line(
                cx + a0.cos() * r,
                cy + a0.sin() * r,
                cx + a1.cos() * r,
                cy + a1.sin() * r,
                lw,
                rgb,
            );
        }
        let tip1_x = cx + (-20.0f32).to_radians().cos() * r;
        let tip1_y = cy + (-20.0f32).to_radians().sin() * r;
        self.draw_line(tip1_x, tip1_y, tip1_x - 3.2 * s, tip1_y - 0.8 * s, lw, rgb);
        self.draw_line(tip1_x, tip1_y, tip1_x - 0.3 * s, tip1_y - 3.3 * s, lw, rgb);

        for i in 0..steps {
            let a0 = (25.0 + (135.0 * i as f32 / steps as f32)).to_radians();
            let a1 = (25.0 + (135.0 * (i + 1) as f32 / steps as f32)).to_radians();
            self.draw_line(
                cx + a0.cos() * r,
                cy + a0.sin() * r,
                cx + a1.cos() * r,
                cy + a1.sin() * r,
                lw,
                rgb,
            );
        }
        let tip2_x = cx + (160.0f32).to_radians().cos() * r;
        let tip2_y = cy + (160.0f32).to_radians().sin() * r;
        self.draw_line(tip2_x, tip2_y, tip2_x + 3.2 * s, tip2_y + 0.8 * s, lw, rgb);
        self.draw_line(tip2_x, tip2_y, tip2_x + 0.3 * s, tip2_y + 3.3 * s, lw, rgb);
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

        let sr = rgb.0 as u32;
        let sg = rgb.1 as u32;
        let sb = rgb.2 as u32;
        for y in cy0..cy1 {
            let row = y * self.w;
            for x in cx0..cx1 {
                let idx = (row + x) * 4;
                let cov = self.text[idx + 1] as u32;
                if cov == 0 {
                    continue;
                }
                let inv = 255 - cov;
                let dst_b = self.out[idx] as u32;
                let dst_g = self.out[idx + 1] as u32;
                let dst_r = self.out[idx + 2] as u32;
                let dst_a = self.out[idx + 3] as u32;
                self.out[idx] = ((sb * cov + dst_b * inv + 127) / 255).min(255) as u8;
                self.out[idx + 1] = ((sg * cov + dst_g * inv + 127) / 255).min(255) as u8;
                self.out[idx + 2] = ((sr * cov + dst_r * inv + 127) / 255).min(255) as u8;
                self.out[idx + 3] = (cov + (dst_a * inv + 127) / 255).min(255) as u8;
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

/// Fast rounded-card backdrop rasterizer: evaluates exact SDF only inside the 4 corner regions
/// and fills the entire interior with a tight premultiplied pixel write (>20x faster than full SDF).
fn paint_card_backdrop(out_slice: &mut [u8], w: usize, h: usize, radius: f32, max_alpha: f32) {
    if w < 4 || h < 4 || out_slice.len() < w * h * 4 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    let r_ceil = (radius.ceil() as usize + 2).min(w / 2).min(h / 2);
    let premul_bg = max_alpha / 255.0;
    let bg_b = (22.0 * premul_bg) as u8;
    let bg_g = (15.0 * premul_bg) as u8;
    let bg_r = (13.0 * premul_bg) as u8;
    let bg_a = max_alpha.clamp(0.0, 255.0) as u8;
    let bg_px = [bg_b, bg_g, bg_r, bg_a];

    // Subtle 1px light edge pixel for straight borders
    let br_b = ((22.0 + (255.0 - 22.0) * 0.16) * premul_bg) as u8;
    let br_g = ((15.0 + (255.0 - 15.0) * 0.16) * premul_bg) as u8;
    let br_r = ((13.0 + (255.0 - 13.0) * 0.16) * premul_bg) as u8;
    let border_px = [br_b, br_g, br_r, bg_a];

    for y in 0..h {
        let in_y_corner = y < r_ceil || y >= h - r_ceil;
        let is_y_border = y == 0 || y + 1 == h;
        let row_off = y * w * 4;

        if !in_y_corner {
            // Fast path: straight left/right border + flat interior span
            out_slice[row_off..row_off + 4].copy_from_slice(&border_px);
            let mut x = 1;
            while x + 1 < w {
                let idx = row_off + x * 4;
                out_slice[idx..idx + 4].copy_from_slice(&bg_px);
                x += 1;
            }
            if w > 1 {
                let last = row_off + (w - 1) * 4;
                out_slice[last..last + 4].copy_from_slice(&border_px);
            }
            continue;
        }

        for x in 0..w {
            let idx = row_off + x * 4;
            let in_x_corner = x < r_ceil || x >= w - r_ceil;
            if !in_x_corner {
                out_slice[idx..idx + 4].copy_from_slice(if is_y_border {
                    &border_px
                } else {
                    &bg_px
                });
                continue;
            }

            let cov = rounded_rect_alpha(x as f32, y as f32, wf, hf, radius);
            if cov <= 0.001 {
                out_slice[idx..idx + 4].fill(0);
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
                r += (255.0 - r) * (border * 0.16);
                g += (255.0 - g) * (border * 0.16);
                b += (255.0 - b) * (border * 0.18);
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
/// Adapts smoothly to all resolutions and aspect ratios (4:3, 5:4, 16:10, 16:9, 21:9+) and renders
/// full Overtime history (`1..12 [↻] 13..24 [↻] OT R25+`, sliding cleanly for marathon 5OT+ matches).
#[allow(clippy::too_many_arguments)]
fn paint_tab_docked_overlay(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    fonts: &OverlayFonts,
    w_i32: i32,
    h_i32: i32,
    scale: f32,
    snap: &LiveTrackerSnapshot,
) {
    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let len = w * h * 4;
    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts_mut(text_bits, len) };

    paint_card_backdrop(out_slice, w, h, (10.0 * scale).clamp(6.0, 14.0), 238.0);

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

    let hdr_h = sc(30.0, scale).clamp(22, h_i32 / 2);

    // Clean sleek header strip (no clunky side stripe or redundant tutorial badges)
    canvas.fill_rect(2, 2, w_i32 - 2, hdr_h, (18, 22, 31), 232);
    canvas.fill_rect(2, hdr_h, w_i32 - 2, hdr_h + 1, (255, 255, 255), 22);

    let pad_x = sc(12.0, scale).max(8);
    let mut cursor_x = pad_x;

    // Map name (compact, never truncated)
    let map_txt = snap.map_name.to_uppercase();
    let map_w = sc(86.0, scale).max(60);
    canvas.draw_text(
        cursor_x,
        2,
        cursor_x + map_w,
        hdr_h,
        fonts.section,
        &map_txt,
        (244, 246, 252),
        DT_LEFT,
    );
    cursor_x += map_w + sc(4.0, scale);

    let right_limit = w_i32 - pad_x;

    if snap.phase == LiveMatchPhase::InGame {
        // Live Score Pill: [ 9 : 6 ]
        let score_w = sc(68.0, scale).max(48);
        let score_pad_y = sc(4.0, scale).max(3);
        canvas.fill_rect(
            cursor_x,
            score_pad_y,
            cursor_x + score_w,
            hdr_h - score_pad_y,
            (27, 32, 46),
            245,
        );
        let half_s = score_w / 2;
        let colon_w = sc(10.0, scale).max(7);
        canvas.draw_text(
            cursor_x + 2,
            score_pad_y,
            cursor_x + half_s - colon_w / 2,
            hdr_h - score_pad_y,
            fonts.row_bold,
            &snap.ally_score.to_string(),
            TEAL,
            DT_RIGHT,
        );
        canvas.draw_text(
            cursor_x + half_s - colon_w / 2,
            score_pad_y,
            cursor_x + half_s + colon_w / 2,
            hdr_h - score_pad_y,
            fonts.compact_bold,
            ":",
            (150, 160, 182),
            DT_CENTER,
        );
        canvas.draw_text(
            cursor_x + half_s + colon_w / 2,
            score_pad_y,
            cursor_x + score_w - 2,
            hdr_h - score_pad_y,
            fonts.row_bold,
            &snap.enemy_score.to_string(),
            CRIMSON,
            DT_LEFT,
        );
        cursor_x += score_w + sc(8.0, scale);

        // Current Round label
        let cur_round = snap.current_round();
        let rd_label = if cur_round > 24 {
            format!("OT R{}", cur_round)
        } else {
            format!("R{}", cur_round)
        };
        let rd_w = if cur_round > 24 {
            sc(54.0, scale).max(40)
        } else {
            sc(34.0, scale).max(26)
        };
        if cursor_x + rd_w <= right_limit {
            canvas.draw_text(
                cursor_x,
                2,
                cursor_x + rd_w,
                hdr_h,
                fonts.compact_mono,
                &rd_label,
                if cur_round > 24 { GOLD } else { (226, 232, 245) },
                DT_LEFT,
            );
            cursor_x += rd_w + sc(4.0, scale);
        }

        // ATK / DEF side pill
        if let Some(is_atk) = snap.is_ally_attacking_round(cur_round) {
            let side_w = sc(36.0, scale).max(28);
            if cursor_x + side_w <= right_limit {
                let (side_txt, side_rgb) = if is_atk {
                    ("ATK", CRIMSON)
                } else {
                    ("DEF", TEAL)
                };
                canvas.fill_rect(
                    cursor_x,
                    sc(5.0, scale).max(3),
                    cursor_x + side_w,
                    hdr_h - sc(5.0, scale).max(3),
                    side_rgb,
                    40,
                );
                canvas.draw_text(
                    cursor_x,
                    sc(5.0, scale).max(3),
                    cursor_x + side_w,
                    hdr_h - sc(5.0, scale).max(3),
                    fonts.col_hdr,
                    side_txt,
                    side_rgb,
                    DT_CENTER,
                );
                cursor_x += side_w + sc(8.0, scale);
            }
        }

        // Compact Half Scores (+ OT) with full room so it never truncates
        let (h1_a, h1_e) = snap.first_half_score();
        let (h2_a, h2_e) = snap.second_half_score();
        let (ot_a, ot_e) = snap.overtime_score();
        let half_txt = if cur_round > 24 || ot_a > 0 || ot_e > 0 {
            format!("1H {}-{} · 2H {}-{} · OT {}-{}", h1_a, h1_e, h2_a, h2_e, ot_a, ot_e)
        } else if cur_round > 12 {
            format!("1H {}-{} · 2H {}-{}", h1_a, h1_e, h2_a, h2_e)
        } else {
            format!("1H {}-{}", h1_a, h1_e)
        };
        let remain = right_limit - cursor_x;
        let streak_w = sc(64.0, scale).max(46);
        let half_max_w = if remain > sc(120.0, scale) + streak_w {
            remain - streak_w - sc(6.0, scale)
        } else {
            remain
        };
        if half_max_w >= sc(56.0, scale) {
            canvas.draw_text(
                cursor_x,
                2,
                cursor_x + half_max_w,
                hdr_h,
                fonts.compact_mono,
                &half_txt,
                (178, 188, 208),
                DT_LEFT,
            );
            cursor_x += half_max_w + sc(6.0, scale);
        }

        // Streak pill (or lobby average rank if no streak)
        if right_limit - cursor_x >= streak_w {
            let pill_l = right_limit - streak_w;
            if let Some((win_streak, count)) = snap.current_streak()
                && count >= 2
            {
                let (st_txt, st_rgb) = if win_streak {
                    (format!("{}W STREAK", count), TEAL)
                } else {
                    (format!("{}L STREAK", count), CRIMSON)
                };
                canvas.fill_rect(
                    pill_l,
                    sc(8.0, scale).max(4),
                    right_limit,
                    hdr_h - sc(6.0, scale).max(4),
                    st_rgb,
                    34,
                );
                canvas.draw_text(
                    pill_l,
                    sc(8.0, scale).max(4),
                    right_limit,
                    hdr_h - sc(6.0, scale).max(4),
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
                    pill_l,
                    2,
                    right_limit,
                    hdr_h,
                    fonts.compact_mono,
                    &avg_txt,
                    if snap.mmr_loaded {
                        (172, 182, 204)
                    } else {
                        GOLD
                    },
                    DT_RIGHT,
                );
            }
        }
    } else {
        let pill_w = sc(104.0, scale).max(76);
        canvas.fill_rect(
            cursor_x,
            sc(8.0, scale).max(4),
            (cursor_x + pill_w).min(right_limit),
            hdr_h - sc(6.0, scale).max(4),
            GOLD,
            42,
        );
        canvas.draw_text(
            cursor_x,
            sc(8.0, scale).max(4),
            (cursor_x + pill_w).min(right_limit),
            hdr_h - sc(6.0, scale).max(4),
            fonts.col_hdr,
            "AGENT SELECT",
            GOLD,
            DT_CENTER,
        );
    }

    // ── Round Timeline Body ─────────────────────────────────────────────────
    if snap.phase == LiveMatchPhase::Pregame {
        let body_mid = hdr_h + (h_i32 - hdr_h) / 2;
        canvas.fill_circle(sc(28.0, scale) as f32, body_mid as f32, 3.5 * scale, GOLD);
        canvas.draw_text(
            sc(42.0, scale),
            hdr_h + 4,
            w_i32 - sc(16.0, scale),
            h_i32 - 6,
            fonts.compact_bold,
            "Match round timeline starts automatically on Round 1  —  Press Alt+T for full lobby ranks",
            (188, 198, 218),
            DT_LEFT,
        );
        return;
    }

    let body_top = hdr_h + sc(4.0, scale).max(2);
    let rd_row_h = sc(20.0, scale).max(14);
    let rd_row_top = h_i32 - rd_row_h - sc(2.0, scale).max(1);
    let bar_h = sc(3.0, scale).max(2);
    let bar_y = rd_row_top - bar_h - sc(4.0, scale).max(2);
    let icon_area_h = (bar_y - body_top).max(18);
    let icon_cy = body_top as f32 + icon_area_h as f32 * 0.52;

    // Build dynamic timeline slots:
    //   Regulation: R1..12 | HALF (⇄) | R13..24 | OT placeholder
    //   Overtime:   R1..12 | HALF (⇄) | R13..24 | OT (⇄ / +N) | R25..max_round (last 8 visible)
    #[derive(Clone, Copy)]
    enum SlotKind {
        Round(u32),
        HalfDivider,
        OtDivider { skipped: u32 },
        OtPlaceholder,
    }

    let current_round = snap.current_round();
    let max_round = snap.max_display_round();
    let mut slots: Vec<SlotKind> = Vec::with_capacity(34);
    for r in 1..=12 {
        slots.push(SlotKind::Round(r));
    }
    slots.push(SlotKind::HalfDivider);
    for r in 13..=24 {
        slots.push(SlotKind::Round(r));
    }

    if max_round >= 25 {
        let total_ot = max_round - 24;
        let visible_ot = total_ot.min(MAX_VISIBLE_OT_ROUNDS);
        let skipped = total_ot.saturating_sub(visible_ot);
        let start_ot = max_round - visible_ot + 1;
        slots.push(SlotKind::OtDivider { skipped });
        for r in start_ot..=max_round {
            slots.push(SlotKind::Round(r));
        }
    } else {
        slots.push(SlotKind::OtPlaceholder);
    }

    let timeline_x0 = sc(14.0, scale).max(8);
    let timeline_x1 = w_i32 - sc(14.0, scale).max(8);
    let avail_timeline_w = (timeline_x1 - timeline_x0).max(100) as f32;
    let slot_count = slots.len() as f32;
    let slot_w = avail_timeline_w / slot_count;
    let icon_scale = (slot_w / 30.0).clamp(0.50, 1.35);

    let num_font = if slot_w < 24.0 {
        fonts.tiny
    } else {
        fonts.compact_mono
    };

    for (idx, kind) in slots.iter().copied().enumerate() {
        let sx0 = (timeline_x0 as f32 + idx as f32 * slot_w).round() as i32;
        let sx1 = (timeline_x0 as f32 + (idx + 1) as f32 * slot_w).round() as i32;
        let cx = (sx0 + sx1) as f32 * 0.5;
        let pad_slot = if slot_w >= 26.0 { 3 } else { 2 };

        match kind {
            SlotKind::HalfDivider => {
                canvas.draw_swap_icon(cx, bar_y as f32, icon_scale * 0.95, (182, 194, 218));
            }
            SlotKind::OtDivider { skipped } => {
                canvas.draw_swap_icon(cx, bar_y as f32, icon_scale * 0.95, GOLD);
                let ot_lbl = if skipped > 0 {
                    format!("+{}", skipped)
                } else {
                    "OT".to_string()
                };
                canvas.draw_text(
                    sx0 - 1,
                    rd_row_top,
                    sx1 + 1,
                    h_i32 - 2,
                    fonts.tiny,
                    &ot_lbl,
                    GOLD,
                    DT_CENTER,
                );
            }
            SlotKind::OtPlaceholder => {
                canvas.fill_rect(
                    sx0 + pad_slot,
                    bar_y,
                    sx1 - pad_slot,
                    bar_y + bar_h,
                    (78, 86, 104),
                    110,
                );
                canvas.draw_text(
                    sx0,
                    rd_row_top,
                    sx1,
                    h_i32 - 2,
                    fonts.tiny,
                    "OT",
                    (96, 106, 128),
                    DT_CENTER,
                );
            }
            SlotKind::Round(round_num) => {
                let outcome = snap.round_history.iter().find(|r| r.round_num == round_num);
                let is_current = round_num == current_round;

                if let Some(o) = outcome {
                    let col = if o.ally_won { TEAL } else { CRIMSON };
                    // Layered vertical glow beam rising from baseline (Valorant Tracker HUD style)
                    let bands = 5;
                    let beam_h = (bar_y - body_top).max(10);
                    for b in 0..bands {
                        let y0 = body_top + (beam_h * b) / bands;
                        let y1 = body_top + (beam_h * (b + 1)) / bands;
                        let alpha = if o.ally_won {
                            (6 + b * 9) as u8
                        } else {
                            (4 + b * 7) as u8
                        };
                        canvas.fill_rect(sx0 + pad_slot, y0, sx1 - pad_slot, y1, col, alpha);
                    }
                    // Crisp horizontal win/loss baseline bar above round number
                    canvas.fill_rect(
                        sx0 + pad_slot,
                        bar_y,
                        sx1 - pad_slot,
                        bar_y + bar_h,
                        col,
                        235,
                    );
                    // Crisp round outcome icon centered in the column
                    let icon_col = if o.ally_won { (236, 246, 242) } else { CRIMSON };
                    canvas.draw_round_icon(cx, icon_cy, icon_scale, o, icon_col);
                } else if is_current {
                    canvas.fill_rect(
                        sx0 + pad_slot,
                        body_top + 2,
                        sx1 - pad_slot,
                        bar_y,
                        GOLD,
                        18,
                    );
                    canvas.fill_rect(
                        sx0 + pad_slot,
                        bar_y,
                        sx1 - pad_slot,
                        bar_y + bar_h,
                        GOLD,
                        220,
                    );
                    canvas.fill_circle(cx, icon_cy, (3.2 * icon_scale).max(2.0), GOLD);
                } else {
                    // Unplayed round dashed baseline segment
                    canvas.fill_rect(
                        sx0 + pad_slot,
                        bar_y,
                        sx1 - pad_slot,
                        bar_y + bar_h,
                        (74, 82, 98),
                        115,
                    );
                }

                let lbl = round_num.to_string();
                if is_current {
                    canvas.draw_text(
                        sx0,
                        rd_row_top,
                        sx1,
                        h_i32 - 2,
                        num_font,
                        &lbl,
                        (255, 224, 128),
                        DT_CENTER,
                    );
                } else {
                    let num_col = if round_num >= 25 && outcome.is_some() {
                        (245, 210, 120)
                    } else if outcome.is_some() {
                        (214, 222, 236)
                    } else {
                        (104, 114, 134)
                    };
                    canvas.draw_text(
                        sx0,
                        rd_row_top,
                        sx1,
                        h_i32 - 2,
                        num_font,
                        &lbl,
                        num_col,
                        DT_CENTER,
                    );
                }
            }
        }
    }
}

/// Compact TRN-style Agent Select overlay centered cleanly above the 60s LOCK IN timer.
#[allow(clippy::too_many_arguments)]
fn paint_pregame_trn_overlay(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    fonts: &OverlayFonts,
    w_i32: i32,
    h_i32: i32,
    scale: f32,
    snap: &LiveTrackerSnapshot,
    hotkey_label: &str,
) {
    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let len = w * h * 4;
    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts_mut(text_bits, len) };

    paint_card_backdrop(out_slice, w, h, (6.0 * scale).clamp(4.0, 10.0), 232.0);

    let mut canvas = Canvas {
        out: out_slice,
        text: text_slice,
        text_dc,
        w,
        h,
    };

    let header_h = sc(38.0, scale);
    let col_hdr_h = sc(24.0, scale);
    let row_h = sc(40.0, scale);

    // Slim dark obsidian header bar
    canvas.fill_rect(1, 1, w_i32 - 1, header_h, (14, 17, 24), 248);
    canvas.fill_rect(1, header_h, w_i32 - 1, header_h + 1, (255, 255, 255), 20);

    // Left: Crimson [U] brand icon + UPSCALE TRACKER
    let badge_s = sc(18.0, scale).max(14);
    let badge_x = sc(12.0, scale);
    let badge_y = (header_h - badge_s) / 2;
    canvas.fill_rect(badge_x, badge_y, badge_x + badge_s, badge_y + badge_s, (229, 72, 77), 248);
    canvas.draw_text(
        badge_x,
        badge_y,
        badge_x + badge_s,
        badge_y + badge_s,
        fonts.tiny,
        "U",
        (255, 255, 255),
        DT_CENTER,
    );
    canvas.draw_text(
        badge_x + badge_s + sc(8.0, scale),
        0,
        sc(216.0, scale),
        header_h,
        fonts.compact_bold,
        "UPSCALE TRACKER",
        (238, 242, 250),
        DT_LEFT,
    );

    // Center-right: compact emerald mode/map/avg pill (no giant banner)
    let avg_part = snap
        .team_avg_tier(true)
        .map(|t| format!("  ·  AVG {}", rank_tier_short(t)))
        .unwrap_or_default();
    let pill_text = if snap.mmr_loaded {
        format!("{} · {}{}", snap.queue_mode, snap.map_name.to_uppercase(), avg_part)
    } else {
        "Syncing lobby ranks…".to_string()
    };
    let (pill_rgb, pill_fg) = if snap.mmr_loaded {
        ((43, 217, 138), (218, 250, 234))
    } else {
        ((245, 183, 66), (255, 234, 178))
    };
    let pill_x0 = sc(218.0, scale);
    let pill_x1 = sc(564.0, scale);
    let pill_y0 = sc(8.0, scale);
    let pill_y1 = header_h - sc(8.0, scale);
    canvas.fill_rect(pill_x0, pill_y0, pill_x1, pill_y1, pill_rgb, 34);
    canvas.fill_rect(pill_x0, pill_y0, pill_x0 + sc(3.0, scale).max(2), pill_y1, pill_rgb, 230);
    canvas.draw_text(
        pill_x0 + sc(8.0, scale),
        pill_y0,
        pill_x1 - sc(6.0, scale),
        pill_y1,
        fonts.tiny,
        &pill_text,
        pill_fg,
        DT_LEFT,
    );

    // Far right: compact hotkey hint
    canvas.draw_text(
        sc(570.0, scale),
        0,
        w_i32 - sc(12.0, scale),
        header_h,
        fonts.tiny,
        &hotkey_label.to_uppercase(),
        (138, 148, 168),
        DT_RIGHT,
    );

    // Column header bar
    let hdr_y0 = header_h + 1;
    let hdr_y1 = hdr_y0 + col_hdr_h;
    canvas.fill_rect(1, hdr_y0, w_i32 - 1, hdr_y1, (22, 27, 36), 240);
    canvas.fill_rect(1, hdr_y1, w_i32 - 1, hdr_y1 + 1, (255, 255, 255), 16);

    let x_agent0 = sc(14.0, scale);
    let x_agent1 = sc(248.0, scale);
    let x_rank0 = sc(252.0, scale);
    let x_rank1 = sc(390.0, scale);
    let x_rr0 = sc(394.0, scale);
    let x_rr_mid = sc(446.0, scale);
    let x_rr1 = sc(486.0, scale);
    let x_wr0 = sc(490.0, scale);
    let x_wr1 = sc(576.0, scale);
    let x_peak0 = sc(580.0, scale);
    let x_peak1 = w_i32 - sc(14.0, scale);

    let hdr_col = (134, 144, 164);
    canvas.draw_text(x_agent0, hdr_y0, x_agent1, hdr_y1, fonts.col_hdr, "Agent", hdr_col, DT_LEFT);
    canvas.draw_text(x_rank0, hdr_y0, x_rank1, hdr_y1, fonts.col_hdr, "Rank", hdr_col, DT_LEFT);
    canvas.draw_text(x_rr0, hdr_y0, x_rr1, hdr_y1, fonts.col_hdr, "RR / Last", hdr_col, DT_LEFT);
    canvas.draw_text(x_wr0, hdr_y0, x_wr1, hdr_y1, fonts.col_hdr, "Win %", hdr_col, DT_RIGHT);
    canvas.draw_text(x_peak0, hdr_y0, x_peak1, hdr_y1, fonts.col_hdr, "Peak", hdr_col, DT_RIGHT);

    let mut y = hdr_y1 + 1;
    let players = &snap.allies[..snap.allies.len().min(5)];
    for (idx, p) in players.iter().enumerate() {
        let row_y1 = y + row_h;
        let row_bg = if p.is_self {
            (36, 44, 62)
        } else if idx % 2 == 0 {
            (18, 22, 30)
        } else {
            (15, 19, 26)
        };
        canvas.fill_rect(1, y, w_i32 - 1, row_y1, row_bg, if p.is_self { 215 } else { 192 });
        if p.is_self {
            canvas.fill_rect(1, y + 2, sc(3.0, scale).max(2), row_y1 - 2, (245, 195, 72), 240);
        }
        if idx > 0 {
            canvas.fill_rect(sc(10.0, scale), y, w_i32 - sc(10.0, scale), y + 1, (255, 255, 255), 14);
        }

        // Agent square icon box ([?] when selecting, 2-letter monogram when picked)
        let box_s = sc(24.0, scale).max(16);
        let box_x = x_agent0;
        let box_y = y + (row_h - box_s) / 2;
        let is_selecting = p.agent_name.is_empty() || p.agent_name.starts_with("Selecting");
        if is_selecting {
            // Subtle slate square with crisp border + "?" (TRN style)
            canvas.fill_rect(box_x, box_y, box_x + box_s, box_y + box_s, (92, 104, 126), 190);
            canvas.fill_rect(
                box_x + 1,
                box_y + 1,
                box_x + box_s - 1,
                box_y + box_s - 1,
                (26, 32, 44),
                245,
            );
            canvas.draw_text(
                box_x,
                box_y,
                box_x + box_s,
                box_y + box_s,
                fonts.compact_bold,
                "?",
                (176, 186, 204),
                DT_CENTER,
            );
        } else {
            let border_col = if p.agent_locked {
                (62, 224, 146)
            } else {
                (245, 195, 72)
            };
            canvas.fill_rect(box_x, box_y, box_x + box_s, box_y + box_s, border_col, 220);
            canvas.fill_rect(
                box_x + 1,
                box_y + 1,
                box_x + box_s - 1,
                box_y + box_s - 1,
                (28, 38, 52),
                245,
            );
            let mono: String = p
                .agent_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(2)
                .collect::<String>()
                .to_ascii_uppercase();
            canvas.draw_text(
                box_x,
                box_y,
                box_x + box_s,
                box_y + box_s,
                fonts.tiny,
                &mono,
                (240, 245, 255),
                DT_CENTER,
            );
        }

        // Player name (+ small agent sub-label if picked)
        let name_x0 = box_x + box_s + sc(9.0, scale);
        let mut display_name = p.riot_id();
        if p.incognito && !p.is_self {
            display_name.push_str(" [S]");
        }
        let name_rgb = if p.is_self {
            (255, 224, 128)
        } else if p.incognito {
            (180, 188, 204)
        } else {
            (238, 242, 250)
        };
        if is_selecting {
            canvas.draw_text(
                name_x0,
                y,
                x_agent1,
                row_y1,
                fonts.compact_bold,
                &display_name,
                name_rgb,
                DT_LEFT,
            );
        } else {
            canvas.draw_text(
                name_x0,
                y + sc(4.0, scale),
                x_agent1,
                y + sc(22.0, scale),
                fonts.compact_bold,
                &display_name,
                name_rgb,
                DT_LEFT,
            );
            let sub_col = if p.agent_locked {
                (118, 212, 174)
            } else {
                (160, 170, 188)
            };
            canvas.draw_text(
                name_x0,
                y + sc(21.0, scale),
                x_agent1,
                row_y1 - sc(3.0, scale),
                fonts.tiny,
                &p.agent_name,
                sub_col,
                DT_LEFT,
            );
        }

        // Rank circular badge + rank name
        let tier_rgb = rank_tier_rgb(p.current_tier);
        let r_cx = (x_rank0 + sc(10.0, scale)) as f32;
        let r_cy = (y + row_h / 2) as f32;
        let r_rad = (9.5 * scale).max(6.0);
        canvas.fill_circle(r_cx, r_cy, r_rad, (26, 31, 43));
        canvas.stroke_circle(
            r_cx,
            r_cy,
            r_rad,
            (1.6 * scale).max(1.0),
            if p.current_tier >= 3 { tier_rgb } else { (96, 106, 126) },
        );
        let badge_code = if p.current_tier >= 3 {
            short_rank_badge(p.current_tier)
        } else {
            "?"
        };
        canvas.draw_text(
            (r_cx - r_rad).round() as i32,
            (r_cy - r_rad).round() as i32,
            (r_cx + r_rad).round() as i32,
            (r_cy + r_rad).round() as i32,
            fonts.tiny,
            badge_code,
            if p.current_tier >= 3 { tier_rgb } else { (160, 170, 190) },
            DT_CENTER,
        );

        let rank_str = if !snap.mmr_loaded && p.current_tier == 0 {
            "…".to_string()
        } else if p.leaderboard_rank > 0 {
            format!("{} #{}", rank_tier_name(p.current_tier), p.leaderboard_rank)
        } else {
            rank_tier_name(p.current_tier).to_string()
        };
        canvas.draw_text(
            x_rank0 + sc(26.0, scale),
            y,
            x_rank1,
            row_y1,
            fonts.compact_bold,
            &rank_str,
            tier_rgb,
            DT_LEFT,
        );

        // RR / Last delta
        if p.current_tier >= 3 {
            let rr_str = format!("{} RR", p.current_rr);
            canvas.draw_text(
                x_rr0,
                y,
                x_rr_mid,
                row_y1,
                fonts.compact_mono,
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
                    x_rr_mid,
                    y,
                    x_rr1,
                    row_y1,
                    fonts.compact_mono,
                    &d_str,
                    d_rgb,
                    DT_LEFT,
                );
            }
        } else {
            canvas.draw_text(
                x_rr0,
                y,
                x_rr1,
                row_y1,
                fonts.compact_mono,
                "—",
                (118, 126, 144),
                DT_LEFT,
            );
        }

        // Win %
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
                x_wr0,
                y,
                x_wr1,
                row_y1,
                fonts.compact_mono,
                &wr_str,
                wr_rgb,
                DT_RIGHT,
            );
        } else {
            canvas.draw_text(
                x_wr0,
                y,
                x_wr1,
                row_y1,
                fonts.compact_mono,
                "—",
                (118, 126, 144),
                DT_RIGHT,
            );
        }

        // Peak rank
        let peak_rgb = rank_tier_rgb(p.peak_tier);
        let peak_str = if p.peak_tier >= 3 {
            rank_tier_short(p.peak_tier).to_string()
        } else if !snap.mmr_loaded {
            "…".to_string()
        } else {
            "—".to_string()
        };
        canvas.draw_text(
            x_peak0,
            y,
            x_peak1,
            row_y1,
            fonts.compact_bold,
            &peak_str,
            peak_rgb,
            DT_RIGHT,
        );

        y = row_y1;
    }
}

fn short_rank_badge(tier: u32) -> &'static str {
    match tier {
        3 => "I1",
        4 => "I2",
        5 => "I3",
        6 => "B1",
        7 => "B2",
        8 => "B3",
        9 => "S1",
        10 => "S2",
        11 => "S3",
        12 => "G1",
        13 => "G2",
        14 => "G3",
        15 => "P1",
        16 => "P2",
        17 => "P3",
        18 => "D1",
        19 => "D2",
        20 => "D3",
        21 => "A1",
        22 => "A2",
        23 => "A3",
        24 => "IM1",
        25 => "IM2",
        26 => "IM3",
        27 => "RAD",
        _ => "?",
    }
}

/// Full detailed Tracker.gg overlay toggled via Alt+T (or auto-shown during Agent Select).
/// Scales uniformly from a 900px reference coordinate space to fit every resolution & aspect (4:3..4K).
#[allow(clippy::too_many_arguments)]
fn paint_full_overlay(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    fonts: &OverlayFonts,
    w_i32: i32,
    h_i32: i32,
    scale: f32,
    snap: &LiveTrackerSnapshot,
    hotkey_label: &str,
) {
    if is_pregame_compact(snap) {
        paint_pregame_trn_overlay(
            out_bits,
            text_bits,
            text_dc,
            fonts,
            w_i32,
            h_i32,
            scale,
            snap,
            hotkey_label,
        );
        return;
    }

    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let len = w * h * 4;
    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts_mut(text_bits, len) };

    paint_card_backdrop(out_slice, w, h, (14.0 * scale).clamp(8.0, 18.0), 238.0);

    let mut canvas = Canvas {
        out: out_slice,
        text: text_slice,
        text_dc,
        w,
        h,
    };

    let header_h = sc(54.0, scale);
    let footer_h = sc(30.0, scale);

    // Sleek dark obsidian header bar (Valorant Tracker HUD style)
    canvas.fill_rect(2, 2, w_i32 - 2, header_h, (15, 18, 26), 242);
    canvas.fill_rect(2, header_h, w_i32 - 2, header_h + 1, (255, 255, 255), 22);

    // Left: Crimson brand square badge + UPSCALE TRACKER
    let badge_s = sc(24.0, scale).max(16);
    let badge_x = sc(16.0, scale);
    let badge_y = (header_h - badge_s) / 2;
    canvas.fill_rect(badge_x, badge_y, badge_x + badge_s, badge_y + badge_s, (229, 72, 77), 245);
    canvas.draw_text(
        badge_x,
        badge_y,
        badge_x + badge_s,
        badge_y + badge_s,
        fonts.col_hdr,
        "U",
        (255, 255, 255),
        DT_CENTER,
    );
    canvas.draw_text(
        badge_x + badge_s + sc(10.0, scale),
        sc(12.0, scale),
        sc(270.0, scale),
        sc(42.0, scale),
        fonts.section,
        "UPSCALE TRACKER",
        (240, 243, 250),
        DT_LEFT,
    );

    // Center: Mode & Map status pill
    let mode_title = if snap.phase == LiveMatchPhase::InGame {
        format!(
            "{}  ·  {}  ({} : {})",
            snap.queue_mode,
            snap.map_name.to_uppercase(),
            snap.ally_score,
            snap.enemy_score
        )
    } else {
        format!("{}  ·  {}", snap.queue_mode, snap.map_name.to_uppercase())
    };
    let (pill_rgb, pill_fg) = if snap.mmr_loaded {
        ((43, 217, 138), (225, 250, 238))
    } else {
        ((245, 183, 66), (255, 234, 178))
    };
    let pill_x0 = sc(290.0, scale);
    let pill_x1 = sc(680.0, scale);
    canvas.fill_rect(pill_x0, sc(13.0, scale), pill_x1, sc(41.0, scale), pill_rgb, 34);
    canvas.draw_text(
        pill_x0,
        sc(13.0, scale),
        pill_x1,
        sc(41.0, scale),
        fonts.section,
        if snap.mmr_loaded { &mode_title } else { "SYNCING LOBBY RANKS..." },
        pill_fg,
        DT_CENTER,
    );

    // Right side hotkey toggle hint
    let key_hint = format!("SHOW / HIDE  {}", hotkey_label.to_uppercase());
    canvas.draw_text(
        sc(690.0, scale),
        sc(12.0, scale),
        w_i32 - sc(18.0, scale),
        sc(42.0, scale),
        fonts.col_hdr,
        &key_hint,
        (164, 174, 194),
        DT_RIGHT,
    );

    // Draw Ally team section
    let mut y = header_h + sc(10.0, scale);
    let ally_avg = snap
        .team_avg_tier(true)
        .map(|t| format!("AVG {}", rank_tier_short(t)))
        .unwrap_or_else(|| "UNRANKED".to_string());
    let ally_banner = format!("MY TEAM ({})  ·  {}", snap.allies.len(), ally_avg);
    y = paint_team_section(
        &mut canvas,
        fonts,
        w_i32,
        scale,
        y,
        &ally_banner,
        (43, 217, 138),
        &snap.allies[..snap.allies.len().min(5)],
        snap.mmr_loaded,
    );

    // Draw Enemy team section if present
    if !snap.enemies.is_empty() {
        y += sc(8.0, scale);
        let enemy_avg = snap
            .team_avg_tier(false)
            .map(|t| format!("AVG {}", rank_tier_short(t)))
            .unwrap_or_else(|| "UNRANKED".to_string());
        let enemy_banner = format!("ENEMY TEAM ({})  ·  {}", snap.enemies.len(), enemy_avg);
        let _ = paint_team_section(
            &mut canvas,
            fonts,
            w_i32,
            scale,
            y,
            &enemy_banner,
            (255, 70, 85),
            &snap.enemies[..snap.enemies.len().min(MAX_ENEMY_ROWS)],
            snap.mmr_loaded,
        );
    }

    // Footer bar
    let footer_y = h_i32 - footer_h;
    canvas.fill_rect(2, footer_y, w_i32 - 2, footer_y + 1, (255, 255, 255), 18);
    let hint = format!(
        "Hold TAB in-game for Round Timeline   ·   Press {} to toggle full lobby ranks",
        hotkey_label
    );
    canvas.draw_text(
        sc(18.0, scale),
        footer_y + 2,
        w_i32 - sc(18.0, scale),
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
    scale: f32,
    start_y: i32,
    banner_title: &str,
    accent: (u8, u8, u8),
    players: &[LiveTrackerPlayer],
    mmr_loaded: bool,
) -> i32 {
    let section_h = sc(28.0, scale);
    let col_hdr_h = sc(22.0, scale);
    let row_h = sc(32.0, scale);
    let pad = sc(14.0, scale);
    let mut y = start_y;

    // Section banner
    canvas.fill_rect(pad, y, w - pad, y + section_h, accent, 32);
    canvas.fill_rect(pad, y, pad + sc(4.0, scale).max(2), y + section_h, accent, 235);
    canvas.draw_text(
        sc(28.0, scale),
        y,
        w - sc(24.0, scale),
        y + section_h,
        fonts.section,
        banner_title,
        accent,
        DT_LEFT,
    );
    y += section_h;

    // Column headers
    let hdr_col = (128, 136, 154);
    let x_agent0 = sc(26.0, scale);
    let x_agent1 = sc(128.0, scale);
    let x_name0 = sc(132.0, scale);
    let x_name1 = sc(368.0, scale);
    let x_lvl0 = sc(372.0, scale);
    let x_lvl1 = sc(434.0, scale);
    let x_rank0 = sc(442.0, scale);
    let x_rank1 = sc(606.0, scale);
    let x_rr0 = sc(612.0, scale);
    let x_rr_mid = sc(664.0, scale);
    let x_rr1 = sc(708.0, scale);
    let x_peak0 = sc(712.0, scale);
    let x_peak1 = sc(804.0, scale);
    let x_wr0 = sc(808.0, scale);
    let x_wr1 = w - sc(20.0, scale);

    canvas.draw_text(x_agent0, y, x_agent1, y + col_hdr_h, fonts.col_hdr, "AGENT", hdr_col, DT_LEFT);
    canvas.draw_text(x_name0, y, x_name1, y + col_hdr_h, fonts.col_hdr, "PLAYER", hdr_col, DT_LEFT);
    canvas.draw_text(x_lvl0, y, x_lvl1, y + col_hdr_h, fonts.col_hdr, "LEVEL", hdr_col, DT_CENTER);
    canvas.draw_text(x_rank0, y, x_rank1, y + col_hdr_h, fonts.col_hdr, "CURRENT RANK", hdr_col, DT_LEFT);
    canvas.draw_text(x_rr0, y, x_rr1, y + col_hdr_h, fonts.col_hdr, "RR / LAST", hdr_col, DT_LEFT);
    canvas.draw_text(x_peak0, y, x_peak1, y + col_hdr_h, fonts.col_hdr, "PEAK", hdr_col, DT_LEFT);
    canvas.draw_text(x_wr0, y, x_wr1, y + col_hdr_h, fonts.col_hdr, "ACT WIN%", hdr_col, DT_RIGHT);
    y += col_hdr_h;

    for (idx, p) in players.iter().enumerate() {
        let row_bg = if p.is_self {
            (46, 52, 74)
        } else if idx % 2 == 0 {
            (22, 25, 36)
        } else {
            (17, 20, 29)
        };
        canvas.fill_rect(
            pad,
            y,
            w - pad,
            y + row_h - 2,
            row_bg,
            if p.is_self { 210 } else { 180 },
        );

        let bar_rgb = if p.is_self { (245, 195, 72) } else { accent };
        canvas.fill_rect(pad, y + 3, pad + sc(3.0, scale).max(2), y + row_h - 5, bar_rgb, 240);

        let agent_rgb = if p.agent_locked {
            (224, 228, 240)
        } else {
            (150, 158, 176)
        };
        canvas.draw_text(
            x_agent0,
            y,
            x_agent1,
            y + row_h - 2,
            fonts.row_bold,
            &p.agent_name,
            agent_rgb,
            DT_LEFT,
        );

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
            x_name0,
            y,
            x_name1,
            y + row_h - 2,
            fonts.row_bold,
            &display_name,
            name_rgb,
            DT_LEFT,
        );

        let lvl_str = if p.account_level > 0 {
            format!("Lv.{}", p.account_level)
        } else {
            "-".to_string()
        };
        canvas.draw_text(
            x_lvl0,
            y,
            x_lvl1,
            y + row_h - 2,
            fonts.mono,
            &lvl_str,
            (156, 164, 182),
            DT_CENTER,
        );

        let tier_rgb = rank_tier_rgb(p.current_tier);
        let rank_str = if !mmr_loaded && p.current_tier == 0 {
            "...".to_string()
        } else if p.leaderboard_rank > 0 {
            format!("{} #{}", rank_tier_name(p.current_tier), p.leaderboard_rank)
        } else {
            rank_tier_name(p.current_tier).to_string()
        };
        canvas.fill_circle(
            sc(450.0, scale) as f32,
            (y + (row_h - 2) / 2) as f32,
            (4.5 * scale).max(2.5),
            tier_rgb,
        );
        canvas.draw_text(
            sc(462.0, scale),
            y,
            x_rank1,
            y + row_h - 2,
            fonts.row_bold,
            &rank_str,
            tier_rgb,
            DT_LEFT,
        );

        if p.current_tier >= 3 {
            let rr_str = format!("{} RR", p.current_rr);
            canvas.draw_text(
                x_rr0,
                y,
                x_rr_mid,
                y + row_h - 2,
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
                    x_rr_mid,
                    y,
                    x_rr1,
                    y + row_h - 2,
                    fonts.mono,
                    &d_str,
                    d_rgb,
                    DT_LEFT,
                );
            }
        } else {
            canvas.draw_text(
                x_rr0,
                y,
                x_rr1,
                y + row_h - 2,
                fonts.mono,
                "-",
                (118, 126, 144),
                DT_LEFT,
            );
        }

        let peak_rgb = rank_tier_rgb(p.peak_tier);
        let peak_str = if p.peak_tier >= 3 {
            rank_tier_short(p.peak_tier).to_string()
        } else if !mmr_loaded {
            "...".to_string()
        } else {
            "-".to_string()
        };
        canvas.draw_text(
            x_peak0,
            y,
            x_peak1,
            y + row_h - 2,
            fonts.row_bold,
            &peak_str,
            peak_rgb,
            DT_LEFT,
        );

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
                x_wr0,
                y,
                x_wr1,
                y + row_h - 2,
                fonts.mono,
                &wr_str,
                wr_rgb,
                DT_RIGHT,
            );
        } else {
            canvas.draw_text(
                x_wr0,
                y,
                x_wr1,
                y + row_h - 2,
                fonts.row_reg,
                "-",
                (118, 126, 144),
                DT_RIGHT,
            );
        }

        y += row_h;
    }

    y + sc(10.0, scale)
}
