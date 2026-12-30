use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::computer::{self, ComputerPerms};
use crate::{tools, AppState, Note, Settings, StoredMessage};

pub const DEFAULT_MAX_STEPS: usize = 12;

#[derive(Clone, Default)]
struct ToolCall {
    id: String,
    name: String,
    arguments: String,
}

/// The full system prompt: user prompt + workspace + memory + skill index.
pub fn build_system_prompt(
    settings: &Settings,
    workspace: &Path,
    notes: &[Note],
    skills_dir: &Path,
    perms: &ComputerPerms,
) -> String {
    let mut out = settings.system_prompt.clone();
    out.push_str(&format!(
        "\n\nWorkspace folder: {}\nFile tools (read_file, write_file, list_dir) and run_shell operate inside the workspace; use relative paths. Web access: web_search for search queries, web_fetch for http(s) URLs.",
        workspace.display()
    ));
    if perms.screen {
        out.push_str("\nScreen vision is enabled by the user: call screenshot to see the current screen. A screenshot is attached to the conversation right after the tool returns, so only call it when you need to look (before clicking, or when the user asks what is on screen).");
    }
    if perms.mouse {
        out.push_str("\nMouse control is enabled by the user: mouse_move(x, y), mouse_click(x, y, button, clicks) and mouse_scroll work on absolute screen pixels. Take a screenshot first when you need to locate a target precisely.");
    }
    if perms.keyboard {
        out.push_str("\nKeyboard control is enabled by the user: type_text(text), press_key(key) and hotkey(keys) send real key events to the focused window. Make sure the right window has focus first.");
    }
    if !perms.screen && !perms.mouse && !perms.keyboard {
        out.push_str("\nComputer use is disabled: you cannot see the screen or control the mouse or keyboard unless the user enables permissions in Settings.");
    }
    if !notes.is_empty() {
        out.push_str("\n\n## Saved memory\nThe user's durable notes. Use remember to add, recall to search, forget to remove.\n");
        for note in notes.iter().take(80) {
            out.push_str(&format!("- [{}] {}\n", note.id, note.text));
        }
    } else {
        out.push_str("\n\n## Saved memory\n(none yet - use remember to save facts worth keeping)");
    }
    let index = tools::skill_index(skills_dir);
    if !index.is_empty() {
        out.push_str("\n\n## Skills\nCall read_skill(name) for the full instructions before using a skill.\n");
        out.push_str(&index);
    }
    out
}

/// Run one user turn: stream from the provider, execute tools, loop until a final answer.
pub async fn run_turn(
    app: &AppHandle,
    settings: &Settings,
    workspace: &Path,
    system_prompt: &str,
    history: &[StoredMessage],
    extra_tools: &[Value],
    max_steps: usize,
    perms: ComputerPerms,
) -> Result<String, String> {
    let max_steps = max_steps.clamp(1, 64);
    let mut tools = tools::tool_definitions();
    if let Some(arr) = tools.as_array_mut() {
        arr.extend(computer::tool_definitions(&perms));
        arr.extend(extra_tools.iter().cloned());
    }
    let mut messages: Vec<Value> = Vec::new();
    messages.push(json!({ "role": "system", "content": system_prompt }));
    for m in history {
        messages.push(json!({ "role": m.role, "content": m.content }));
    }

    for _ in 0..max_steps {
        let (text, calls) = stream_completion(app, settings, &messages, &tools).await?;
        if calls.is_empty() {
            return Ok(text);
        }

        let tool_calls: Vec<Value> = calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": if text.is_empty() { Value::Null } else { Value::String(text) },
            "tool_calls": tool_calls
        }));

        let mut screenshots: Vec<Value> = Vec::new();
        for call in &calls {
            let _ = app.emit("agent:status", format!("running tool: {}", call.name));
            let raw = if call.name.starts_with("mcp__") {
                let st = app.state::<AppState>();
                st.mcp.call_tool(&call.name, &call.arguments).await
            } else {
                tools::execute(app, workspace, &call.name, &call.arguments).await
            };
            // The screenshot tool returns PNG base64; keep it out of the tool
            // message text and attach it as a vision input instead.
            let output = if call.name == "screenshot" && raw.contains("\"png_base64\"") {
                match serde_json::from_str::<Value>(&raw) {
                    Ok(v) => match v.get("png_base64").and_then(|x| x.as_str()) {
                        Some(png) => {
                            let w = v.get("width").and_then(|x| x.as_u64()).unwrap_or(0);
                            let h = v.get("height").and_then(|x| x.as_u64()).unwrap_or(0);
                            screenshots.push(json!({
                                "type": "image_url",
                                "image_url": { "url": format!("data:image/png;base64,{png}") }
                            }));
                            format!(
                                "Screenshot captured ({w}x{h}). The image is attached in the next user message."
                            )
                        }
                        None => raw.clone(),
                    },
                    Err(_) => raw.clone(),
                }
            } else {
                raw.clone()
            };
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": output
            }));
        }
        if !screenshots.is_empty() {
            let mut parts = vec![json!({
                "type": "text",
                "text": "Screenshot from the screenshot tool. Use it to answer the user and to choose the next action."
            })];
            parts.extend(screenshots);
            messages.push(json!({ "role": "user", "content": parts }));
        }
        let _ = app.emit("agent:status", "");
    }

    Err(format!("agent loop stopped after {max_steps} steps"))
}

async fn stream_completion(
    app: &AppHandle,
    settings: &Settings,
    messages: &[Value],
    tools: &Value,
) -> Result<(String, Vec<ToolCall>), String> {
    let base = settings.base_url.trim_end_matches('/');
    if base.is_empty() {
        return Err("provider base URL is empty - open Settings".into());
    }
    if settings.model.trim().is_empty() {
        return Err("model is empty - open Settings".into());
    }
    let url = format!("{base}/chat/completions");
    let body = json!({
        "model": settings.model.trim(),
        "messages": messages,
        "tools": tools,
        "stream": true
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;

    let mut request = client.post(&url).json(&body);
    if !settings.api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", settings.api_key.trim()));
    }
    if base.contains("openrouter.ai") {
        request = request
            .header("HTTP-Referer", "https://github.com/ItsPRIMEx/NOTCH")
            .header("X-Title", "NOTCH");
    }

    let response = request
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let short: String = text.chars().take(500).collect();
        return Err(format!("provider returned {status}: {short}"));
    }

    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut content = String::new();
    let mut calls: BTreeMap<usize, ToolCall> = BTreeMap::new();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("stream error: {e}"))?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));

        while let Some(pos) = buffer.find('\n') {
            let line = buffer[..pos].trim_end_matches('\r').to_string();
            buffer.drain(..=pos);
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if let Some(err) = value.get("error") {
                return Err(format!("provider error: {err}"));
            }
            let Some(delta) = value.pointer("/choices/0/delta") else {
                continue;
            };
            if let Some(piece) = delta.get("content").and_then(|x| x.as_str()) {
                if !piece.is_empty() {
                    content.push_str(piece);
                    let _ = app.emit("agent:delta", piece);
                }
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(|x| x.as_array()) {
                for item in tool_calls {
                    let idx = item.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                    let entry = calls.entry(idx).or_default();
                    if let Some(id) = item.get("id").and_then(|x| x.as_str()) {
                        if !id.is_empty() {
                            entry.id = id.to_string();
                        }
                    }
                    if let Some(function) = item.get("function") {
                        if let Some(name) = function.get("name").and_then(|x| x.as_str()) {
                            entry.name.push_str(name);
                        }
                        if let Some(args) = function.get("arguments").and_then(|x| x.as_str()) {
                            entry.arguments.push_str(args);
                        }
                    }
                }
            }
        }
    }

    let mut finished: Vec<ToolCall> = calls
        .into_values()
        .filter(|c| !c.name.is_empty())
        .collect();
    for (i, call) in finished.iter_mut().enumerate() {
        if call.id.is_empty() {
            call.id = format!("call_{i}");
        }
    }
    Ok((content, finished))
}
