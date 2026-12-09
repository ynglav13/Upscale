use anyhow::{Result, anyhow};
use app_config::{QualityPreset, RateControlMode, VideoCodec, VideoSettings};
use libobs_wrapper::capabilities::{EncoderTypeInfo, ObsCapabilities};
use libobs_wrapper::context::ObsContext;
use libobs_wrapper::data::{ObsData, ObsDataSetters};
use libobs_wrapper::encoders::video::ObsVideoEncoder;
use libobs_wrapper::settings::SettingsSchema;
use std::sync::Arc;

const NVENC_H264_IDS: &[&str] = &["obs_nvenc_h264_tex", "jim_nvenc", "ffmpeg_nvenc"];
const NVENC_HEVC_IDS: &[&str] = &["obs_nvenc_hevc_tex", "jim_hevc_nvenc", "ffmpeg_hevc_nvenc"];
const NVENC_AV1_IDS: &[&str] = &["obs_nvenc_av1_tex", "jim_av1_nvenc"];

pub fn select_preferred_encoder_candidates(
    caps: &ObsCapabilities,
    codec: VideoCodec,
) -> Vec<EncoderTypeInfo> {
    let preferred_ids: &[&str] = match codec {
        VideoCodec::NvencH264 => NVENC_H264_IDS,
        VideoCodec::NvencHevc => NVENC_HEVC_IDS,
        VideoCodec::NvencAv1 => NVENC_AV1_IDS,
        VideoCodec::X264 => &["obs_x264"],
    };

    let mut result = Vec::new();
    for id in preferred_ids {
        if let Some(found) = caps.encoders().iter().find(|e| e.id() == *id) {
            result.push(found.clone());
        }
    }

    if codec != VideoCodec::NvencH264 {
        for id in NVENC_H264_IDS {
            if let Some(found) = caps.encoders().iter().find(|e| e.id() == *id)
                && !result.iter().any(|r| r.id() == found.id())
            {
                result.push(found.clone());
            }
        }
    }

    for id in ["obs_qsv11_v2", "obs_qsv11", "obs_x264"] {
        if let Some(found) = caps.encoders().iter().find(|e| e.id() == id)
            && !result.iter().any(|r| r.id() == found.id())
        {
            result.push(found.clone());
        }
    }

    result
}

pub fn create_configured_video_encoder(
    context: &ObsContext,
    video_settings: &VideoSettings,
) -> Result<(Arc<ObsVideoEncoder>, String)> {
    let caps = context.capabilities()?;
    let candidates = select_preferred_encoder_candidates(&caps, video_settings.codec);
    if candidates.is_empty() {
        return Err(anyhow!("Khong tim thay video encoder phu hop trong OBS"));
    }

    let mut last_err = None;
    for enc_type in candidates {
        let mut settings = enc_type.default_settings_mut()?;
        if let Ok(schema) = enc_type.settings_schema_for(&settings) {
            apply_encoder_settings(enc_type.id(), &schema, &mut settings, video_settings);
        }

        match context.create_video_encoder(&enc_type, "upscale_video", Some(settings)) {
            Ok(encoder) => return Ok((encoder, enc_type.id().to_string())),
            Err(err) => {
                log::warn!("Khoi tao encoder {} that bai: {}", enc_type.id(), err);
                last_err = Some(err);
            }
        }
    }

    Err(anyhow!(
        "Tat ca video encoder deu that bai: {}",
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

fn apply_encoder_settings(
    encoder_id: &str,
    schema: &SettingsSchema,
    settings: &mut ObsData,
    video: &VideoSettings,
) {
    let is_x264 = encoder_id == "obs_x264";
    let cqp_val = if video.quality_preset == QualityPreset::Custom {
        video.custom_cqp.clamp(10, 40)
    } else {
        video.quality_preset.cqp_value()
    };
    let bitrate_kbps = if video.quality_preset == QualityPreset::Custom {
        video.custom_bitrate_kbps.clamp(3_000, 120_000)
    } else {
        video.quality_preset.cbr_kbps()
    };

    match video.rate_control {
        RateControlMode::Cqp => {
            if is_x264 {
                set_str_if_present(schema, settings, "rate_control", "CRF");
                set_int_if_present(schema, settings, "crf", cqp_val as i64);
            } else {
                set_str_if_present(schema, settings, "rate_control", "CQP");
                set_int_if_present(schema, settings, "cqp", cqp_val as i64);
            }
        }
        RateControlMode::Cbr => {
            set_str_if_present(schema, settings, "rate_control", "CBR");
            set_int_if_present(schema, settings, "bitrate", bitrate_kbps as i64);
        }
    }

    if is_x264 {
        set_str_if_present(schema, settings, "preset", "veryfast");
    } else {
        let preset_name = if video.nvenc_preset.is_empty() {
            "p5"
        } else {
            video.nvenc_preset.as_str()
        };
        if schema.property("preset2").is_some() {
            let _ = settings.set_string("preset2", preset_name);
        } else {
            set_str_if_present(schema, settings, "preset", preset_name);
        }
        set_str_if_present(schema, settings, "tune", "hq");
        set_str_if_present(schema, settings, "multipass", "qres");
    }

    set_int_if_present(schema, settings, "keyint_sec", 2);
}

fn set_str_if_present(schema: &SettingsSchema, settings: &mut ObsData, key: &str, val: &str) {
    if schema.property(key).is_some() {
        let _ = settings.set_string(key, val);
    }
}

fn set_int_if_present(schema: &SettingsSchema, settings: &mut ObsData, key: &str, val: i64) {
    if schema.property(key).is_some() {
        let _ = settings.set_int(key, val);
    }
}
