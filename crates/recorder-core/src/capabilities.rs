use crate::windows_enum::{CapturableWindow, list_capturable_windows};
use anyhow::Result;
use libobs_wrapper::capabilities::{ListValue, PropertyKind};
use libobs_wrapper::context::ObsContext;

#[derive(Debug, Clone)]
pub struct EncoderInfo {
    pub id: String,
    pub display_name: String,
    pub codec: String,
    pub hardware: bool,
}

#[derive(Debug, Clone)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct MicFilterCapabilities {
    pub obs_filters_loaded: bool,
    pub rnnoise_available: bool,
    pub nvafx_available: bool,
    pub expander_available: bool,
    pub gate_available: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SystemCapabilities {
    pub video_encoders: Vec<EncoderInfo>,
    pub mic_devices: Vec<AudioDeviceInfo>,
    pub windows: Vec<CapturableWindow>,
    pub mic_filters: MicFilterCapabilities,
}

pub fn probe_capabilities(context: &ObsContext) -> Result<SystemCapabilities> {
    let caps = context.capabilities()?;

    let mut video_encoders = Vec::new();
    for enc in caps.encoders() {
        if enc.is_internal() || enc.is_deprecated() {
            continue;
        }
        let id = enc.id();
        let is_video = matches!(
            enc.codec(),
            Some("h264" | "hevc" | "av1")
        ) || id.contains("nvenc")
            || id.contains("x264")
            || id.contains("qsv")
            || id.contains("amf");

        if !is_video {
            continue;
        }

        video_encoders.push(EncoderInfo {
            id: id.to_string(),
            display_name: enc.display_name().unwrap_or(id).to_string(),
            codec: enc.codec().unwrap_or("unknown").to_string(),
            hardware: enc.is_likely_hardware_accelerated() || id.contains("nvenc") || id.contains("qsv"),
        });
    }

    let mut mic_devices = Vec::new();
    if let Ok(Some(mic_type)) = context.source_type("wasapi_input_capture")
        && let Ok(schema) = mic_type.settings_schema()
        && let Some(prop) = schema.property("device_id")
        && let PropertyKind::List { items, .. } = &prop.kind
    {
        for item in items {
            if item.disabled {
                continue;
            }
            if let ListValue::String(id) = &item.value {
                mic_devices.push(AudioDeviceInfo {
                    id: id.clone(),
                    name: item.name.clone(),
                });
            }
        }
    }

    let mut mic_filters = MicFilterCapabilities::default();
    for ft in caps.filter_types() {
        match ft.id() {
            "expander_filter" => {
                mic_filters.expander_available = true;
                mic_filters.obs_filters_loaded = true;
            }
            "noise_gate_filter" => {
                mic_filters.gate_available = true;
                mic_filters.obs_filters_loaded = true;
            }
            "noise_suppress_filter_v2" | "nvafx_filter" | "nvidia_audio_effects_filter" => {
                mic_filters.obs_filters_loaded = true;
                if let Ok(defaults) = ft.default_settings_mut()
                    && let Ok(schema) = ft.settings_schema_for(&defaults)
                    && let Some(prop) = schema.property("method")
                    && let PropertyKind::List { items, .. } = &prop.kind
                {
                    for item in items {
                        if item.disabled {
                            continue;
                        }
                        if let ListValue::String(v) = &item.value {
                            let lower = v.to_ascii_lowercase();
                            if lower == "rnnoise" {
                                mic_filters.rnnoise_available = true;
                            }
                            if lower.contains("nvafx") || lower.contains("denoising") {
                                mic_filters.nvafx_available = true;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let windows = list_capturable_windows();
    Ok(SystemCapabilities {
        video_encoders,
        mic_devices,
        windows,
        mic_filters,
    })
}
