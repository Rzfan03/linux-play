//! Library game host: persistensi JSON, resolusi executable, dan launch.
//!
//! Satu `Game` = satu judul yang ditambahkan user dari UI host (atau API).
//! `path` boleh file executable/script/.desktop atau direktori game —
//! untuk direktori, executable dicari otomatis (run.sh > *.sh > *.AppImage >
//! file executable lain).

use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub path: String,
    pub steam_appid: Option<u32>,
    /// Direktori build Proton/Wine. None = jalankan langsung di sistem.
    #[serde(default)]
    pub runner: Option<String>,
    /// Argumen tambahan, dipisah spasi. Contoh: "--windowed -novid".
    #[serde(default)]
    pub args: String,
    /// Nama file di art dir, mis. "portrait.jpg". None = belum ada artwork.
    pub art_portrait: Option<String>,
    pub art_capsule: Option<String>,
    pub art_icon: Option<String>,
}

impl Game {
    pub fn new(title: String, path: String, steam_appid: Option<u32>) -> Self {
        Game {
            id: new_id(),
            title,
            path,
            steam_appid,
            runner: None,
            args: String::new(),
            art_portrait: None,
            art_capsule: None,
            art_icon: None,
        }
    }

    pub fn art_path(&self, file: &str) -> PathBuf {
        art_dir(&self.id).join(file)
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("mirror-host");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn games_file() -> PathBuf {
    data_dir().join("games.json")
}

pub fn art_dir(game_id: &str) -> PathBuf {
    let dir = data_dir().join("art").join(game_id);
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

pub fn load_games() -> Vec<Game> {
    match fs::read(games_file()) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub fn save_games(games: &[Game]) {
    if let Ok(bytes) = serde_json::to_vec_pretty(games) {
        let tmp = games_file().with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(tmp, games_file());
        }
    }
}

fn is_executable(p: &Path) -> bool {
    fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Cari executable yang akan dijalankan untuk satu game.
fn resolve_executable(game: &Game) -> Result<(PathBuf, PathBuf), String> {
    let root = PathBuf::from(&game.path);
    let meta = fs::metadata(&root).map_err(|e| format!("path {} tidak terbaca: {e}", root.display()))?;

    if meta.is_file() {
        return Ok((root.clone(), root.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))));
    }

    // Direktori: prioritas run.sh, *.sh, *.AppImage, lalu file executable lain.
    let mut entries: Vec<PathBuf> = fs::read_dir(&root)
        .map_err(|e| format!("tidak bisa baca direktori {}: {e}", root.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    entries.sort();

    let pick = |pred: &dyn Fn(&Path) -> bool| entries.iter().find(|p| pred(p)).cloned();

    if let Some(p) = pick(&|p| p.file_name().map(|n| n == "run.sh").unwrap_or(false)) {
        return Ok((p, root));
    }
    if let Some(p) = pick(&|p| p.extension().map(|e| e == "sh").unwrap_or(false)) {
        return Ok((p, root));
    }
    if let Some(p) = pick(&|p| p.extension().map(|e| e == "AppImage").unwrap_or(false)) {
        return Ok((p, root));
    }
    if let Some(p) = pick(&|p| is_executable(p) && p.extension().map(|e| e != "so").unwrap_or(true)) {
        return Ok((p, root));
    }
    if let Some(p) = pick(&|p| {
        p.extension()
            .map(|e| e == "exe" || e == "msi" || e == "bat" || e == "cmd")
            .unwrap_or(false)
    }) {
        return Ok((p, root));
    }
    Err(format!(
        "tidak menemukan executable di {} (cari run.sh / *.sh / *.AppImage)",
        root.display()
    ))
}


fn is_windows_exe(path: &Path) -> bool {
    path.extension()
        .map(|e| e == "exe" || e == "msi" || e == "bat" || e == "cmd")
        .unwrap_or(false)
}

fn target_is_windows_exe(game: &Game) -> bool {
    let p = PathBuf::from(&game.path);
    if p.is_file() {
        is_windows_exe(&p)
    } else if let Ok((exe, _)) = resolve_executable(game) {
        is_windows_exe(&exe)
    } else {
        false
    }
}

/// Runner default dari deteksi otomatis: pilihan user di tab Runtimes,
/// lalu Proton pertama yang terdeteksi, lalu Wine pertama.
fn pick_default_runner() -> Option<String> {
    let runners = crate::runtimes::scan();
    let settings = crate::settings::HostSettings::load();
    if let Some(name) = &settings.default_proton {
        if let Some(r) = runners.iter().find(|r| &r.name == name) {
            return Some(r.path.to_string_lossy().to_string());
        }
    }
    runners
        .iter()
        .find(|r| r.kind == crate::runtimes::RunnerKind::Proton)
        .or_else(|| runners.first())
        .map(|r| r.path.to_string_lossy().to_string())
}

/// Launch game. Mengembalikan Child supaya host bisa menghentikannya.
pub fn launch(game: &Game) -> Result<Child, String> {
    let path = PathBuf::from(&game.path);
    let log_path = data_dir().join(format!("launch-{}.log", game.id));
    let log_file = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    let configured_runner = game
        .runner
        .as_deref()
        .filter(|r| !r.is_empty())
        .map(|r| r.to_string());
    let win_exe = target_is_windows_exe(game);
    let effective_runner = configured_runner.or_else(|| {
        if win_exe {
            pick_default_runner()
        } else {
            None
        }
    });
    if win_exe && effective_runner.is_none() {
        return Err(
            "Game Windows (.exe) butuh Proton/Wine — pasang lewat tab Runtimes (terdeteksi otomatis) atau pilih runner saat Add game"
                .to_string(),
        );
    }
    if let Some(auto) = &effective_runner {
        if game.runner.is_none() {
            eprintln!("[linux-play] Runner otomatis untuk {}: {auto}", game.title);
        }
    }

    let mut cmd = if let Some(runner) = effective_runner.as_deref() {
        // Jalankan executable lewat build Proton/Wine yang dipilih user.
        let base = PathBuf::from(runner);
        let (exe, cwd) = resolve_executable(game)?;
        let proton = base.join("proton");
        let wine64 = base.join("bin/wine64");
        let wine = base.join("bin/wine");
        let prefix = crate::runtimes::prefix_for(&game.id);
        let mut c;
        if proton.is_file() {
            c = Command::new(&proton);
            c.arg("run").arg(&exe);
            let steam_root = data_dir().join("steam");
            let _ = fs::create_dir_all(&steam_root);
            c.env("STEAM_COMPAT_DATA_PATH", &prefix)
                .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam_root);
        } else if wine64.is_file() || wine.is_file() {
            c = Command::new(if wine64.is_file() { &wine64 } else { &wine });
            c.arg(&exe).env("WINEPREFIX", &prefix);
        } else {
            return Err(format!("runner tidak valid: {}", base.display()));
        }
        c.current_dir(cwd);
        c
    } else if path.extension().map(|e| e == "desktop").unwrap_or(false) {
        // .desktop: ambil Exec=
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let exec_line = text
            .lines()
            .find_map(|l| l.strip_prefix("Exec="))
            .ok_or_else(|| ".desktop tanpa Exec=".to_string())?;
        let mut parts = exec_line
            .split_whitespace()
            .filter(|t| !t.starts_with('%'))
            .map(|t| t.trim_matches('"').to_string());
        let prog = parts.next().ok_or_else(|| "Exec= kosong".to_string())?;
        let mut c = Command::new(prog);
        c.args(parts.collect::<Vec<_>>());
        c
    } else {
        let (exe, cwd) = resolve_executable(game)?;
        let mut c = if exe.extension().map(|e| e == "sh").unwrap_or(false) {
            let mut c = Command::new("bash");
            c.arg(&exe);
            c
        } else {
            if !is_executable(&exe) {
                let _ = fs::set_permissions(&exe, fs::Permissions::from_mode(0o755));
            }
            Command::new(&exe)
        };
        c.current_dir(cwd);
        c
    };

    if !game.args.trim().is_empty() {
        for arg in game.args.split_whitespace() {
            cmd.arg(arg);
        }
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err))
        .spawn()
        .map_err(|e| format!("gagal menjalankan {}: {e}", game.path))
}
