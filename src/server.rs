//! Engine background (tokio) + HTTP API/signaling untuk client HP.
//!
//! UI GPUI dan handler HTTP sama-sama mengirim `EngineCmd` ke satu loop.
//! HTTP server hanya hidup saat client mengirim StartServer (tombol di UI),
//! dan butuh pairing code per sesi — code dibuat engine saat server start
//! dan ditampilkan besar di UI host untuk diketik di HP.

use crate::library::{self, Game};
use crate::state::{with_state, Shared};
use crate::steam;
use axum::{
    body::Body,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use std::convert::Infallible;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Component, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

pub const PORT: u16 = 47654;

pub enum EngineCmd {
    StartServer,
    StopServer,
    NewCode,
    PairDevice { ip: String },
    AllowPairings(bool),
    DownloadRunner { wine: bool },
    FetchArt { game_id: String },
    Launch { game_id: String },
    StopGame,
}

#[derive(Clone)]
struct ApiState {
    shared: Shared,
    cmd_tx: UnboundedSender<EngineCmd>,
}

#[derive(Serialize)]
struct GameDto {
    id: String,
    title: String,
    path: String,
    steam_appid: Option<u32>,
    art_portrait: Option<String>,
    art_capsule: Option<String>,
    art_icon: Option<String>,
}

fn dto(g: &Game) -> GameDto {
    let art = |f: &Option<String>| f.as_ref().map(|f| format!("/art/{}/{f}", g.id));
    GameDto {
        id: g.id.clone(),
        title: g.title.clone(),
        path: g.path.clone(),
        steam_appid: g.steam_appid,
        art_portrait: art(&g.art_portrait),
        art_capsule: art(&g.art_capsule),
        art_icon: art(&g.art_icon),
    }
}

pub fn lan_ip() -> String {
    let socket = UdpSocket::bind("0.0.0.0:0").ok();
    if let Some(s) = socket {
        if s.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = s.local_addr() {
                let ip = addr.ip();
                if !ip.is_loopback() {
                    // Jika IP hasil probe adalah IP LAN privat, langsung pakai.
                    return ip.to_string();
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

fn gen_code() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:06}", (nanos % 1_000_000) as u64)
}

/// Jalankan engine di thread sendiri (runtime tokio multi-thread).
/// Mengembalikan sender yang aman dipakai dari UI thread maupun handler HTTP.
pub fn spawn_engine(shared: Shared) -> UnboundedSender<EngineCmd> {
    let (tx, rx) = unbounded_channel::<EngineCmd>();
    let api_tx = tx.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(engine_loop(shared, rx, api_tx));
    });
    tx
}

async fn engine_loop(
    shared: Shared,
    mut rx: UnboundedReceiver<EngineCmd>,
    api_tx: UnboundedSender<EngineCmd>,
) {
    let http = steam::http_client();
    let mut server: Option<tokio::task::JoinHandle<()>> = None;
    let mut child: Option<std::process::Child> = None;

    loop {
        tokio::select! {
            maybe_cmd = rx.recv() => {
                let Some(cmd) = maybe_cmd else { break };

                match cmd {
                    EngineCmd::StartServer => {
                        if server.is_none() {
                            let code = gen_code();
                            let ip = lan_ip();
                            let url = format!("http://{ip}:{PORT}");
                            let state = ApiState { shared: shared.clone(), cmd_tx: api_tx.clone() };
                            let app = router(state);
                            with_state(&shared, |s| {
                                s.code = code;
                                s.url = url.clone();
                                s.server_on = true;
                                s.server_since = Some(crate::state::unix_now());
                                s.log(format!("Server LAN jalan di {url} — pairing code: {}", s.code));
                            });
                            match tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await {
                                Ok(listener) => {
                                    server = Some(tokio::spawn(async move {
                                        let _ = axum::serve(
                                            listener,
                                            app.into_make_service_with_connect_info::<SocketAddr>(),
                                        )
                                        .await;
                                    }));
                                }
                                Err(e) => with_state(&shared, |s| {
                                    s.server_on = false;
                                    s.log(format!("Gagal bind port {PORT}: {e}"));
                                }),
                            }
                        }
                    }
                    EngineCmd::StopServer => {
                        if let Some(h) = server.take() {
                            h.abort();
                        }
                        with_state(&shared, |s| {
                            s.server_on = false;
                            s.server_since = None;
                            s.code.clear();
                            s.url.clear();
                            s.stats.clients = 0;
                            s.log("Server berhenti.");
                        });
                    }
                    EngineCmd::NewCode => {
                        let active = with_state(&shared, |s| s.server_on);
                        if active {
                            let code = gen_code();
                            with_state(&shared, |s| {
                                s.code = code.clone();
                                s.log(format!("Pairing code baru: {code}"));
                            });
                        }
                    }
                    EngineCmd::PairDevice { ip } => {
                        with_state(&shared, |s| {
                            let mut paired_name = None;
                            if let Some(d) = s.devices.iter_mut().find(|d| d.ip == ip) {
                                if !d.paired {
                                    d.paired = true;
                                    paired_name = Some(format!("{} ({}) dipasangkan.", d.name, d.ip));
                                }
                            }
                            if let Some(line) = paired_name {
                                s.log(line);
                            }
                        });
                    }
                    EngineCmd::AllowPairings(on) => {
                        with_state(&shared, |s| {
                            s.pairing_enabled = on;
                            s.log(if on {
                                "Pairing HP baru diizinkan."
                            } else {
                                "Pairing HP baru ditolak."
                            });
                        });
                    }
                    EngineCmd::DownloadRunner { wine } => {
                        let shared2 = shared.clone();
                        let client = http.clone();
                        tokio::spawn(async move {
                            download_runner(shared2, client, wine).await;
                        });
                    }
                    EngineCmd::FetchArt { game_id } => {
                        let shared2 = shared.clone();
                        let client = http.clone();
                        tokio::spawn(async move {
                            fetch_art(shared2, client, game_id).await;
                        });
                    }
                    EngineCmd::Launch { game_id } => {
                        if let Some(mut old) = child.take() {
                            let _ = old.kill();
                            let _ = old.wait();
                        }
                        let game = with_state(&shared, |s| {
                            s.games.iter().find(|g| g.id == game_id).cloned()
                        });
                        match game {
                            Some(g) => match library::launch(&g) {
                                Ok(c) => {
                                    with_state(&shared, |s| {
                                        s.now_playing = Some(g.title.clone());
                                        s.log(format!("{} diluncurkan (pid {})", g.title, c.id()));
                                    });
                                    child = Some(c);
                                }
                                Err(e) => with_state(&shared, |s| s.log(format!("Launch gagal: {e}"))),
                            },
                            None => with_state(&shared, |s| s.log("Launch: game tidak ditemukan")),
                        }
                    }
                    EngineCmd::StopGame => {
                        if let Some(mut c) = child.take() {
                            let _ = c.kill();
                            let _ = c.wait();
                        }
                        with_state(&shared, |s| {
                            s.now_playing = None;
                            s.log("Game dihentikan, kembali ke desktop.");
                        });
                    }
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(700)) => {
                if let Some(c) = child.as_mut() {
                    if let Ok(Some(status)) = c.try_wait() {
                        child = None;
                        with_state(&shared, |s| {
                            s.now_playing = None;
                            s.log(format!("Game selesai (status {status})."));
                        });
                    }
                }
            }
        }
    }
}

/// Unduh build Proton/Wine terbaru ke folder runners, lalu buka arsipnya.
async fn download_runner(shared: Shared, client: reqwest::Client, wine: bool) {
    use tokio::io::AsyncWriteExt;

    let (repo, label) = if wine {
        ("Kron4ek/Wine-Builds", "Wine")
    } else {
        ("GloriousEggroll/proton-ge-custom", "GE-Proton")
    };
    with_state(&shared, |s| s.log(format!("Mencari rilis {label} terbaru…")));

    let api = format!("https://api.github.com/repos/{repo}/releases/latest");
    let release = match client
        .get(&api)
        .header("User-Agent", "linux-play")
        .timeout(Duration::from_secs(20))
        .send()
        .await
    {
        Ok(r) => match r.json::<serde_json::Value>().await {
            Ok(v) => v,
            Err(e) => {
                with_state(&shared, |s| s.log(format!("Gagal baca rilis {label}: {e}")));
                return;
            }
        },
        Err(e) => {
            with_state(&shared, |s| s.log(format!("Gagal hubungi GitHub: {e}")));
            return;
        }
    };

    let tag = release["tag_name"].as_str().unwrap_or("latest").to_string();
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let pick = assets.iter().find(|a| {
        let name = a["name"].as_str().unwrap_or("");
        let archive = name.ends_with(".tar.gz") || name.ends_with(".tar.xz");
        archive
            && (name.contains("x86_64") || name.contains("amd64") || wine)
            && !name.contains("arm64")
    });
    let Some(asset) = pick else {
        with_state(&shared, |s| s.log(format!("Rilis {tag} tidak punya arsip yang cocok.")));
        return;
    };
    let name = asset["name"].as_str().unwrap_or("runner.tar.xz").to_string();
    let Some(url) = asset["browser_download_url"].as_str() else {
        return;
    };
    let size = asset["size"].as_u64().unwrap_or(0);
    with_state(&shared, |s| {
        s.log(format!(
            "Mengunduh {name} ({:.0} MB)…",
            size as f64 / 1_048_576.
        ))
    });

    let dir = crate::runtimes::runners_dir();
    if tokio::fs::create_dir_all(&dir).await.is_err() {
        with_state(&shared, |s| s.log("Folder runners tidak bisa dibuat."));
        return;
    }
    let archive_path = dir.join(&name);
    let mut response = match client
        .get(url)
        .header("User-Agent", "linux-play")
        .timeout(Duration::from_secs(3600))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            with_state(&shared, |s| s.log(format!("Download gagal: HTTP {}", r.status())));
            return;
        }
        Err(e) => {
            with_state(&shared, |s| s.log(format!("Download gagal: {e}")));
            return;
        }
    };

    let mut file = match tokio::fs::File::create(&archive_path).await {
        Ok(f) => f,
        Err(e) => {
            with_state(&shared, |s| s.log(format!("Tidak bisa menulis arsip: {e}")));
            return;
        }
    };
    let total = response.content_length().unwrap_or(size);
    let mut done = 0u64;
    let mut pct = 0u64;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if file.write_all(&chunk).await.is_err() {
                    with_state(&shared, |s| s.log("Gagal menulis arsip runner."));
                    return;
                }
                done += chunk.len() as u64;
                if total > 0 {
                    let now = done * 100 / total;
                    if now >= pct + 10 {
                        pct = now;
                        with_state(&shared, |s| s.log(format!("{name}: {pct}%")));
                    }
                }
            }
            Ok(None) => break,
            Err(e) => {
                with_state(&shared, |s| s.log(format!("Download terputus: {e}")));
                let _ = tokio::fs::remove_file(&archive_path).await;
                return;
            }
        }
    }
    let _ = file.flush().await;

    with_state(&shared, |s| s.log(format!("Mengekstrak {name}…")));
    let status = tokio::process::Command::new("tar")
        .arg("-xf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&dir)
        .status()
        .await;
    match status {
        Ok(st) if st.success() => {
            let _ = tokio::fs::remove_file(&archive_path).await;
            with_state(&shared, |s| {
                s.log(format!("{label} {tag} terpasang di {}", dir.display()))
            });
        }
        Ok(st) => with_state(&shared, |s| s.log(format!("tar gagal (status {st})."))),
        Err(e) => with_state(&shared, |s| s.log(format!("tar tidak bisa dijalankan: {e}"))),
    }
}

async fn fetch_art(shared: Shared, client: reqwest::Client, game_id: String) {    let snapshot = with_state(&shared, |s| {
        s.games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| (g.title.clone(), g.steam_appid))
    });
    let Some((title, appid)) = snapshot else { return };

    let appid = match appid {
        Some(id) => Some(id),
        None => match steam::search(&client, &title).await {
            Ok(hits) => match steam::best_match(&hits, &title) {
                Some(hit) => {
                    with_state(&shared, |s| s.log(format!("'{}' cocok Steam '{}' (appid {})", title, hit.name, hit.appid)));
                    Some(hit.appid)
                }
                None => {
                    with_state(&shared, |s| s.log(format!("'{}' tidak ketemu di Steam store — artwork lokal saja", title)));
                    None
                }
            },
            Err(e) => {
                with_state(&shared, |s| s.log(format!("Steam search gagal: {e}")));
                None
            }
        },
    };

    if let Some(appid) = appid {
        let dir = library::art_dir(&game_id);
        let (portrait, capsule, icon) = steam::download_art(&client, appid, &dir).await;
        let games = with_state(&shared, |s| {
            if let Some(g) = s.games.iter_mut().find(|g| g.id == game_id) {
                g.steam_appid = Some(appid);
                g.art_portrait = portrait.clone();
                g.art_capsule = capsule.clone();
                g.art_icon = icon.clone();
            }
            s.games.clone()
        });
        library::save_games(&games);
        with_state(&shared, |s| {
            s.log(format!("Artwork '{}' terunduh (portrait {}, capsule {})", title, portrait.is_some(), capsule.is_some()));
        });
    }
}

/// CORS: client di origin lain (dev Vite localhost:5173, WebView Capacitor)
/// harus bisa preflight karena memakai header x-pair-code + JSON.
/// Server hanya bind LAN; pairing code tetap wajib untuk semua /api.
async fn cors_middleware(req: Request, next: Next) -> Result<Response, Infallible> {
    let mut response = if req.method() == Method::OPTIONS {
        Response::new(Body::empty())
    } else {
        next.run(req).await
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        "*".parse().expect("static"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        "GET, POST, DELETE, OPTIONS".parse().expect("static"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        "Content-Type, X-Pair-Code".parse().expect("static"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        "86400".parse().expect("static"),
    );
    Ok(response)
}

fn router(state: ApiState) -> Router {
    Router::new()
        .route("/api/ping", get(ping))
        .route("/api/hello", post(hello))
        .route("/api/games", get(list_games).post(add_game))
        .route("/api/games/{id}", delete(remove_game))
        .route("/api/launch", post(launch_game))
        .route("/api/stop-game", post(stop_game))
        .route("/art/{id}/{file}", get(serve_art))
        .route("/offer", post(offer))
        .route("/", get(serve_index))
        .route("/{*path}", get(serve_client))
        .with_state(state)
        .layer(middleware::from_fn(cors_middleware))
}

fn check_code(shared: &Shared, headers: &HeaderMap) -> bool {
    let code = shared.lock().expect("poisoned").code.clone();
    if code.is_empty() {
        return false;
    }
    headers
        .get("x-pair-code")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == code)
        .unwrap_or(false)
}

fn unauthorized() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({"error": "pairing code salah / belum start server"})),
    )
}

async fn ping() -> Json<serde_json::Value> {
    Json(serde_json::json!({"ok": true, "name": "linux-play-host"}))
}

#[derive(Deserialize)]
struct HelloReq {
    name: Option<String>,
}

/// Dipanggil client saat halaman dibuka / saat polling status pairing.
async fn hello(
    State(s): State<ApiState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<HelloReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    let ip = addr.ip().to_string();
    let name = req
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            headers
                .get(header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(phone_name_from_ua)
        })
        .unwrap_or_else(|| "Android phone".to_string());

    let paired = with_state(&s.shared, |st| {
        st.touch_device(&ip, &name);
        st.devices
            .iter()
            .find(|d| d.ip == ip)
            .map(|d| d.paired)
            .unwrap_or(false)
    });
    Ok(Json(serde_json::json!({ "ok": true, "paired": paired })))
}

fn phone_name_from_ua(ua: &str) -> String {
    // "Mozilla/5.0 (Linux; Android 15; Pixel 8) ..." → "Pixel 8"
    if let Some(rest) = ua.split("Android").nth(1) {
        if let Some(model) = rest.split(';').nth(1) {
            let model = model.split(')').next().unwrap_or(model).trim();
            if !model.is_empty() {
                return model.to_string();
            }
        }
    }
    "Android phone".to_string()
}

async fn list_games(
    State(s): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<Vec<GameDto>>, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    let games = with_state(&s.shared, |st| st.games.iter().map(dto).collect::<Vec<_>>());
    Ok(Json(games))
}

#[derive(Deserialize)]
struct AddGameReq {
    title: String,
    path: String,
    steam_appid: Option<u32>,
    runner: Option<String>,
}

async fn add_game(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<AddGameReq>,
) -> Result<(StatusCode, Json<GameDto>), (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    let title = req.title.trim().to_string();
    let path = req.path.trim().to_string();
    if title.is_empty() || path.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "title/path kosong"})),
        ));
    }
    if !PathBuf::from(&path).exists() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": format!("path tidak ada: {path}")})),
        ));
    }
    let game = Game::new(title.clone(), path, req.steam_appid);
    let mut game = game;
    game.runner = req.runner.filter(|r| !r.is_empty());
    let game_id = game.id.clone();
    let game_dto = dto(&game);
    with_state(&s.shared, |st| {
        st.games.push(game);
        let games = st.games.clone();
        st.log(format!("Game ditambah: '{}'", title));
        library::save_games(&games);
    });
    let _ = s.cmd_tx.send(EngineCmd::FetchArt { game_id });
    Ok((StatusCode::CREATED, Json(game_dto)))
}

async fn remove_game(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    with_state(&s.shared, |st| {
        st.games.retain(|g| g.id != id);
        let games = st.games.clone();
        library::save_games(&games);
    });
    let _ = tokio::fs::remove_dir_all(library::art_dir(&id)).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LaunchReq {
    id: Option<String>,
    desktop: Option<bool>,
}

async fn launch_game(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<LaunchReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    if req.desktop.unwrap_or(false) {
        let _ = s.cmd_tx.send(EngineCmd::StopGame);
        return Ok(Json(serde_json::json!({"ok": true, "mode": "desktop"})));
    }
    match req.id {
        Some(id) => {
            let _ = s.cmd_tx.send(EngineCmd::Launch { game_id: id });
            Ok(Json(serde_json::json!({"ok": true})))
        }
        None => Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "id kosong"})),
        )),
    }
}

async fn stop_game(
    State(s): State<ApiState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    let _ = s.cmd_tx.send(EngineCmd::StopGame);
    Ok(Json(serde_json::json!({"ok": true})))
}

async fn serve_art(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Path((id, file)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    // <img> tidak bisa kirim header, jadi code juga diterima lewat ?code=
    let query_ok = q.get("code").map(|c| {
        let code = s.shared.lock().expect("poisoned").code.clone();
        !code.is_empty() && *c == code
    }).unwrap_or(false);
    if !query_ok && !check_code(&s.shared, &headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if !matches!(file.as_str(), "portrait.jpg" | "capsule.jpg" | "icon.jpg") {
        return Err(StatusCode::NOT_FOUND);
    }
    let path = library::art_dir(&id).join(&file);
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok((
            [
                (header::CONTENT_TYPE, "image/jpeg".to_string()),
                (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
            ],
            bytes,
        )),
        Err(_) => Err(StatusCode::NOT_FOUND),
    }
}

async fn offer(
    State(s): State<ApiState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if !check_code(&s.shared, &headers) {
        return Err(unauthorized());
    }
    crate::stream::handle_offer(&s.shared, &s.cmd_tx, body).await
}

fn client_dir() -> PathBuf {
    if let Ok(d) = std::env::var("MIRROR_CLIENT_DIR") {
        return PathBuf::from(d);
    }
    PathBuf::from("client/dist")
}

fn content_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("wasm") => "application/wasm",
        Some("webmanifest") => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

async fn serve_index() -> impl axum::response::IntoResponse {
    serve_client(Path(String::new())).await
}

async fn serve_client(Path(path): Path<String>) -> impl axum::response::IntoResponse {
    let dir = client_dir();
    let index = dir.join("index.html");

    // Tolak traversal: hanya komponen normal yang boleh.
    let safe: Vec<String> = path
        .split('/')
        .filter(|c| !c.is_empty() && *c != "." && *c != "..")
        .map(|c| c.to_string())
        .collect();
    let mut file = dir.clone();
    for c in &safe {
        match std::path::Path::new(c).components().next() {
            Some(Component::Normal(_)) => file.push(c),
            _ => {
                file = index.clone();
                break;
            }
        }
    }
    if safe.is_empty() || file.is_dir() || !file.exists() {
        file = index;
    }

    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let ct = content_type(&file);
            let cache = if file.file_name().map(|n| n == "index.html").unwrap_or(false) {
                "no-cache"
            } else {
                "public, max-age=3600"
            };
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, ct.to_string()),
                    (header::CACHE_CONTROL, cache.to_string()),
                ],
                bytes,
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
            format!(
                "<!doctype html><meta charset=utf-8><title>Mirror Host</title>\
                 <body style='background:#0b0b0d;color:#eee;font-family:sans-serif;padding:2rem'>\
                 <h1>Mirror Host jalan</h1><p>Client HP belum terbangun. Build client dulu:</p>\
                 <pre>cd client &amp;&amp; npm install &amp;&amp; npm run build</pre>\
                 <p>Lalu reload halaman ini.</p></body>"
            )
            .into_bytes(),
        )
            .into_response(),
    }
}
