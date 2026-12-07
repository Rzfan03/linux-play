//! Pemindai runtime Wine/Proton yang terpasang di folder runners host.
//!
//! Tidak ada daftar palsu: halaman Runtimes hanya menampilkan build yang
//! benar-benar ada di disk. Setiap subfolder diperiksa untuk penanda Proton
//! (`proton` executable) atau Wine (`bin/wine`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::library::data_dir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerKind {
    Proton,
    Wine,
}

impl RunnerKind {
    pub fn label(self) -> &'static str {
        match self {
            RunnerKind::Proton => "Proton",
            RunnerKind::Wine => "Wine",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Runner {
    pub name: String,
    pub kind: RunnerKind,
    pub path: PathBuf,
}

pub fn runners_dir() -> PathBuf {
    data_dir().join("runners")
}

pub fn prefixes_dir() -> PathBuf {
    data_dir().join("prefixes")
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Semua folder yang berisi build per-runner. Instalasi yang sudah ada di
/// mesin (Steam, Lutris, Heroic, Bottles, folder runners sendiri) langsung
/// terdeteksi tanpa perlu download ulang.
fn scan_roots() -> Vec<PathBuf> {
    let h = home();
    let mut roots: Vec<PathBuf> = vec![
        runners_dir(),
        // Steam (native + Flatpak) dan compatibility tools GE-Proton.
        h.join(".steam/steam/steamapps/common"),
        h.join(".local/share/Steam/steamapps/common"),
        h.join(".var/app/com.valvesoftware.Steam/.steam/steam/steamapps/common"),
        h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/common"),
        h.join(".steam/steam/compatibilitytools.d"),
        h.join(".local/share/Steam/compatibilitytools.d"),
        // Lutris.
        h.join(".local/share/lutris/runners/wine"),
        h.join(".local/share/lutris/runners/proton"),
        h.join(".local/share/lutris/runners/proton-ge"),
        // Heroic (native + Flatpak).
        h.join(".config/heroic/tools/proton"),
        h.join(".config/heroic/tools/wine"),
        h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic/tools/proton"),
        h.join(".var/app/com.heroicgameslauncher.hgl/config/heroic/tools/wine"),
        // Bottles.
        h.join(".var/app/com.usebottles.bottles/data/bottles/runtimes"),
        // Sistem.
        PathBuf::from("/opt/proton"),
        PathBuf::from("/usr/share/steam/compatibilitytools.d"),
    ];

    // Library Steam tambahan dari libraryfolders.vdf.
    for steam_root in [
        h.join(".steam/steam"),
        h.join(".local/share/Steam"),
        h.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
    ] {
        let vdf = steam_root.join("steamapps/libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix("\"path\"") {
                    let rest = rest.trim();
                    if let Some(inner) = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
                        roots.push(PathBuf::from(inner).join("steamapps/common"));
                    }
                }
            }
        }
    }
    roots
}

/// Pindai semua sumber instalasi yang dikenal. Urut nama, dideduplikasi
/// berdasarkan path kanonik, maksimal 16 entri supaya halaman tetap rapi.
pub fn scan() -> Vec<Runner> {
    let _ = fs::create_dir_all(runners_dir());
    let mut out: Vec<Runner> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();

    let mut push = |runner: Runner, out: &mut Vec<Runner>| {
        let key = fs::canonicalize(&runner.path).unwrap_or_else(|_| runner.path.clone());
        if seen.contains(&key) {
            return;
        }
        seen.push(key);
        out.push(runner);
    };

    for root in scan_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if let Some(runner) = detect(&path, &name) {
                push(runner, &mut out);
            }
        }
    }

    // Wine sistem dari PATH (/usr/bin/wine dsb.) — base-nya /usr sehingga
    // pola bin/wine di launch tetap cocok.
    for bin in [
        PathBuf::from("/usr/bin"),
        PathBuf::from("/usr/local/bin"),
        home().join(".local/bin"),
    ] {
        if bin.join("wine").is_file() || bin.join("wine64").is_file() {
            if let Some(base) = bin.parent().map(|p| p.to_path_buf()) {
                push(
                    Runner {
                        name: "System Wine".to_string(),
                        kind: RunnerKind::Wine,
                        path: base,
                    },
                    &mut out,
                );
            }
            break;
        }
    }

    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.truncate(16);
    out
}

fn detect(path: &Path, name: &str) -> Option<Runner> {
    // Proton: executable `proton` di root build (GE-Proton, Proton Experimental).
    let proton = path.join("proton");
    if proton.is_file() {
        return Some(Runner {
            name: name.to_string(),
            kind: RunnerKind::Proton,
            path: path.to_path_buf(),
        });
    }
    // Wine: bin/wine (WineHQ, Wine Staging). Ambil wine64 kalau ada.
    let wine64 = path.join("bin/wine64");
    let wine = path.join("bin/wine");
    if wine64.is_file() || wine.is_file() {
        return Some(Runner {
            name: name.to_string(),
            kind: RunnerKind::Wine,
            path: path.to_path_buf(),
        });
    }
    None
}

/// Prefix Wine/Proton per game. Dibuat saat launch.
pub fn prefix_for(game_id: &str) -> PathBuf {
    let dir = prefixes_dir().join(game_id);
    let _ = fs::create_dir_all(&dir);
    dir
}
