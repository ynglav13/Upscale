use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontIndirectW,
    DEFAULT_CHARSET, DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, HBITMAP, HDC, HFONT, LOGFONTW, OUT_DEFAULT_PRECIS, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics,
    HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SM_CXSCREEN, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

const TOAST_W: i32 = 360;
const TOAST_H: i32 = 72;
const HUD_W: i32 = 178;
const HUD_H: i32 = 30;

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
        ToastKind::RecordingSaved => (43, 217, 138),
        ToastKind::Bookmark | ToastKind::Warning => (245, 183, 66),
    }
}

#[inline]
fn rounded_rect_coverage(px: f32, py: f32, w: f32, h: f32, r: f32) -> f32 {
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
) {
    let w = TOAST_W as usize;
    let h = TOAST_H as usize;
    let len = w * h * 4;
    let (ar, ag, ab) = kind_color(kind);

    unsafe {
        std::ptr::write_bytes(text_bits, 0, len);
        let _ = SetBkMode(text_dc, TRANSPARENT);
        let _ = SetTextColor(text_dc, COLORREF(0x00FF_FFFF));

        let mut title_u16: Vec<u16> = title.encode_utf16().collect();
        let mut title_rc = RECT {
            left: 58,
            top: 14,
            right: TOAST_W - 16,
            bottom: 36,
        };
        let old_f = SelectObject(text_dc, title_font.into());
        if !title_u16.is_empty() {
            let _ = DrawTextW(
                text_dc,
                &mut title_u16,
                &mut title_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        let mut sub_u16: Vec<u16> = subtitle.encode_utf16().collect();
        let mut sub_rc = RECT {
            left: 58,
            top: 38,
            right: TOAST_W - 16,
            bottom: 58,
        };
        SelectObject(text_dc, sub_font.into());
        if !sub_u16.is_empty() {
            let _ = DrawTextW(
                text_dc,
                &mut sub_u16,
                &mut sub_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        SelectObject(text_dc, old_f);
    }

    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts(text_bits, len) };

    let wf = TOAST_W as f32;
    let hf = TOAST_H as f32;

    for y in 0..h {
        let yf = y as f32 + 0.5;
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let idx = (y * w + x) * 4;

            let cov = rounded_rect_coverage(x as f32, y as f32, wf, hf, 12.0);
            if cov <= 0.001 {
                out_slice[idx] = 0;
                out_slice[idx + 1] = 0;
                out_slice[idx + 2] = 0;
                out_slice[idx + 3] = 0;
                continue;
            }

            let mut r = 17.0f32;
            let mut g = 19.0f32;
            let mut b = 25.0f32;
            let card_alpha = (cov * 248.0).clamp(0.0, 255.0);

            let inner = rounded_rect_coverage(x as f32, y as f32, wf - 2.0, hf - 2.0, 11.0);
            let is_border = (cov - inner).clamp(0.0, 1.0);
            let on_edge = x < 2 || x + 2 >= w || y < 2 || y + 2 >= h;
            if is_border > 0.05 || on_edge {
                let border_mix = if on_edge { 0.10 } else { is_border * 0.14 };
                r = r + (255.0 - r) * border_mix;
                g = g + (255.0 - g) * border_mix;
                b = b + (255.0 - b) * border_mix;
            }

            if (10.0..=13.0).contains(&xf) && (18.0..=54.0).contains(&yf) {
                let pill_a = ((xf - 10.0).min(13.0 - xf).clamp(0.0, 1.0) * 1.5).clamp(0.0, 1.0);
                r = r + (ar as f32 - r) * pill_a;
                g = g + (ag as f32 - g) * pill_a;
                b = b + (ab as f32 - b) * pill_a;
            }

            let dx = xf - 34.0;
            let dy = yf - 36.0;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 13.5 {
                let disc_a = (13.5 - dist).clamp(0.0, 1.0);
                r = r + (27.0 - r) * disc_a;
                g = g + (31.0 - g) * disc_a;
                b = b + (43.0 - b) * disc_a;
                if dist >= 12.2 {
                    r = r + (ar as f32 - r) * 0.32;
                    g = g + (ag as f32 - g) * 0.32;
                    b = b + (ab as f32 - b) * 0.32;
                }
            }

            if kind == ToastKind::Bookmark {
                let manh = dx.abs() + dy.abs();
                let d_alpha = (5.5 - manh).clamp(0.0, 1.0);
                if d_alpha > 0.0 {
                    r = r + (ar as f32 - r) * d_alpha;
                    g = g + (ag as f32 - g) * d_alpha;
                    b = b + (ab as f32 - b) * d_alpha;
                }
            } else if kind == ToastKind::RecordingSaved {
                let c1 = ((dx + 2.0) + (dy - 2.0)).abs();
                let c2 = ((dx - 1.5) - (dy + 1.5)).abs();
                let in_left = dx >= -4.8 && dx <= -0.5 && dy >= -1.5 && dy <= 3.5 && c1 <= 2.4;
                let in_right = dx >= -1.2 && dx <= 5.2 && dy >= -4.5 && dy <= 3.5 && c2 <= 2.4;
                if in_left || in_right {
                    r = ar as f32;
                    g = ag as f32;
                    b = ab as f32;
                }
            } else {
                let core_alpha = (4.8 - dist).clamp(0.0, 1.0);
                if core_alpha > 0.0 {
                    r = r + (ar as f32 - r) * core_alpha;
                    g = g + (ag as f32 - g) * core_alpha;
                    b = b + (ab as f32 - b) * core_alpha;
                }
            }

            let mask = text_slice[idx].max(text_slice[idx + 1]).max(text_slice[idx + 2]) as f32 / 255.0;
            if mask > 0.0 {
                let (tr, tg, tb) = if y < 37 {
                    (245.0f32, 247.0f32, 250.0f32)
                } else {
                    (158.0f32, 167.0f32, 184.0f32)
                };
                r = r + (tr - r) * mask;
                g = g + (tg - g) * mask;
                b = b + (tb - b) * mask;
            }

            let a_norm = card_alpha / 255.0;
            out_slice[idx] = (b * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 1] = (g * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 2] = (r * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 3] = card_alpha as u8;
        }
    }
}

fn build_toast_wav(kind: ToastKind) -> Vec<u8> {
    let sample_rate = 22050u32;
    let notes: &[(f32, f32)] = match kind {
        ToastKind::RecordingStarted => &[(523.25, 0.08), (659.25, 0.11)],
        ToastKind::RecordingSaved => &[(587.33, 0.07), (880.0, 0.12)],
        ToastKind::Bookmark => &[(783.99, 0.09)],
        ToastKind::Warning => &[(392.0, 0.08), (329.63, 0.11)],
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
                + 0.22 * (2.0 * std::f32::consts::PI * (freq * 2.0) * t).sin();
            let s = (wave * env * 4200.0).clamp(-32000.0, 32000.0) as i16;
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

fn push_layered(hwnd: HWND, mem_dc: HDC, x: i32, y: i32, alpha: u8, first_frame: bool) {
    let pt_dst = POINT { x, y };
    let sz = SIZE {
        cx: TOAST_W,
        cy: TOAST_H,
    };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        if first_frame {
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
            TOAST_W,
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
    let Some((out_bmp, out_bits)) = create_dib(mem_dc, TOAST_W, TOAST_H) else {
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };
    let Some((text_bmp, text_bits)) = create_dib(text_dc, TOAST_W, TOAST_H) else {
        let _ = unsafe { DeleteObject(out_bmp.into()) };
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };
    let old_out = unsafe { SelectObject(mem_dc, out_bmp.into()) };
    let old_text = unsafe { SelectObject(text_dc, text_bmp.into()) };
    let title_font = create_font("Segoe UI Semibold", -16, 600);
    let sub_font = create_font("Consolas", -13, 400);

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
            paint_toast_bitmap(
                out_bits,
                text_bits,
                text_dc,
                title_font,
                sub_font,
                current.0,
                &current.1,
                &current.2,
            );

            let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
            let base_x = (screen_w - TOAST_W - 24).max(12);
            let y = 20;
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
                if ms >= 3400.0 {
                    break;
                }

                let (x, alpha) = if ms < 140.0 {
                    let t = ms / 140.0;
                    let ease = 1.0 - (1.0 - t).powi(3);
                    (base_x + ((1.0 - ease) * 14.0) as i32, (ease * 255.0) as u8)
                } else if ms < 3100.0 {
                    (base_x, 255)
                } else {
                    let t = ((ms - 3100.0) / 300.0).clamp(0.0, 1.0);
                    (base_x, ((1.0 - t) * 255.0) as u8)
                };

                if last_pushed != Some((x, alpha)) {
                    push_layered(hwnd, mem_dc, x, y, alpha, first_frame);
                    last_pushed = Some((x, alpha));
                    first_frame = false;
                }
                std::thread::sleep(Duration::from_millis(if ms < 140.0 || ms >= 3100.0 {
                    16
                } else {
                    50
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
            20,
            20,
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
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };
    let Some((text_bmp, text_bits)) = create_dib(text_dc, HUD_W, HUD_H) else {
        let _ = unsafe { DeleteObject(out_bmp.into()) };
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };
    let old_out = unsafe { SelectObject(mem_dc, out_bmp.into()) };
    let old_text = unsafe { SelectObject(text_dc, text_bmp.into()) };
    let hud_font = create_font("Consolas", -14, 700);
    let mut visible = false;

    loop {
        match rx.recv_timeout(Duration::from_millis(80)) {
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
                    if !visible {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                                hwnd,
                                SW_SHOWNOACTIVATE,
                            );
                        }
                        visible = true;
                    }
                    let pt_dst = POINT { x: 20, y: 20 };
                    let sz = SIZE {
                        cx: HUD_W,
                        cy: HUD_H,
                    };
                    let pt_src = POINT { x: 0, y: 0 };
                    let blend = BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 235,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    };
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            20,
                            20,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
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
    let label = elapsed_str;

    unsafe {
        std::ptr::write_bytes(text_bits, 0, len);
        let _ = SetBkMode(text_dc, TRANSPARENT);
        let _ = SetTextColor(text_dc, COLORREF(0x00FF_FFFF));
        let mut label_u16: Vec<u16> = label.encode_utf16().collect();
        let mut rc = RECT {
            left: 28,
            top: 2,
            right: HUD_W - 10,
            bottom: HUD_H - 2,
        };
        let old_f = SelectObject(text_dc, font.into());
        let _ = DrawTextW(
            text_dc,
            &mut label_u16,
            &mut rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(text_dc, old_f);
    }

    let out_slice = unsafe { std::slice::from_raw_parts_mut(out_bits, len) };
    let text_slice = unsafe { std::slice::from_raw_parts(text_bits, len) };
    let wf = HUD_W as f32;
    let hf = HUD_H as f32;
    let (dot_r, dot_g, dot_b) = if pulse_on {
        (255.0f32, 70.0f32, 85.0f32)
    } else {
        (160.0f32, 42.0f32, 54.0f32)
    };

    for y in 0..h {
        let yf = y as f32 + 0.5;
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let idx = (y * w + x) * 4;
            let cov = rounded_rect_coverage(x as f32, y as f32, wf, hf, 14.0);
            if cov <= 0.001 {
                out_slice[idx] = 0;
                out_slice[idx + 1] = 0;
                out_slice[idx + 2] = 0;
                out_slice[idx + 3] = 0;
                continue;
            }
            let mut r = 12.0f32;
            let mut g = 14.0f32;
            let mut b = 19.0f32;
            let inner = rounded_rect_coverage(x as f32, y as f32, wf - 2.0, hf - 2.0, 13.0);
            let is_border = (cov - inner).clamp(0.0, 1.0);
            r += (255.0 - r) * is_border * 0.45;
            g += (70.0 - g) * is_border * 0.45;
            b += (85.0 - b) * is_border * 0.45;

            let d_dot = ((xf - 16.0).powi(2) + (yf - hf * 0.5).powi(2)).sqrt();
            if d_dot <= 5.2 {
                let da = (5.2 - d_dot).clamp(0.0, 1.0);
                r = r * (1.0 - da) + dot_r * da;
                g = g * (1.0 - da) + dot_g * da;
                b = b * (1.0 - da) + dot_b * da;
            }

            let txt_lum =
                (text_slice[idx] as f32).max(text_slice[idx + 1] as f32).max(text_slice[idx + 2] as f32)
                    / 255.0;
            if txt_lum > 0.01 {
                r = r * (1.0 - txt_lum) + 245.0 * txt_lum;
                g = g * (1.0 - txt_lum) + 247.0 * txt_lum;
                b = b * (1.0 - txt_lum) + 250.0 * txt_lum;
            }

            let card_alpha = (cov * 238.0).clamp(0.0, 255.0);
            let a_norm = card_alpha / 255.0;
            out_slice[idx] = (b * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 1] = (g * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 2] = (r * a_norm).clamp(0.0, 255.0) as u8;
            out_slice[idx + 3] = card_alpha as u8;
        }
    }
}
