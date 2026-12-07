//! Konfigurasi host yang bisa diubah dari tab Host.
//!
//! Disimpan di `$XDG_DATA_HOME/mirror-host/settings.json`. Nilai capture /
//! encoder dipakai pipeline stream saat sesi dimulai; server & pairing
//! membacanya lewat state.

use serde::{Deserialize, Serialize};
use std::fs;

use crate::library::data_dir;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSettings {
    pub start_with_host: bool,
    pub max_phones: u8,
    pub capture_backend: String,
    pub fps: u32,
    pub capture_cursor: bool,
    pub codec: String,
    pub bitrate_mbps: u32,
    pub preset: String,
    pub low_latency: bool,
    pub pointer: String,
    pub keyboard: String,
    pub touch_mode: String,
    pub deadzone: u8,
    pub stream_audio: bool,
    pub audio_codec: String,
    pub volume: u8,
    pub log_level: String,
    /// Runner Proton default untuk game Windows (nama build). None = otomatis pertama.
    pub default_proton: Option<String>,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            start_with_host: false,
            max_phones: 1,
            capture_backend: "PipeWire portal".into(),
            // Default mengikuti refresh monitor (mis. 120 Hz), bukan kunci 60.
            fps: snap_fps(detect_monitor_hz()),
            capture_cursor: true,
            codec: "H.264".into(),
            bitrate_mbps: 20,
            preset: "veryfast".into(),
            low_latency: true,
            pointer: "wlroots".into(),
            keyboard: "wlroots".into(),
            touch_mode: "Direct".into(),
            deadzone: 8,
            stream_audio: true,
            audio_codec: "Opus".into(),
            volume: 80,
            log_level: "Info".into(),
            default_proton: None,
        }
    }
}

impl HostSettings {
    pub fn load() -> Self {
        fs::read(settings_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let tmp = settings_file().with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(tmp, settings_file());
        }
    }
}

/// Refresh rates yang didukung setting FPS host.
pub const FPS_OPTIONS: [u32; 5] = [30, 60, 120, 144, 240];

/// Bulatkan refresh monitor ke opsi FPS terdekat (119.88 Hz → 120).
pub fn snap_fps(hz: u32) -> u32 {
    FPS_OPTIONS
        .iter()
        .min_by_key(|&&o| (hz as i64 - o as i64).abs())
        .copied()
        .unwrap_or(60)
}

/// Deteksi refresh mode aktif dari `wlr-randr` (Wayland). Fallback 60.
pub fn detect_monitor_hz() -> u32 {
    let Ok(out) = std::process::Command::new("wlr-randr").output() else {
        return 60;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if !line.contains("(current)") {
            continue;
        }
        // Contoh: "  1920x1080 px, 119.879997 Hz (current)"
        if let Some(pos) = line.find(" Hz") {
            let upto = &line[..pos];
            if let Some(start) = upto.rfind(|c: char| c == ',' || c == ' ') {
                if let Ok(hz) = upto[start + 1..].trim().parse::<f32>() {
                    return hz.round() as u32;
                }
            }
        }
    }
    60
}

fn settings_file() -> std::path::PathBuf {
    data_dir().join("settings.json")
}
