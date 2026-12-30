mod agent;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub system_prompt: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".into(),
            api_key: String::new(),
            model: "openrouter/auto".into(),
            system_prompt: "You are NOTCH, a concise, capable personal AI agent. Use tools when they help. Keep answers tight and useful.".into(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
}

pub struct AppState {
    data_dir: PathBuf,
    settings: Mutex<Settings>,
    history: Mutex<Vec<StoredMessage>>,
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

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
fn save_settings(state: State<AppState>, settings: Settings) -> Result<(), String> {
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
fn send_message(app: AppHandle, state: State<AppState>, text: String) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err("empty message".into());
    }
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("NOTCH is already thinking".into());
    }
    let settings = state.settings.lock().unwrap().clone();
    let history = state.history.lock().unwrap().clone();

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut turn_history = history;
        turn_history.push(StoredMessage {
            role: "user".into(),
            content: trimmed.clone(),
        });
        let result = agent::run_turn(&app_handle, &settings, &turn_history).await;
        let st = app_handle.state::<AppState>();
        match result {
            Ok(reply) => {
                {
                    let mut h = st.history.lock().unwrap();
                    h.push(StoredMessage {
                        role: "user".into(),
                        content: trimmed.clone(),
                    });
                    h.push(StoredMessage {
                        role: "assistant".into(),
                        content: reply.clone(),
                    });
                    let _ = save_json(&st.data_dir, "history.json", &*h);
                }
                st.busy.store(false, Ordering::SeqCst);
                let _ = app_handle.emit("agent:done", reply);
            }
            Err(err) => {
                st.busy.store(false, Ordering::SeqCst);
                let _ = app_handle.emit("agent:error", err);
            }
        }
    });
    Ok(())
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
            let settings = load_json::<Settings>(&data_dir, "settings.json").unwrap_or_default();
            let history = load_json::<Vec<StoredMessage>>(&data_dir, "history.json").unwrap_or_default();
            app.manage(AppState {
                data_dir,
                settings: Mutex::new(settings),
                history: Mutex::new(history),
                busy: AtomicBool::new(false),
            });

            if let Some(window) = app.get_webview_window("notch") {
                center_top(&window);
                let _ = window.show();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            get_history,
            clear_history,
            send_message
        ])
        .run(tauri::generate_context!())
        .expect("error while running NOTCH");
}
