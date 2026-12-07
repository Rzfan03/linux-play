//! State bersama antara UI GPUI (main thread) dan engine tokio (background thread).

use crate::library::Game;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default)]
pub struct StreamStats {
    pub fps: f64,
    pub bitrate_kbps: f64,
    pub clients: u32,
    pub resolution: String,
    pub input_backend: String,
}

/// Satu HP yang pernah menyapa server. `paired` = host sudah menerima.
#[derive(Clone, Debug)]
pub struct Device {
    pub ip: String,
    pub name: String,
    pub paired: bool,
    pub last_seen: u64,
}

/// Satu baris Activity, dengan jam lokal saat kejadian.
#[derive(Clone, Debug)]
pub struct LogEntry {
    pub at: String,
    pub msg: String,
}

pub struct AppState {
    pub games: Vec<Game>,
    pub devices: Vec<Device>,
    pub pairing_enabled: bool,
    pub server_on: bool,
    pub server_since: Option<u64>,
    pub url: String,
    pub code: String,
    pub logs: VecDeque<LogEntry>,
    pub stats: StreamStats,
    pub now_playing: Option<String>,
}

pub type Shared = Arc<Mutex<AppState>>;

pub fn new_shared(games: Vec<Game>) -> Shared {
    let mut logs = VecDeque::new();
    logs.push_back(LogEntry {
        at: now_hms(),
        msg: "Linux Play host siap.".to_string(),
    });
    Arc::new(Mutex::new(AppState {
        games,
        devices: Vec::new(),
        pairing_enabled: true,
        server_on: false,
        server_since: None,
        url: String::new(),
        code: String::new(),
        logs,
        stats: StreamStats::default(),
        now_playing: None,
    }))
}

impl AppState {
    pub fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        eprintln!("[linux-play] {msg}");
        self.logs.push_back(LogEntry {
            at: now_hms(),
            msg,
        });
        while self.logs.len() > 60 {
            self.logs.pop_front();
        }
    }

    /// Catat / segarkan HP yang sedang menyapa. Return true kalau device baru.
    pub fn touch_device(&mut self, ip: &str, name: &str) -> bool {
        let now = unix_now();
        if let Some(d) = self.devices.iter_mut().find(|d| d.ip == ip) {
            d.name = name.to_string();
            d.last_seen = now;
            false
        } else {
            self.devices.push(Device {
                ip: ip.to_string(),
                name: name.to_string(),
                paired: false,
                last_seen: now,
            });
            self.devices.sort_by(|a, b| a.name.cmp(&b.name));
            self.log(format!("HP baru terdeteksi: {name} ({ip})"));
            true
        }
    }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Jam lokal HH:MM:SS untuk kolom waktu di Activity.
pub fn now_hms() -> String {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = libc::time(std::ptr::null_mut());
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

pub fn with_state<R>(shared: &Shared, f: impl FnOnce(&mut AppState) -> R) -> R {
    let mut state = shared.lock().expect("state mutex poisoned");
    f(&mut state)
}
