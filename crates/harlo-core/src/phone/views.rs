//! What a phone asks of plugins' views: the panels of the plugins in use,
//! a panel drawn for a session's folder, an action done, a view's picture,
//! and a video's bytes a piece at a time.
//!
//! A phone can't reach the server, so the window asks for it. Views go as
//! JSON in the format plugins give them, holding only parts Harlo knows.
//! Each answer is JSON as the phone app reads it, or `{ error }`.

// Rust guideline compliant 2026-10-09

use harlo_client::{PluginState, Streamed};
use serde_json::{Value, json};

use super::work::folder;
use super::{Server, b64, pictures};

/// The most bytes of a video a phone gets in one reply: a third larger as
/// base64, and well under the 1 MB a phone takes in one message.
const MEDIA_PIECE: u64 = 512 * 1024;

/// Answers request `op` about session `key`, with the request `m`;
/// `None` when it's none of these.
pub(super) async fn answer(op: &str, server: &Server, key: &str, m: &Value) -> Option<Value> {
    let result = match op {
        "panels" => panels(server).await,
        "panel" => panel(server, key, m).await,
        "viewAction" => action(server, key, m).await,
        "viewPicture" => picture(server, key, m).await,
        "media" => media(server, key, m).await,
        _ => return None,
    };
    Some(result.unwrap_or_else(|why| json!({ "error": why })))
}

/// The text at `name` of the request `m`, or "".
fn text<'a>(m: &'a Value, name: &str) -> &'a str {
    m[name].as_str().unwrap_or_default()
}

/// A failure as a phone shows it.
fn said(error: &harlo_client::Error) -> String {
    error.to_string()
}

/// The folder of session `key`, or what the phone is told instead.
fn folder_of(server: &Server, key: &str) -> Result<String, String> {
    folder(server, key).map_err(|e| e["error"].as_str().unwrap_or_default().to_owned())
}

/// The panels of the plugins in use, in the window's order: by plugin,
/// then as each plugin lists them.
async fn panels(server: &Server) -> Result<Value, String> {
    let plugins = server.client.plugins().await.map_err(|e| said(&e))?;
    let panels: Vec<Value> = plugins
        .iter()
        .filter(|plugin| plugin.state == PluginState::Active)
        .flat_map(|plugin| {
            plugin.panels.iter().map(|panel| {
                json!({
                    "plugin": plugin.name, "name": panel.name, "title": panel.title,
                    "icon": panel.icon, "refresh": panel.refresh,
                })
            })
        })
        .collect();
    Ok(json!({ "panels": panels }))
}

/// A plugin's panel drawn for session `key`'s folder.
async fn panel(server: &Server, key: &str, m: &Value) -> Result<Value, String> {
    let directory = folder_of(server, key)?;
    let view = server
        .client
        .plugin_panel(text(m, "plugin"), text(m, "panel"), &directory, Some(key))
        .await
        .map_err(|e| said(&e))?;
    Ok(json!({ "view": Value::from(&view) }))
}

/// Does a plugin's action for session `key`: the view it answers with, or
/// `null` when it has none.
async fn action(server: &Server, key: &str, m: &Value) -> Result<Value, String> {
    let directory = folder_of(server, key)?;
    let view = server
        .client
        .plugin_action(
            text(m, "plugin"),
            text(m, "action"),
            &m["args"],
            &directory,
            Some(key),
        )
        .await
        .map_err(|e| said(&e))?;
    Ok(json!({ "view": view.as_ref().map(Value::from) }))
}

/// A picture a plugin's view shows, drawn to fit a phone: small for a row
/// when its `size` is "thumb".
async fn picture(server: &Server, key: &str, m: &Value) -> Result<Value, String> {
    let directory = folder_of(server, key)?;
    let thumb = m["size"] == "thumb";
    // The server draws a thumbnail small itself; a whole picture is fitted here.
    let side = thumb.then_some(pictures::THUMB_SIDE);
    let data = server
        .client
        .plugin_picture(text(m, "plugin"), text(m, "src"), &directory, side)
        .await
        .map_err(|e| said(&e))?;
    tokio::task::spawn_blocking(move || pictures::fitted(&data, thumb))
        .await
        .unwrap_or_else(|_| Err("Harlo couldn't read that picture.".to_owned()))
}

/// A piece of a video, from its byte `from` on: a plugin view's (its
/// `plugin` and `src`), or a file in the session's folder (its `path`).
async fn media(server: &Server, key: &str, m: &Value) -> Result<Value, String> {
    let directory = folder_of(server, key)?;
    let client = &server.client;
    let streamed: Streamed = if m["plugin"].is_string() {
        client.plugin_media(text(m, "plugin"), text(m, "src"), &directory)
    } else {
        client.file_stream(&directory, text(m, "path"))
    }
    .map_err(|e| said(&e))?;
    let from = m["from"].as_u64().unwrap_or(0);
    let piece = client
        .piece(&streamed, from, MEDIA_PIECE)
        .await
        .map_err(|e| said(&e))?;
    Ok(json!({
        "data": b64(&piece.bytes), "from": from, "total": piece.total, "type": piece.mime,
    }))
}
