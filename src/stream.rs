//! WebRTC streaming — placeholder sementara.
//! Implementasi penuh (capture PipeWire x264 -> str0m, kontrol via DataChannel)
//! menyusul; API modul ini sudah dipakai server.rs apa adanya.

use crate::server::EngineCmd;
use crate::state::Shared;
use axum::{http::StatusCode, Json};
use tokio::sync::mpsc::UnboundedSender;

pub async fn handle_offer(
    _shared: &Shared,
    _cmd_tx: &UnboundedSender<EngineCmd>,
    _body: serde_json::Value,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    Err((
        StatusCode::NOT_IMPLEMENTED,
        Json(serde_json::json!({"error": "streaming WebRTC belum aktif di build ini"})),
    ))
}
