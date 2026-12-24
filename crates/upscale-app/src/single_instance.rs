use std::sync::Arc;
#[cfg(windows)]
use std::sync::Mutex;
#[cfg(windows)]
use std::sync::OnceLock;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::thread::{self, JoinHandle};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
const MUTEX_NAME: &str = "Local\\Upscale_SingleInstance_Mutex_8E6F09B4";
#[cfg(windows)]
const SHOW_EVENT_NAME: &str = "Local\\Upscale_ShowWindow_Event_8E6F09B4";

pub enum AcquireOutcome {
    Primary(SingleInstanceGuard),
    AlreadyRunning,
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    state: Arc<SingleInstanceState>,
}

impl SingleInstanceGuard {
    pub fn start_listener(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        #[cfg(windows)]
        self.state.start_listener(waker);
        #[cfg(not(windows))]
        let _ = waker;
    }

    pub fn take_show_request(&self) -> bool {
        #[cfg(windows)]
        {
            self.state.show_requested.swap(false, Ordering::AcqRel)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn release(&self) {
        #[cfg(windows)]
        self.state.release();
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(windows)]
static ACTIVE_INSTANCE: OnceLock<Mutex<Option<Arc<SingleInstanceState>>>> = OnceLock::new();

pub fn release_active() {
    #[cfg(windows)]
    if let Some(lock) = ACTIVE_INSTANCE.get()
        && let Ok(mut guard) = lock.lock()
        && let Some(state) = guard.take()
    {
        state.release();
    }
}

pub fn acquire(wait_for_relaunch: bool) -> AcquireOutcome {
    #[cfg(windows)]
    {
        win::acquire_windows(wait_for_relaunch)
    }
    #[cfg(not(windows))]
    {
        let _ = wait_for_relaunch;
        AcquireOutcome::Primary(SingleInstanceGuard {})
    }
}

#[cfg(windows)]
struct SendHandle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for SendHandle {}

#[cfg(windows)]
struct InnerHandles {
    mutex: SendHandle,
    show_event: SendHandle,
    stop_event: SendHandle,
    watcher: Option<JoinHandle<()>>,
}

#[cfg(windows)]
struct SingleInstanceState {
    handles: Mutex<Option<InnerHandles>>,
    show_requested: AtomicBool,
}

#[cfg(windows)]
impl SingleInstanceState {
    fn start_listener(self: &Arc<Self>, waker: Arc<dyn Fn() + Send + Sync>) {
        let mut guard = match self.handles.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(inner) = guard.as_mut() else {
            return;
        };
        if inner.watcher.is_some() {
            return;
        }
        let show_raw = inner.show_event.0.0 as usize;
        let stop_raw = inner.stop_event.0.0 as usize;
        let state_ref = Arc::clone(self);
        inner.watcher = Some(thread::spawn(move || {
            use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};

            let wait_handles = [
                HANDLE(show_raw as *mut core::ffi::c_void),
                HANDLE(stop_raw as *mut core::ffi::c_void),
            ];
            loop {
                let res = unsafe { WaitForMultipleObjects(&wait_handles, false, INFINITE) };
                if res == WAIT_OBJECT_0 {
                    state_ref.show_requested.store(true, Ordering::Release);
                    waker();
                } else {
                    break;
                }
            }
        }));
    }

    fn release(&self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::SetEvent;

        let taken = match self.handles.lock() {
            Ok(mut g) => g.take(),
            Err(_) => None,
        };
        if let Some(mut inner) = taken {
            unsafe {
                let _ = SetEvent(inner.stop_event.0);
            }
            if let Some(handle) = inner.watcher.take() {
                let _ = handle.join();
            }
            unsafe {
                let _ = CloseHandle(inner.stop_event.0);
                let _ = CloseHandle(inner.show_event.0);
                let _ = CloseHandle(inner.mutex.0);
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
    };
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::PCWSTR;

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn signal_existing_instance() {
        let wide_event = to_wide_null(SHOW_EVENT_NAME);
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            for _ in 0..5 {
                if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wide_event.as_ptr())) {
                    let _ = SetEvent(ev);
                    let _ = CloseHandle(ev);
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    pub(super) fn acquire_windows(wait_for_relaunch: bool) -> AcquireOutcome {
        let wide_mutex = to_wide_null(MUTEX_NAME);
        let wide_event = to_wide_null(SHOW_EVENT_NAME);
        let deadline = Instant::now() + Duration::from_secs(10);

        loop {
            let mutex_res = unsafe { CreateMutexW(None, false, PCWSTR(wide_mutex.as_ptr())) };
            let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

            match mutex_res {
                Ok(mutex_handle) => {
                    if already_exists {
                        unsafe {
                            let _ = CloseHandle(mutex_handle);
                        }
                        if wait_for_relaunch && Instant::now() < deadline {
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                        signal_existing_instance();
                        return AcquireOutcome::AlreadyRunning;
                    }

                    let show_event = unsafe {
                        CreateEventW(None, false, false, PCWSTR(wide_event.as_ptr()))
                    };
                    let stop_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };

                    match (show_event, stop_event) {
                        (Ok(show_ev), Ok(stop_ev)) => {
                            let state = Arc::new(SingleInstanceState {
                                handles: Mutex::new(Some(InnerHandles {
                                    mutex: SendHandle(mutex_handle),
                                    show_event: SendHandle(show_ev),
                                    stop_event: SendHandle(stop_ev),
                                    watcher: None,
                                })),
                                show_requested: AtomicBool::new(false),
                            });
                            let cell = ACTIVE_INSTANCE.get_or_init(|| Mutex::new(None));
                            if let Ok(mut g) = cell.lock() {
                                *g = Some(Arc::clone(&state));
                            }
                            return AcquireOutcome::Primary(SingleInstanceGuard { state });
                        }
                        (show_res, stop_res) => {
                            if let Ok(h) = show_res {
                                unsafe {
                                    let _ = CloseHandle(h);
                                }
                            }
                            if let Ok(h) = stop_res {
                                unsafe {
                                    let _ = CloseHandle(h);
                                }
                            }
                            unsafe {
                                let _ = CloseHandle(mutex_handle);
                            }
                            // Fall back to launching if OS event creation unexpectedly fails.
                            let state = Arc::new(SingleInstanceState {
                                handles: Mutex::new(None),
                                show_requested: AtomicBool::new(false),
                            });
                            return AcquireOutcome::Primary(SingleInstanceGuard { state });
                        }
                    }
                }
                Err(_) => {
                    if wait_for_relaunch && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    signal_existing_instance();
                    return AcquireOutcome::AlreadyRunning;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_take_show_request_starts_false() {
        let outcome = acquire(false);
        if let AcquireOutcome::Primary(guard) = outcome {
            assert!(!guard.take_show_request());
            guard.release();
        }
    }
}
