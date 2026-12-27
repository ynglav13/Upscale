use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Lightweight live microphone tester using native Windows `winmm.dll` (`waveIn` + `waveOut`).
/// Captures 48 kHz mono 16-bit PCM, computes live RMS level for the UI meter, and echoes
/// the microphone back to the default speakers so the user can hear their voice immediately.
pub struct MicTester {
    running: Arc<AtomicBool>,
    level_milli: Arc<AtomicU32>,
    db_x10: Arc<AtomicU32>, // stored as ((db + 100.0) * 10.0)
}

impl Default for MicTester {
    fn default() -> Self {
        Self::new()
    }
}

impl MicTester {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            level_milli: Arc::new(AtomicU32::new(0)),
            db_x10: Arc::new(AtomicU32::new(400)), // -60.0 dB
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Normalized live mic level in `0.0..=1.0`.
    pub fn level(&self) -> f32 {
        (self.level_milli.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0)
    }

    /// Current RMS level in dB (`-60.0..=0.0`).
    pub fn db(&self) -> f32 {
        let raw = self.db_x10.load(Ordering::Relaxed) as f32 / 10.0 - 100.0;
        raw.clamp(-60.0, 0.0)
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
        self.level_milli.store(0, Ordering::Relaxed);
        self.db_x10.store(400, Ordering::Relaxed);
    }

    pub fn start(&self, gain_pct: u32) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let running = Arc::clone(&self.running);
        let level_milli = Arc::clone(&self.level_milli);
        let db_x10 = Arc::clone(&self.db_x10);
        let gain = (gain_pct.min(150) as f32) / 100.0;

        std::thread::Builder::new()
            .name("upscale-mic-test".into())
            .spawn(move || {
                run_mic_loopback(running, level_milli, db_x10, gain);
            })
            .ok();
    }
}

impl Drop for MicTester {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn run_mic_loopback(
    running: Arc<AtomicBool>,
    level_milli: Arc<AtomicU32>,
    db_x10: Arc<AtomicU32>,
    gain: f32,
) {
    use std::ffi::c_void;
    use std::time::Duration;

    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveInOpen(
            phwi: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInStart(hwi: *mut c_void) -> u32;
        fn waveInReset(hwi: *mut c_void) -> u32;
        fn waveInClose(hwi: *mut c_void) -> u32;

        fn waveOutOpen(
            phwo: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutReset(hwo: *mut c_void) -> u32;
        fn waveOutClose(hwo: *mut c_void) -> u32;
    }

    let fmt = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: 1,
        n_samples_per_sec: 48_000,
        n_avg_bytes_per_sec: 96_000,
        n_block_align: 2,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut h_in: *mut c_void = std::ptr::null_mut();
    if unsafe { waveInOpen(&mut h_in, WAVE_MAPPER, &fmt, 0, 0, 0) } != 0 || h_in.is_null() {
        running.store(false, Ordering::Relaxed);
        return;
    }

    let mut h_out: *mut c_void = std::ptr::null_mut();
    let has_out = unsafe { waveOutOpen(&mut h_out, WAVE_MAPPER, &fmt, 0, 0, 0) } == 0
        && !h_out.is_null();

    // 4 ring buffers of 30 ms each (1440 samples = 2880 bytes)
    const NUM_BUFS: usize = 4;
    const SAMPLES_PER_BUF: usize = 1440;
    const BYTES_PER_BUF: usize = SAMPLES_PER_BUF * 2;
    let hdr_size = std::mem::size_of::<WaveHdr>() as u32;

    let mut in_bufs: Vec<Vec<u8>> = (0..NUM_BUFS).map(|_| vec![0u8; BYTES_PER_BUF]).collect();
    let mut in_hdrs: Vec<WaveHdr> = in_bufs
        .iter_mut()
        .map(|b| WaveHdr {
            lp_data: b.as_mut_ptr(),
            dw_buffer_length: BYTES_PER_BUF as u32,
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: 0,
            dw_loops: 0,
            lp_next: std::ptr::null_mut(),
            reserved: 0,
        })
        .collect();

    let mut out_bufs: Vec<Vec<u8>> = (0..NUM_BUFS).map(|_| vec![0u8; BYTES_PER_BUF]).collect();
    let mut out_hdrs: Vec<WaveHdr> = out_bufs
        .iter_mut()
        .map(|b| WaveHdr {
            lp_data: b.as_mut_ptr(),
            dw_buffer_length: BYTES_PER_BUF as u32,
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: WHDR_DONE,
            dw_loops: 0,
            lp_next: std::ptr::null_mut(),
            reserved: 0,
        })
        .collect();

    unsafe {
        for hdr in &mut in_hdrs {
            waveInPrepareHeader(h_in, hdr, hdr_size);
            waveInAddBuffer(h_in, hdr, hdr_size);
        }
        if has_out {
            for hdr in &mut out_hdrs {
                waveOutPrepareHeader(h_out, hdr, hdr_size);
                hdr.dw_flags |= WHDR_DONE;
            }
        }
        waveInStart(h_in);
    }

    let mut out_cursor = 0usize;
    while running.load(Ordering::Relaxed) {
        let mut processed_any = false;
        for i in 0..NUM_BUFS {
            let flags = unsafe { std::ptr::read_volatile(&in_hdrs[i].dw_flags) };
            if (flags & WHDR_DONE) != 0 {
                processed_any = true;
                let recorded = (in_hdrs[i].dw_bytes_recorded as usize).min(BYTES_PER_BUF);
                let sample_cnt = recorded / 2;
                let mut sum_sq = 0.0f64;
                if sample_cnt > 0 {
                    let dst = &mut out_bufs[out_cursor];
                    for s in 0..sample_cnt {
                        let raw = i16::from_le_bytes([in_bufs[i][s * 2], in_bufs[i][s * 2 + 1]]);
                        let scaled = (raw as f32 * gain).clamp(-32768.0, 32767.0) as i16;
                        let norm = (scaled as f64) / 32768.0;
                        sum_sq += norm * norm;
                        let le = scaled.to_le_bytes();
                        dst[s * 2] = le[0];
                        dst[s * 2 + 1] = le[1];
                    }
                    let rms = (sum_sq / (sample_cnt as f64)).sqrt();
                    let db = if rms > 1e-6 {
                        (20.0 * rms.log10()) as f32
                    } else {
                        -60.0
                    };
                    let clamped_db = db.clamp(-60.0, 0.0);
                    let norm_level = ((clamped_db + 60.0) / 60.0).clamp(0.0, 1.0);
                    level_milli.store((norm_level * 1000.0) as u32, Ordering::Relaxed);
                    db_x10.store(((clamped_db + 100.0) * 10.0) as u32, Ordering::Relaxed);

                    if has_out {
                        out_hdrs[out_cursor].dw_buffer_length = recorded as u32;
                        unsafe {
                            waveOutWrite(h_out, &mut out_hdrs[out_cursor], hdr_size);
                        }
                        out_cursor = (out_cursor + 1) % NUM_BUFS;
                    }
                }
                unsafe {
                    in_hdrs[i].dw_flags &= !WHDR_DONE;
                    waveInAddBuffer(h_in, &mut in_hdrs[i], hdr_size);
                }
            }
        }
        if !processed_any {
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    unsafe {
        waveInReset(h_in);
        for hdr in &mut in_hdrs {
            waveInUnprepareHeader(h_in, hdr, hdr_size);
        }
        waveInClose(h_in);
        if has_out {
            waveOutReset(h_out);
            for hdr in &mut out_hdrs {
                waveOutUnprepareHeader(h_out, hdr, hdr_size);
            }
            waveOutClose(h_out);
        }
    }
    level_milli.store(0, Ordering::Relaxed);
    db_x10.store(400, Ordering::Relaxed);
}

#[cfg(not(windows))]
fn run_mic_loopback(
    running: Arc<AtomicBool>,
    level_milli: Arc<AtomicU32>,
    db_x10: Arc<AtomicU32>,
    _gain: f32,
) {
    running.store(false, Ordering::Relaxed);
    level_milli.store(0, Ordering::Relaxed);
    db_x10.store(400, Ordering::Relaxed);
}
