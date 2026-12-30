use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::tungstenite::Message;

const INTENTS: u64 = 1 | (1 << 9) | (1 << 12) | (1 << 15); // GUILDS, GUILD_MESSAGES, DIRECT_MESSAGES, MESSAGE_CONTENT

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct DiscordConfig {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub enabled: bool,
}

/// Gateway supervisor: reconnects with backoff until the task is aborted.
pub async fn run_gateway(app: AppHandle, token: String) {
    let client = reqwest::Client::new();
    let mut backoff = Duration::from_secs(3);
    loop {
        match gateway_once(&app, &client, &token).await {
            Ok(()) => {
                backoff = Duration::from_secs(3);
            }
            Err(e) => {
                let _ = app.emit("agent:status", format!("discord: {e}"));
            }
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

async fn gateway_once(app: &AppHandle, client: &reqwest::Client, token: &str) -> Result<(), String> {
    let gw: Value = client
        .get("https://discord.com/api/v10/gateway/bot")
        .header("Authorization", format!("Bot {token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let base = gw
        .get("url")
        .and_then(|x| x.as_str())
        .ok_or("bad gateway response")?;
    let url = format!("{base}?v=10&encoding=json");
    let (ws, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let (mut write, mut read) = ws.split();

    let mut bot_id = String::new();
    let mut seq = Value::Null;
    let mut heartbeat: Option<tokio::time::Interval> = None;

    loop {
        tokio::select! {
            _ = async {
                match heartbeat.as_mut() {
                    Some(interval) => { interval.tick().await; }
                    None => { futures_util::future::pending::<()>().await; }
                }
            } => {
                let beat = json!({ "op": 1, "d": seq });
                let _ = write.send(Message::Text(beat.to_string())).await;
            }
            frame = read.next() => {
                let Some(Ok(frame)) = frame else { return Ok(()) };
                let text = match frame {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => return Ok(()),
                    _ => continue,
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(s) = value.get("s") {
                    if !s.is_null() { seq = s.clone(); }
                }
                let op = value.get("op").and_then(|x| x.as_u64()).unwrap_or(0);
                match op {
                    10 => {
                        let ms = value
                            .pointer("/d/heartbeat_interval")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(41_250);
                        let mut interval = tokio::time::interval(Duration::from_millis(ms));
                        interval.tick().await;
                        heartbeat = Some(interval);
                        let identify = json!({
                            "op": 2,
                            "d": {
                                "token": token,
                                "intents": INTENTS,
                                "properties": { "os": "windows", "browser": "notch", "device": "notch" }
                            }
                        });
                        let _ = write.send(Message::Text(identify.to_string())).await;
                    }
                    1 => {
                        let beat = json!({ "op": 1, "d": seq });
                        let _ = write.send(Message::Text(beat.to_string())).await;
                    }
                    7 | 9 => return Ok(()),
                    0 => {
                        let event = value.get("t").and_then(|x| x.as_str()).unwrap_or("");
                        match event {
                            "READY" => {
                                bot_id = value
                                    .pointer("/d/user/id")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .to_string();
                            }
                            "MESSAGE_CREATE" => {
                                if let Some(d) = value.get("d") {
                                    handle_message(app, client, token, &bot_id, d);
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn handle_message(app: &AppHandle, client: &reqwest::Client, token: &str, bot_id: &str, d: &Value) {
    if d.pointer("/author/bot").and_then(|x| x.as_bool()).unwrap_or(false) {
        return;
    }
    let Some(channel) = d.get("channel_id").and_then(|x| x.as_str()) else {
        return;
    };
    let content = d.get("content").and_then(|x| x.as_str()).unwrap_or("");
    let in_guild = d.get("guild_id").and_then(|x| x.as_str()).is_some();
    let mentions = d
        .get("mentions")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let pinged = mentions
        .iter()
        .any(|m| m.get("id").and_then(|x| x.as_str()) == Some(bot_id));
    if in_guild && !pinged {
        return;
    }
    let mut text = content.to_string();
    if !bot_id.is_empty() {
        text = text.replace(&format!("<@{bot_id}>"), "").replace(&format!("<@!{bot_id}>"), "");
    }
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }

    let app2 = app.clone();
    let token2 = token.to_string();
    let client2 = client.clone();
    let channel2 = channel.to_string();
    tokio::spawn(async move {
        let reply = match crate::run_agent_turn(&app2, text, true).await {
            Ok(r) => r,
            Err(e) => format!("error: {e}"),
        };
        send_discord(&client2, &token2, &channel2, &reply).await;
    });
}

async fn send_discord(client: &reqwest::Client, token: &str, channel: &str, text: &str) {
    let chunks = chunk_text(text, 1900);
    for chunk in chunks {
        let _ = client
            .post(format!("https://discord.com/api/v10/channels/{channel}/messages"))
            .header("Authorization", format!("Bot {token}"))
            .json(&json!({ "content": chunk }))
            .send()
            .await;
    }
}

fn chunk_text(text: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if current.chars().count() >= limit {
            out.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        out.push(current);
    }
    if out.is_empty() {
        out.push("(empty reply)".into());
    }
    out
}
