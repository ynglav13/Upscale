use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, ClientToScreen, CreateCompatibleDC, CreateDIBSection,
    CreateFontIndirectW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, HBITMAP, HDC,
    HFONT, LOGFONTW, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetForegroundWindow, GetSystemMetrics, HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const TOAST_MAX_W: i32 = 420;
const TOAST_MIN_W: i32 = 240;
const TOAST_H: i32 = 56;
const HUD_W: i32 = 138;
const HUD_H: i32 = 28;

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(psz_sound: *const u8, hmod: *mut core::ffi::c_void, fdw_sound: u32) -> i32;
}

const SND_ASYNC: u32 = 0x0001;
const SND_NODEFAULT: u32 = 0x0002;
const SND_MEMORY: u32 = 0x0004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    RecordingStarted,
    RecordingSaved,
    Bookmark,
    Warning,
}

enum ToastCommand {
    Show {
        kind: ToastKind,
        title: String,
        subtitle: String,
        play_sound: bool,
    },
    Shutdown,
}

enum HudCommand {
    Update(Option<(bool, String)>),
    Shutdown,
}

pub struct ToastOverlay {
    tx: Sender<ToastCommand>,
    hud_tx: Sender<HudCommand>,
    handle: Option<JoinHandle<()>>,
    hud_handle: Option<JoinHandle<()>>,
}

impl ToastOverlay {
    pub fn spawn() -> Self {
        let (tx, rx) = channel();
        let (hud_tx, hud_rx) = channel();
        let handle = std::thread::Builder::new()
            .name("upscale-hud-toast".to_string())
            .spawn(move || toast_thread(rx))
            .ok();
        let hud_handle = std::thread::Builder::new()
            .name("upscale-mini-hud".to_string())
            .spawn(move || hud_thread(hud_rx))
            .ok();
        Self {
            tx,
            hud_tx,
            handle,
            hud_handle,
        }
    }

    pub fn show(&self, kind: ToastKind, title: impl Into<String>, subtitle: impl Into<String>) {
        self.show_with_sound(kind, title, subtitle, true);
    }

    pub fn show_with_sound(
        &self,
        kind: ToastKind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        play_sound: bool,
    ) {
        let _ = self.tx.send(ToastCommand::Show {
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            play_sound,
        });
    }

    pub fn set_recording_hud(&self, state: Option<(bool, String)>) {
        let _ = self.hud_tx.send(HudCommand::Update(state));
    }

    pub fn shutdown(mut self) {
        let _ = self.tx.send(ToastCommand::Shutdown);
        let _ = self.hud_tx.send(HudCommand::Shutdown);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.hud_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for ToastOverlay {
    fn drop(&mut self) {
        let _ = self.tx.send(ToastCommand::Shutdown);
        let _ = self.hud_tx.send(HudCommand::Shutdown);
    }
}

const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_NCHITTEST: u32 = 0x0084;
const HTTRANSPARENT: isize = -1;
const MA_NOACTIVATE: isize = 3;

unsafe extern "system" fn toast_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns `(left, top, width, height)` of the active fullscreen/borderless window,
/// falling back to the primary monitor when no large window is focused.
fn active_viewport_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut rc = RECT::default();
            if GetClientRect(fg, &mut rc).is_ok() {
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w >= 640 && h >= 480 {
                    let mut origin = POINT { x: 0, y: 0 };
                    if ClientToScreen(fg, &mut origin).as_bool() {
                        return (origin.x, origin.y, w, h);
                    }
                }
            }
        }
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        (0, 0, sw, sh)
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
    let hbmp = unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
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

fn pump_messages() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn kind_color(kind: ToastKind) -> (u8, u8, u8) {
    match kind {
        ToastKind::RecordingStarted => (255, 70, 85),
        ToastKind::RecordingSaved => (46, 222, 142),
        ToastKind::Bookmark | ToastKind::Warning => (245, 187, 68),
    }
}

#[inline]
fn pill_coverage(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let dx = (px + 0.5 - cx).abs() - (cx - r);
    let dy = (py + 0.5 - cy).abs() - (cy - r);
    let dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

fn paint_toast_bitmap(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    title_font: HFONT,
    sub_font: HFONT,
    kind: ToastKind,
    title: &str,
    subtitle: &str,
) -> i32 {
    let stride = TOAST_MAX_W as usize;
    let h = TOAST_H as usize;
    let len = stride * h * 4;
    let (ar, ag, ab) = kind_color(kind);
    let has_sub = !subtitle.trim().is_empty();

    let actual_w = unsafe {
        std::ptr::write_bytes(text_bits, 0, len);
        std::ptr::write_bytes(out_bits, 0, len);
        let _ = SetBkMode(text_dc, TRANSPARENT);
        let _ = SetTextColor(text_dc, COLORREF(0x00FF_FFFF));

        let mut title_u16: Vec<u16> = title.encode_utf16().collect();
        let mut sub_u16: Vec<u16> = subtitle.encode_utf16().collect();
        let old_f = SelectObject(text_dc, title_font.into());

        let mut title_m = RECT {
            left: 0,
            top: 0,
            right: TOAST_MAX_W - 64,
            bottom: 24,
        };
        if !title_u16.is_empty() {
            let _ = DrawTextW(
                text_dc,
                &mut title_u16,
                &mut title_m,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
            );
        }
        let mut max_text_w = (title_m.right - title_m.left).max(0);

        if has_sub {
            SelectObject(text_dc, sub_font.into());
            let mut sub_m = RECT {
                left: 0,
                top: 0,
                right: TOAST_MAX_W - 64,
                bottom: 20,
            };
            let _ = DrawTextW(
                text_dc,
                &mut sub_u16,
                &mut sub_m,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
            );
            max_text_w = max_text_w.max((sub_m.right - sub_m.left).max(0));
        }

        let card_w = (max_text_w + 64).clamp(TOAST_MIN_W, TOAST_MAX_W);

        SelectObject(text_dc, title_font.into());
        let mut title_rc = if has_sub {
            RECT {
                left: 48,
                top: 9,
                right: card_w - 14,
                bottom: 29,
            }
        } else {
            RECT {
                left: 48,
                top: 0,
                right: card_w - 14,
                bottom: TOAST_H,
            }
        };
        if !title_u16.is_empty() {
            let _ = DrawTextW(
                text_dc,
                &mut title_u16,
                &mut title_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }

        if has_sub {
            SelectObject(text_dc, sub_font.into());
            let mut sub_rc = RECT {
                left: 48,
                top: 29,
                right: card_w - 14,
                bottom: 47,
            };
            let _ = DrawTextW(
                text_dc,
                &mut sub_u16,
                &mut sub_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        SelectObject(text_dc, old_f);
        card_w
    };

    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts(text_bits, len) };

    let w = actual_w as usize;
    let wf = actual_w as f32;
    let hf = TOAST_H as f32;
    let radius = 10.0f32;
    let icon_cx = 28.0f32;
    let icon_cy = hf * 0.5;

    for y in 0..h {
        let yf = y as f32 + 0.5;
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let idx = (y * stride + x) * 4;

            let cov = pill_coverage(x as f32, y as f32, wf, hf, radius);
            if cov <= 0.001 {
                continue;
            }

            let mut r = 17.0f32;
            let mut g = 19.0f32;
            let mut b = 25.0f32;
            let card_alpha = (cov * 244.0).clamp(0.0, 255.0);

            let inner = pill_coverage(x as f32, y as f32, wf - 2.0, hf - 2.0, radius - 1.0);
            let border = (cov - inner).clamp(0.0, 1.0);
            if border > 0.02 {
                let mix = border * 0.14;
                r += (255.0 - r) * mix;
                g += (255.0 - g) * mix;
                b += (255.0 - b) * mix;
            }

            // Classic left vertical accent bar
            if (8.0..=10.6).contains(&xf) && (12.0..=44.0).contains(&yf) {
                let bar_a = ((xf - 8.0).min(10.6 - xf).clamp(0.0, 1.0) * 1.6).clamp(0.0, 1.0);
                r += (ar as f32 - r) * bar_a;
                g += (ag as f32 - g) * bar_a;
                b += (ab as f32 - b) * bar_a;
            }

            // Classic circular icon disc with subtle colored rim
            let dx = xf - icon_cx;
            let dy = yf - icon_cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 11.0 {
                let disc_a = (11.0 - dist).clamp(0.0, 1.0);
                r += (27.0 - r) * disc_a;
                g += (31.0 - g) * disc_a;
                b += (43.0 - b) * disc_a;
                if dist >= 9.8 {
                    r += (ar as f32 - r) * 0.34;
                    g += (ag as f32 - g) * 0.34;
                    b += (ab as f32 - b) * 0.34;
                }
            }

            match kind {
                ToastKind::Bookmark => {
                    let manh = dx.abs() + dy.abs();
                    let a = (4.8 - manh).clamp(0.0, 1.0);
                    if a > 0.0 {
                        r += (ar as f32 - r) * a;
                        g += (ag as f32 - g) * a;
                        b += (ab as f32 - b) * a;
                    }
                }
                ToastKind::RecordingSaved => {
                    let c1 = ((dx + 1.8) + (dy - 1.8)).abs();
                    let c2 = ((dx - 1.2) - (dy + 1.2)).abs();
                    let left = dx >= -4.2 && dx <= -0.3 && dy >= -1.2 && dy <= 3.0 && c1 <= 2.1;
                    let right = dx >= -1.0 && dx <= 4.6 && dy >= -3.8 && dy <= 3.0 && c2 <= 2.1;
                    if left || right {
                        r = ar as f32;
                        g = ag as f32;
                        b = ab as f32;
                    }
                }
                ToastKind::RecordingStarted | ToastKind::Warning => {
                    let a = (4.2 - dist).clamp(0.0, 1.0);
                    if a > 0.0 {
                        r += (ar as f32 - r) * a;
                        g += (ag as f32 - g) * a;
                        b += (ab as f32 - b) * a;
                    }
                }
            }

            let mask = text_slice[idx]
                .max(text_slice[idx + 1])
                .max(text_slice[idx + 2]) as f32
                / 255.0;
            if mask > 0.0 {
                let (tr, tg, tb) = if !has_sub || y < 29 {
                    (245.0f32, 247.0f32, 250.0f32)
                } else {
                    (158.0f32, 167.0f32, 184.0f32)
                };
                r += (tr - r) * mask;
                g += (tg - g) * mask;
                b += (tb - b) * mask;
            }

            let a_norm = card_alpha / 255.0;
            out_slice[idx] = (b * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 1] = (g * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 2] = (r * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 3] = card_alpha as u8;
        }
    }

    actual_w
}

fn build_toast_wav(kind: ToastKind) -> Vec<u8> {
    let sample_rate = 22050u32;
    let notes: &[(f32, f32)] = match kind {
        ToastKind::RecordingStarted => &[(523.25, 0.07), (659.25, 0.09)],
        ToastKind::RecordingSaved => &[(587.33, 0.06), (880.0, 0.10)],
        ToastKind::Bookmark => &[(783.99, 0.08)],
        ToastKind::Warning => &[(392.0, 0.07), (329.63, 0.09)],
    };

    let mut samples: Vec<i16> = Vec::new();
    for &(freq, dur_s) in notes {
        let count = ((sample_rate as f32) * dur_s) as usize;
        for i in 0..count {
            let t = (i as f32) / (sample_rate as f32);
            let progress = (i as f32) / (count.max(1) as f32);
            let attack = (progress / 0.12).min(1.0);
            let decay = ((1.0 - progress) / 0.88).clamp(0.0, 1.0).powf(1.4);
            let env = attack * decay;
            let wave = (2.0 * std::f32::consts::PI * freq * t).sin()
                + 0.2 * (2.0 * std::f32::consts::PI * (freq * 2.0) * t).sin();
            let s = (wave * env * 3600.0).clamp(-32000.0, 32000.0) as i16;
            samples.push(s);
        }
    }

    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn push_layered(
    hwnd: HWND,
    mem_dc: HDC,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    alpha: u8,
    raise_topmost: bool,
) {
    let pt_dst = POINT { x, y };
    let sz = SIZE { cx: w, cy: h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        if raise_topmost {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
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
}

fn toast_thread(rx: std::sync::mpsc::Receiver<ToastCommand>) {
    let Ok(hmod) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let class_name = to_wide("UpscaleHudToastClass");
    let title_w = to_wide("Upscale Toast");

    let wc = WNDCLASSW {
        lpfnWndProc: Some(toast_wnd_proc),
        hInstance: hmod.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let ex_style =
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            0,
            0,
            TOAST_MAX_W,
            TOAST_H,
            None,
            None,
            Some(hmod.into()),
            None,
        )
    }) else {
        return;
    };

    let mem_dc = unsafe { CreateCompatibleDC(None) };
    let text_dc = unsafe { CreateCompatibleDC(None) };
    let Some((out_bmp, out_bits)) = create_dib(mem_dc, TOAST_MAX_W, TOAST_H) else {
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = DeleteDC(text_dc);
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let Some((text_bmp, text_bits)) = create_dib(text_dc, TOAST_MAX_W, TOAST_H) else {
        unsafe {
            let _ = DeleteObject(out_bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = DeleteDC(text_dc);
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let old_out = unsafe { SelectObject(mem_dc, out_bmp.into()) };
    let old_text = unsafe { SelectObject(text_dc, text_bmp.into()) };
    let title_font = create_font("Segoe UI Semibold", -14, 600);
    let sub_font = create_font("Segoe UI", -12, 400);

    let mut active_wav: Vec<u8>;

    'outer: loop {
        let first = match rx.recv() {
            Ok(cmd) => cmd,
            Err(_) => break,
        };

        let mut current = match first {
            ToastCommand::Show {
                kind,
                title,
                subtitle,
                play_sound,
            } => (kind, title, subtitle, play_sound),
            ToastCommand::Shutdown => break,
        };

        'show_loop: loop {
            if current.3 {
                active_wav = build_toast_wav(current.0);
                unsafe {
                    let _ = PlaySoundW(
                        active_wav.as_ptr(),
                        std::ptr::null_mut(),
                        SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
                    );
                }
            }
            let toast_w = paint_toast_bitmap(
                out_bits,
                text_bits,
                text_dc,
                title_font,
                sub_font,
                current.0,
                &current.1,
                &current.2,
            );

            // Dock top-right of active viewport, sliding in cleanly from the right
            let (vp_x, vp_y, vp_w, _) = active_viewport_rect();
            let base_x = vp_x + (vp_w - toast_w - 18).max(12);
            let y = vp_y + 18;
            let started = Instant::now();
            let mut first_frame = true;
            let mut last_pushed: Option<(i32, u8)> = None;

            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }

            loop {
                pump_messages();
                while let Ok(next) = rx.try_recv() {
                    match next {
                        ToastCommand::Show {
                            kind,
                            title,
                            subtitle,
                            play_sound,
                        } => {
                            current = (kind, title, subtitle, play_sound);
                            continue 'show_loop;
                        }
                        ToastCommand::Shutdown => break 'outer,
                    }
                }

                let ms = started.elapsed().as_millis() as f32;
                if ms >= 2850.0 {
                    break;
                }

                let (x, alpha) = if ms < 130.0 {
                    let t = ms / 130.0;
                    let ease = 1.0 - (1.0 - t).powi(3);
                    (base_x + ((1.0 - ease) * 14.0) as i32, (ease * 255.0) as u8)
                } else if ms < 2580.0 {
                    (base_x, 255)
                } else {
                    let t = ((ms - 2580.0) / 270.0).clamp(0.0, 1.0);
                    (base_x, ((1.0 - t) * 255.0) as u8)
                };

                if last_pushed != Some((x, alpha)) {
                    push_layered(hwnd, mem_dc, x, y, toast_w, TOAST_H, alpha, first_frame);
                    last_pushed = Some((x, alpha));
                    first_frame = false;
                }
                std::thread::sleep(Duration::from_millis(if ms < 130.0 || ms >= 2580.0 {
                    16
                } else {
                    60
                }));
            }

            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_HIDE);
            }
            break;
        }
    }

    unsafe {
        SelectObject(mem_dc, old_out);
        SelectObject(text_dc, old_text);
        let _ = DeleteObject(title_font.into());
        let _ = DeleteObject(sub_font.into());
        let _ = DeleteObject(out_bmp.into());
        let _ = DeleteObject(text_bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = DeleteDC(text_dc);
        let _ = DestroyWindow(hwnd);
    }
}

fn hud_thread(rx: std::sync::mpsc::Receiver<HudCommand>) {
    let class_name = to_wide("UpscaleMiniRecHud");
    let title_w = to_wide("Upscale REC HUD");
    let Ok(hmod) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(toast_wnd_proc),
        hInstance: hmod.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let ex_style =
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            14,
            14,
            HUD_W,
            HUD_H,
            None,
            None,
            Some(hmod.into()),
            None,
        )
    }) else {
        return;
    };

    let mem_dc = unsafe { CreateCompatibleDC(None) };
    let text_dc = unsafe { CreateCompatibleDC(None) };
    let Some((out_bmp, out_bits)) = create_dib(mem_dc, HUD_W, HUD_H) else {
        unsafe {
            let _ = DeleteDC(mem_dc);
            let _ = DeleteDC(text_dc);
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let Some((text_bmp, text_bits)) = create_dib(text_dc, HUD_W, HUD_H) else {
        unsafe {
            let _ = DeleteObject(out_bmp.into());
            let _ = DeleteDC(mem_dc);
            let _ = DeleteDC(text_dc);
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let old_out = unsafe { SelectObject(mem_dc, out_bmp.into()) };
    let old_text = unsafe { SelectObject(text_dc, text_bmp.into()) };
    let hud_font = create_font("Cascadia Mono", -13, 600);
    let mut visible = false;

    loop {
        // Sleep completely when hidden (0% CPU); poll messages only while visible
        let recv_res = if visible {
            rx.recv_timeout(Duration::from_millis(120))
        } else {
            rx.recv()
                .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
        };

        match recv_res {
            Ok(HudCommand::Shutdown) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
            Ok(HudCommand::Update(mut state)) => {
                while let Ok(newer) = rx.try_recv() {
                    match newer {
                        HudCommand::Shutdown => {
                            state = None;
                            break;
                        }
                        HudCommand::Update(s) => state = s,
                    }
                }
                if let Some((pulse_on, elapsed_str)) = state {
                    paint_hud_bitmap(out_bits, text_bits, text_dc, hud_font, pulse_on, &elapsed_str);
                    let just_shown = !visible;
                    if just_shown {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                hwnd,
                                SW_SHOWNOACTIVATE,
                            );
                        }
                        visible = true;
                    }
                    let (vp_x, vp_y, _, _) = active_viewport_rect();
                    push_layered(
                        hwnd,
                        mem_dc,
                        vp_x + 14,
                        vp_y + 14,
                        HUD_W,
                        HUD_H,
                        232,
                        just_shown,
                    );
                } else if visible {
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, SW_HIDE);
                    }
                    visible = false;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        pump_messages();
    }

    unsafe {
        SelectObject(mem_dc, old_out);
        SelectObject(text_dc, old_text);
        let _ = DeleteObject(hud_font.into());
        let _ = DeleteObject(out_bmp.into());
        let _ = DeleteObject(text_bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = DeleteDC(text_dc);
        let _ = DestroyWindow(hwnd);
    }
}

fn paint_hud_bitmap(
    out_bits: *mut u8,
    text_bits: *mut u8,
    text_dc: HDC,
    font: HFONT,
    pulse_on: bool,
    elapsed_str: &str,
) {
    let w = HUD_W as usize;
    let h = HUD_H as usize;
    let len = w * h * 4;

    unsafe {
        std::ptr::write_bytes(text_bits, 0, len);
        let _ = SetBkMode(text_dc, TRANSPARENT);
        let _ = SetTextColor(text_dc, COLORREF(0x00FF_FFFF));
        let mut label_u16: Vec<u16> = elapsed_str.encode_utf16().collect();
        let mut rc = RECT {
            left: 26,
            top: 0,
            right: HUD_W - 10,
            bottom: HUD_H,
        };
        let old_f = SelectObject(text_dc, font.into());
        let _ = DrawTextW(
            text_dc,
            &mut label_u16,
            &mut rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SelectObject(text_dc, old_f);
    }

    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts(text_bits, len) };
    let wf = HUD_W as f32;
    let hf = HUD_H as f32;
    let radius = hf * 0.5;
    let (dot_r, dot_g, dot_b) = if pulse_on {
        (255.0f32, 70.0f32, 85.0f32)
    } else {
        (175.0f32, 48.0f32, 60.0f32)
    };

    for y in 0..h {
        let yf = y as f32 + 0.5;
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let idx = (y * w + x) * 4;
            let cov = pill_coverage(x as f32, y as f32, wf, hf, radius);
            if cov <= 0.001 {
                out_slice[idx] = 0;
                out_slice[idx + 1] = 0;
                out_slice[idx + 2] = 0;
                out_slice[idx + 3] = 0;
                continue;
            }
            let mut r = 14.0f32;
            let mut g = 16.0f32;
            let mut b = 22.0f32;

            let inner = pill_coverage(x as f32, y as f32, wf - 2.0, hf - 2.0, radius - 1.0);
            let border = (cov - inner).clamp(0.0, 1.0);
            if border > 0.02 {
                let mix = border * 0.16;
                r += (255.0 - r) * mix;
                g += (255.0 - g) * mix;
                b += (255.0 - b) * mix;
            }

            let d_dot = ((xf - 15.0).powi(2) + (yf - radius).powi(2)).sqrt();
            if d_dot <= 4.2 {
                let da = (4.2 - d_dot).clamp(0.0, 1.0);
                r += (dot_r - r) * da;
                g += (dot_g - g) * da;
                b += (dot_b - b) * da;
            }

            let txt_lum = (text_slice[idx] as f32)
                .max(text_slice[idx + 1] as f32)
                .max(text_slice[idx + 2] as f32)
                / 255.0;
            if txt_lum > 0.01 {
                r += (242.0 - r) * txt_lum;
                g += (245.0 - g) * txt_lum;
                b += (250.0 - b) * txt_lum;
            }

            let card_alpha = (cov * 228.0).clamp(0.0, 255.0);
            let a_norm = card_alpha / 255.0;
            out_slice[idx] = (b * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 1] = (g * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 2] = (r * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 3] = card_alpha as u8;
        }
    }
}
