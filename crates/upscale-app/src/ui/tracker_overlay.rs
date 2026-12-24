use riot_detector::{
    LiveMatchPhase, LiveTrackerPlayer, LiveTrackerSnapshot, rank_tier_name, rank_tier_rgb,
    rank_tier_short,
};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, HBITMAP,
    HDC, HFONT, LOGFONTW, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics,
    HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, ULW_ALPHA,
    UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const OVERLAY_W: i32 = 900;
const HEADER_H: i32 = 54;
const SECTION_HEADER_H: i32 = 28;
const COL_HEADER_H: i32 = 22;
const ROW_H: i32 = 32;
const FOOTER_H: i32 = 30;
const MAX_ENEMY_ROWS: usize = 8;

enum OverlayCommand {
    Update {
        snapshot: Option<LiveTrackerSnapshot>,
        visible: bool,
        hotkey_label: String,
    },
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

    pub fn update(
        &self,
        snapshot: Option<LiveTrackerSnapshot>,
        visible: bool,
        hotkey_label: impl Into<String>,
    ) {
        let _ = self.tx.send(OverlayCommand::Update {
            snapshot,
            visible,
            hotkey_label: hotkey_label.into(),
        });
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

fn compute_overlay_height(snap: &LiveTrackerSnapshot) -> i32 {
    let ally_rows = snap.allies.len().clamp(1, 5) as i32;
    let enemy_rows = snap.enemies.len().min(MAX_ENEMY_ROWS) as i32;
    let mut h = HEADER_H + 10 + SECTION_HEADER_H + COL_HEADER_H + ally_rows * ROW_H + 10;
    if enemy_rows > 0 {
        h += 8 + SECTION_HEADER_H + COL_HEADER_H + enemy_rows * ROW_H + 10;
    }
    h + FOOTER_H
}

struct OverlayFonts {
    title: HFONT,
    section: HFONT,
    col_hdr: HFONT,
    row_bold: HFONT,
    row_reg: HFONT,
    mono: HFONT,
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
            OVERLAY_W,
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
    let mut is_shown = false;

    loop {
        match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(OverlayCommand::Shutdown) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
            Ok(OverlayCommand::Update {
                mut snapshot,
                mut visible,
                mut hotkey_label,
            }) => {
                // Drain queued updates to always paint only the freshest snapshot.
                let mut shutdown = false;
                while let Ok(next) = rx.try_recv() {
                    match next {
                        OverlayCommand::Update {
                            snapshot: s,
                            visible: v,
                            hotkey_label: hk,
                        } => {
                            snapshot = s;
                            visible = v;
                            hotkey_label = hk;
                        }
                        OverlayCommand::Shutdown => {
                            shutdown = true;
                            break;
                        }
                    }
                }
                if shutdown {
                    break;
                }

                if !visible || snapshot.is_none() {
                    if is_shown {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                hwnd, SW_HIDE,
                            );
                        }
                        is_shown = false;
                    }
                    continue;
                }

                let snap = snapshot.unwrap();
                let desired_h = compute_overlay_height(&snap);
                if desired_h != cur_h || cur_w != OVERLAY_W || out_dib.is_none() {
                    if let Some((hbmp, _)) = out_dib.take() {
                        let _ = unsafe { DeleteObject(hbmp.into()) };
                    }
                    if let Some((hbmp, _)) = text_dib.take() {
                        let _ = unsafe { DeleteObject(hbmp.into()) };
                    }
                    out_dib = create_dib(mem_dc, OVERLAY_W, desired_h);
                    text_dib = create_dib(text_dc, OVERLAY_W, desired_h);
                    if let Some((hbmp, _)) = out_dib {
                        unsafe { SelectObject(mem_dc, hbmp.into()) };
                    }
                    if let Some((hbmp, _)) = text_dib {
                        unsafe { SelectObject(text_dc, hbmp.into()) };
                    }
                    cur_w = OVERLAY_W;
                    cur_h = desired_h;
                }

                if let (Some((_, out_bits)), Some((_, text_bits))) = (out_dib, text_dib) {
                    paint_tracker_overlay(
                        out_bits,
                        text_bits,
                        text_dc,
                        &fonts,
                        cur_w,
                        cur_h,
                        &snap,
                        &hotkey_label,
                    );

                    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1280);
                    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(720);
                    let pos_x = ((screen_w - cur_w) / 2).max(16);
                    let pos_y = ((screen_h - cur_h) / 3).max(48);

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
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            pos_x,
                            pos_y,
                            cur_w,
                            cur_h,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                            hwnd,
                            SW_SHOWNOACTIVATE,
                        );
                    }
                    is_shown = true;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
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

        // Clear only the bounding rectangle in the scratch text DIB.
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

#[allow(clippy::too_many_arguments)]
fn paint_tracker_overlay(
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

    // Paint translucent rounded obsidian card backdrop with subtle hairline border.
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let cov = rounded_rect_alpha(x as f32, y as f32, wf, hf, 14.0);
            if cov <= 0.001 {
                out_slice[idx] = 0;
                out_slice[idx + 1] = 0;
                out_slice[idx + 2] = 0;
                out_slice[idx + 3] = 0;
                continue;
            }
            let inner = rounded_rect_alpha(x as f32 - 1.0, y as f32 - 1.0, wf - 2.0, hf - 2.0, 13.0);
            let border = (cov - inner).clamp(0.0, 1.0);
            let mut r = 13.0f32;
            let mut g = 15.0f32;
            let mut b = 22.0f32;
            if border > 0.05 {
                r = r + (255.0 - r) * (border * 0.14);
                g = g + (255.0 - g) * (border * 0.14);
                b = b + (255.0 - b) * (border * 0.16);
            }
            let alpha = (cov * 238.0).clamp(0.0, 255.0);
            let premul = alpha / 255.0;
            out_slice[idx] = (b * premul) as u8;
            out_slice[idx + 1] = (g * premul) as u8;
            out_slice[idx + 2] = (r * premul) as u8;
            out_slice[idx + 3] = alpha as u8;
        }
    }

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
        "Press {} to toggle overlay   ·   Open Upscale Tracker tab to inspect full Tracker.gg profiles",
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
        canvas.fill_rect(14, y, w - 14, y + ROW_H - 2, row_bg, if p.is_self { 210 } else { 180 });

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
