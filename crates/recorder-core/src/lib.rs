pub mod capabilities;
pub mod encoder;
pub mod recorder;
pub mod windows_enum;

pub use capabilities::{
    AudioDeviceInfo, EncoderInfo, MicFilterCapabilities, MonitorDisplayInfo, SystemCapabilities,
    list_monitors,
};
pub use recorder::{RecorderEngine, RecorderHealthStats, RecordingSessionInfo};
pub use windows_enum::{
    CapturableWindow, find_foreground_window, find_valorant_window, find_window_for_profile,
    list_capturable_windows,
};
