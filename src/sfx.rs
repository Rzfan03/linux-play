//! SFX host: satu file pendek per aksi, diputar lewat PipeWire (`pw-play`).
//!
//! Pemutaran sengaja fire-and-forget supaya UI tidak pernah menunggu audio.
//! Kalau PipeWire tidak ada (sesi lain/headless), suara dilewati diam-diam —
//! UI tetap jalan.

use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Copy)]
pub enum Sfx {
    Scroll,
    Select,
    Back,
    Notify,
    Start,
}

impl Sfx {
    fn file(self) -> &'static str {
        match self {
            Sfx::Scroll => "ps5-scroll.mp3",
            Sfx::Select => "ps5-selection-button.mp3",
            Sfx::Back => "ps5-back-button.mp3",
            Sfx::Notify => "ps5-notification.mp3",
            Sfx::Start => "ps5_start.mp3",
        }
    }
}

fn sound_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("sfx")
        .join(name)
}

/// Putar satu efek. Tidak memblokir; proses dibersihkan di thread kecil.
pub fn play(sfx: Sfx) {
    let path = sound_path(sfx.file());
    if !path.exists() {
        return;
    }
    let mut child = match Command::new("pw-play")
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return,
    };
    // Hindari zombie saat banyak SFX beruntun.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}
