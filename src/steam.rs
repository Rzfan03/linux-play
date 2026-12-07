//! Artwork Steam tanpa API key.
//!
//! Search: endpoint store publik `storesearch` (keyless, dipakai store web).
//! Artwork: CDN statis per appid —
//!   library_600x900.jpg   (portrait, untuk tile PS5-style di host & HP)
//!   capsule_616x353.jpg   (banner lebar)
//!   header.jpg            (icon kecil)
//! Host yang mengunduh & men-cache; HP cukup minta file dari host lewat LAN.

use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct SteamHit {
    pub appid: u32,
    pub name: String,
}

#[derive(Deserialize)]
struct SearchResponse {
    items: Vec<SearchItem>,
}

#[derive(Deserialize)]
struct SearchItem {
    id: u32,
    name: String,
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("mirror-host/0.1 (LAN game streaming)")
        .build()
        .expect("reqwest client")
}

/// Cari game di Steam store. Urutan hasil dibiarkan dari Steam; pemanggil
/// memilih hit pertama yang namanya paling mirip.
pub async fn search(client: &reqwest::Client, term: &str) -> Result<Vec<SteamHit>, String> {
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=en&cc=us",
        url_encode(term)
    );
    let resp: SearchResponse = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("search steam gagal: {e}"))?
        .error_for_status()
        .map_err(|e| format!("search steam gagal: {e}"))?
        .json()
        .await
        .map_err(|e| format!("parse hasil steam gagal: {e}"))?;

    Ok(resp
        .items
        .into_iter()
        .map(|i| SteamHit { appid: i.id, name: i.name })
        .collect())
}

/// Pilih hit terbaik untuk `title`: exact match (case-insensitive) dulu,
/// lalu yang namanya diawali title, lalu hit pertama.
pub fn best_match<'a>(hits: &'a [SteamHit], title: &str) -> Option<&'a SteamHit> {
    let t = title.trim().to_lowercase();
    hits.iter()
        .find(|h| h.name.to_lowercase() == t)
        .or_else(|| hits.iter().find(|h| h.name.to_lowercase().starts_with(&t)))
        .or_else(|| hits.first())
}

fn cdn_url(appid: u32, file: &str) -> String {
    format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/{file}")
}

async fn download(client: &reqwest::Client, url: &str, dest: &Path) -> bool {
    let Ok(resp) = client.get(url).send().await else { return false };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(bytes) = resp.bytes().await else { return false };
    if bytes.len() < 1024 {
        return false;
    }
    tokio::fs::write(dest, &bytes).await.is_ok()
}

/// Unduh portrait+capsule+icon untuk appid ke `dir`.
/// Mengembalikan nama file yang berhasil (untuk disimpan di Game).
pub async fn download_art(
    client: &reqwest::Client,
    appid: u32,
    dir: &Path,
) -> (Option<String>, Option<String>, Option<String>) {
    let _ = tokio::fs::create_dir_all(dir).await;

    let portrait = download(client, &cdn_url(appid, "library_600x900.jpg"), &dir.join("portrait.jpg"))
        .await
        .then(|| "portrait.jpg".to_string());
    let capsule = download(client, &cdn_url(appid, "capsule_616x353.jpg"), &dir.join("capsule.jpg"))
        .await
        .then(|| "capsule.jpg".to_string());
    let icon = download(client, &cdn_url(appid, "header.jpg"), &dir.join("icon.jpg"))
        .await
        .then(|| "icon.jpg".to_string());

    (portrait, capsule, icon)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
