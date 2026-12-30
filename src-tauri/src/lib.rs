mod agent;
mod discord;
mod mcp;
mod tools;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use discord::DiscordConfig;
use mcp::{McpManager, McpServerConfig};

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub system_prompt: String,
    #[serde(default)]
    pub workspace: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".into(),
            api_key: String::new(),
            model: "openrouter/auto".into(),
            system_prompt: "You are NOTCH, a concise, capable personal AI agent. Use tools when they help. Keep answers tight and useful.".into(),
            workspace: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub text: String,
    pub created: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub every_minutes: u64,
    pub enabled: bool,
    #[serde(default)]
    pub last_run: Option<i64>,
}

pub struct AppState {
    data_dir: PathBuf,
    skills_dir: PathBuf,
    workspace: Mutex<PathBuf>,
    settings: Mutex<Settings>,
    history: Mutex<Vec<StoredMessage>>,
    notes: Mutex<Vec<Note>>,
    routines: Mutex<Vec<Routine>>,
    mcp_servers: Mutex<Vec<McpServerConfig>>,
    mcp: McpManager,
    discord: Mutex<DiscordConfig>,
    discord_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    busy: AtomicBool,
}

fn load_json<T: for<'de> Deserialize<'de>>(dir: &Path, name: &str) -> Option<T> {
    let raw = fs::read_to_string(dir.join(name)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    fs::write(dir.join(name), text).map_err(|e| e.to_string())
}

pub(crate) fn save_notes(state: &AppState) -> Result<(), String> {
    let notes = state.notes.lock().unwrap();
    save_json(&state.data_dir, "memory.json", &*notes)
}

fn resolve_workspace(data_dir: &Path, settings: &Settings) -> PathBuf {
    let ws = settings.workspace.trim();
    let path = if ws.is_empty() {
        data_dir.join("workspace")
    } else {
        PathBuf::from(ws)
    };
    let _ = fs::create_dir_all(&path);
    path
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
fn save_settings(state: State<AppState>, settings: Settings) -> Result<(), String> {
    let ws = resolve_workspace(&state.data_dir, &settings);
    *state.workspace.lock().unwrap() = ws;
    *state.settings.lock().unwrap() = settings.clone();
    save_json(&state.data_dir, "settings.json", &settings)
}

#[tauri::command]
fn get_history(state: State<AppState>) -> Vec<StoredMessage> {
    state.history.lock().unwrap().clone()
}

#[tauri::command]
fn clear_history(state: State<AppState>) -> Result<(), String> {
    state.history.lock().unwrap().clear();
    save_json(&state.data_dir, "history.json", &Vec::<StoredMessage>::new())
}

#[tauri::command]
fn get_routines(state: State<AppState>) -> Vec<Routine> {
    state.routines.lock().unwrap().clone()
}

#[tauri::command]
fn save_routines(state: State<AppState>, routines: Vec<Routine>) -> Result<(), String> {
    *state.routines.lock().unwrap() = routines.clone();
    save_json(&state.data_dir, "routines.json", &routines)
}

#[tauri::command]
fn get_mcp_servers(state: State<AppState>) -> Vec<McpServerConfig> {
    state.mcp_servers.lock().unwrap().clone()
}

#[tauri::command]
async fn save_mcp_servers(state: State<'_, AppState>, servers: Vec<McpServerConfig>) -> Result<(), String> {
    for s in &servers {
        if s.name.trim().is_empty() || s.command.trim().is_empty() {
            return Err("every MCP server needs a name and a command".into());
        }
    }
    *state.mcp_servers.lock().unwrap() = servers.clone();
    save_json(&state.data_dir, "mcp.json", &servers)?;
    state.mcp.drop_all().await;
    Ok(())
}

#[tauri::command]
fn get_discord(state: State<AppState>) -> DiscordConfig {
    state.discord.lock().unwrap().clone()
}

#[tauri::command]
fn save_discord(app: AppHandle, state: State<AppState>, config: DiscordConfig) -> Result<(), String> {
    *state.discord.lock().unwrap() = config.clone();
    save_json(&state.data_dir, "discord.json", &config)?;

    let mut slot = state.discord_task.lock().unwrap();
    if let Some(handle) = slot.take() {
        handle.abort();
    }
    if config.enabled && !config.token.trim().is_empty() {
        let token = config.token.trim().to_string();
        let app2 = app.clone();
        *slot = Some(tauri::async_runtime::spawn(async move {
            discord::run_gateway(app2, token).await;
        }));
    }
    Ok(())
}

/// Run one full agent turn against shared state: guards busy, gathers MCP tools,
/// streams events, persists history. Returns the assistant reply.
pub(crate) async fn run_agent_turn(app: &AppHandle, user_text: String, announce_user: bool) -> Result<String, String> {
    let text = user_text.trim().to_string();
    if text.is_empty() {
        return Err("empty message".into());
    }
    let st = app.state::<AppState>();
    if st.busy.swap(true, Ordering::SeqCst) {
        return Err("NOTCH is already thinking".into());
    }

    let settings = st.settings.lock().unwrap().clone();
    let workspace = st.workspace.lock().unwrap().clone();
    let notes = st.notes.lock().unwrap().clone();
    let mcp_configs = st.mcp_servers.lock().unwrap().clone();

    let (mcp_tools, mcp_errors) = st.mcp.collect_tools(&mcp_configs).await;
    for err in &mcp_errors {
        let _ = app.emit("agent:status", format!("mcp: {err}"));
    }

    let system_prompt = agent::build_system_prompt(&settings, &workspace, &notes, &st.skills_dir);
    let history = st.history.lock().unwrap().clone();

    if announce_user {
        let _ = app.emit("chat:user", text.clone());
    }
    let mut turn_history = history;
    turn_history.push(StoredMessage {
        role: "user".into(),
        content: text.clone(),
    });

    let result = agent::run_turn(
        app,
        &settings,
        &workspace,
        &system_prompt,
        &turn_history,
        &mcp_tools,
    )
    .await;

    match result {
        Ok(reply) => {
            {
                let mut h = st.history.lock().unwrap();
                h.push(StoredMessage {
                    role: "user".into(),
                    content: text.clone(),
                });
                h.push(StoredMessage {
                    role: "assistant".into(),
                    content: reply.clone(),
                });
                let _ = save_json(&st.data_dir, "history.json", &*h);
            }
            st.busy.store(false, Ordering::SeqCst);
            let _ = app.emit("agent:done", reply.clone());
            Ok(reply)
        }
        Err(err) => {
            st.busy.store(false, Ordering::SeqCst);
            let _ = app.emit("agent:error", err.clone());
            Err(err)
        }
    }
}

#[tauri::command]
fn send_message(app: AppHandle, text: String) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("empty message".into());
    }
    tauri::async_runtime::spawn(async move {
        let _ = run_agent_turn(&app, trimmed, false).await;
    });
    Ok(())
}

/// Background scheduler: fire enabled routines when their interval elapsed.
fn spawn_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let st = app.state::<AppState>();
            let now = chrono::Utc::now().timestamp();
            let mut due: Vec<(String, String)> = Vec::new();
            {
                let mut routines = st.routines.lock().unwrap();
                let mut changed = false;
                for r in routines.iter_mut() {
                    if !r.enabled || r.every_minutes == 0 {
                        continue;
                    }
                    let last = r.last_run.unwrap_or(0);
                    if now - last >= (r.every_minutes as i64) * 60 {
                        r.last_run = Some(now);
                        due.push((r.name.clone(), r.prompt.clone()));
                        changed = true;
                    }
                }
                if changed {
                    let snapshot = routines.clone();
                    let _ = save_json(&st.data_dir, "routines.json", &snapshot);
                }
            }
            for (name, prompt) in due {
                if st.busy.load(Ordering::SeqCst) {
                    break;
                }
                let text = format!("[routine: {name}] {prompt}");
                let _ = run_agent_turn(&app, text, true).await;
            }
        }
    });
}

/// Park the notch window at the top-center of the primary monitor.
fn center_top(window: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let size = monitor.size();
        let win = window.outer_size().unwrap_or_default();
        let x = (size.width as i32 - win.width as i32) / 2;
        let _ = window.set_position(tauri::PhysicalPosition::new(x.max(0), 0));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir().expect("app data dir");
            let _ = fs::create_dir_all(&data_dir);
            let skills_dir = data_dir.join("skills");
            let _ = fs::create_dir_all(&skills_dir);
            let settings = load_json::<Settings>(&data_dir, "settings.json").unwrap_or_default();
            let workspace = resolve_workspace(&data_dir, &settings);
            let history = load_json::<Vec<StoredMessage>>(&data_dir, "history.json").unwrap_or_default();
            let notes = load_json::<Vec<Note>>(&data_dir, "memory.json").unwrap_or_default();
            let routines = load_json::<Vec<Routine>>(&data_dir, "routines.json").unwrap_or_default();
            let mcp_servers = load_json::<Vec<McpServerConfig>>(&data_dir, "mcp.json").unwrap_or_default();
            let discord = load_json::<DiscordConfig>(&data_dir, "discord.json").unwrap_or_default();

            let discord_task = if discord.enabled && !discord.token.trim().is_empty() {
                let token = discord.token.trim().to_string();
                let app2 = app.handle().clone();
                Some(tauri::async_runtime::spawn(async move {
                    discord::run_gateway(app2, token).await;
                }))
            } else {
                None
            };

            app.manage(AppState {
                data_dir,
                skills_dir,
                workspace: Mutex::new(workspace),
                settings: Mutex::new(settings),
                history: Mutex::new(history),
                notes: Mutex::new(notes),
                routines: Mutex::new(routines),
                mcp_servers: Mutex::new(mcp_servers),
                mcp: McpManager::new(),
                discord: Mutex::new(discord),
                discord_task: Mutex::new(discord_task),
                busy: AtomicBool::new(false),
            });

            if let Some(window) = app.get_webview_window("notch") {
                center_top(&window);
                let _ = window.show();
            }
            spawn_scheduler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            get_history,
            clear_history,
            get_routines,
            save_routines,
            get_mcp_servers,
            save_mcp_servers,
            get_discord,
            save_discord,
            send_message
        ])
        .run(tauri::generate_context!())
        .expect("error while running NOTCH");
}
