mod agent;
mod computer;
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

/// Everything the standalone Settings app controls about the notch itself
/// (window behavior, silhouette geometry, appearance) plus agent depth.
#[derive(Clone, Serialize, Deserialize)]
pub struct NotchConfig {
    #[serde(default = "d_true")]
    pub always_on_top: bool,
    #[serde(default = "d_true")]
    pub collapse_on_blur: bool,
    #[serde(default = "d_collapsed_width")]
    pub collapsed_width: u32,
    #[serde(default = "d_expanded_width")]
    pub expanded_width: u32,
    #[serde(default = "d_bar_height")]
    pub bar_height: u32,
    #[serde(default = "d_bottom_radius")]
    pub bottom_radius: u32,
    #[serde(default = "d_shoulder")]
    pub shoulder: u32,
    #[serde(default = "d_background")]
    pub background: String,
    #[serde(default = "d_opacity")]
    pub opacity: f64,
    #[serde(default = "d_accent")]
    pub accent: String,
    #[serde(default = "d_true")]
    pub show_clock: bool,
    #[serde(default = "d_true")]
    pub show_status_dot: bool,
    #[serde(default = "d_true")]
    pub hover_mascot: bool,
    #[serde(default = "d_true")]
    pub show_shadow: bool,
    #[serde(default = "d_max_steps")]
    pub max_steps: u32,
    #[serde(default)]
    pub quiet_enabled: bool,
    #[serde(default = "d_quiet_start")]
    pub quiet_start: String,
    #[serde(default = "d_quiet_end")]
    pub quiet_end: String,
    /// Computer-use permissions. Off unless explicitly enabled in Settings.
    #[serde(default)]
    pub allow_screen: bool,
    #[serde(default)]
    pub allow_mouse: bool,
    #[serde(default)]
    pub allow_keyboard: bool,
}

fn d_true() -> bool { true }
fn d_collapsed_width() -> u32 { 264 }
fn d_expanded_width() -> u32 { 360 }
fn d_bar_height() -> u32 { 46 }
fn d_bottom_radius() -> u32 { 20 }
fn d_shoulder() -> u32 { 12 }
fn d_background() -> String { "#000000".into() }
fn d_opacity() -> f64 { 1.0 }
fn d_accent() -> String { "#4ade80".into() }
fn d_max_steps() -> u32 { agent::DEFAULT_MAX_STEPS as u32 }
fn d_quiet_start() -> String { "22:00".into() }
fn d_quiet_end() -> String { "07:00".into() }

impl Default for NotchConfig {
    fn default() -> Self {
        Self {
            always_on_top: true,
            collapse_on_blur: true,
            collapsed_width: d_collapsed_width(),
            expanded_width: d_expanded_width(),
            bar_height: d_bar_height(),
            bottom_radius: d_bottom_radius(),
            shoulder: d_shoulder(),
            background: d_background(),
            opacity: d_opacity(),
            accent: d_accent(),
            show_clock: true,
            show_status_dot: true,
            hover_mascot: true,
            show_shadow: true,
            max_steps: d_max_steps(),
            quiet_enabled: false,
            quiet_start: d_quiet_start(),
            quiet_end: d_quiet_end(),
            allow_screen: false,
            allow_mouse: false,
            allow_keyboard: false,
        }
    }
}

impl NotchConfig {
    pub fn computer_perms(&self) -> computer::ComputerPerms {
        computer::ComputerPerms {
            screen: self.allow_screen,
            mouse: self.allow_mouse,
            keyboard: self.allow_keyboard,
        }
    }
}

fn valid_hhmm(value: &str, fallback: &str) -> String {
    let t = value.trim();
    let mut parts = t.split(':');
    let (Some(h), Some(m), None) = (parts.next(), parts.next(), parts.next()) else {
        return fallback.to_string();
    };
    match (h.parse::<u32>(), m.parse::<u32>()) {
        (Ok(h), Ok(m)) if h < 24 && m < 60 => format!("{h:02}:{m:02}"),
        _ => fallback.to_string(),
    }
}

fn valid_hex(color: &str, fallback: &str) -> String {
    let c = color.trim();
    let ok = (c.len() == 7 || c.len() == 4) && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit());
    if !ok {
        return fallback.to_string();
    }
    if c.len() == 4 {
        // #rgb -> #rrggbb
        let mut out = String::from("#");
        for ch in c[1..].chars() {
            out.push(ch);
            out.push(ch);
        }
        out
    } else {
        c.to_ascii_lowercase()
    }
}

impl NotchConfig {
    fn normalized(mut self) -> Self {
        self.collapsed_width = self.collapsed_width.clamp(150, 420);
        self.expanded_width = self.expanded_width.clamp(200, 420);
        if self.collapsed_width > self.expanded_width {
            self.collapsed_width = self.expanded_width;
        }
        self.bar_height = self.bar_height.clamp(34, 72);
        self.bottom_radius = self.bottom_radius.clamp(0, 40);
        self.shoulder = self.shoulder.clamp(0, 28);
        self.background = valid_hex(&self.background, "#000000");
        self.opacity = ((self.opacity.clamp(0.5, 1.0) * 100.0).round()) / 100.0;
        self.accent = valid_hex(&self.accent, "#4ade80");
        self.max_steps = self.max_steps.clamp(1, 64);
        self.quiet_start = valid_hhmm(&self.quiet_start, "22:00");
        self.quiet_end = valid_hhmm(&self.quiet_end, "07:00");
        self
    }
}

/// One conversation thread. Threads are listed in the notch's Chats panel.
#[derive(Clone, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
    #[serde(default)]
    pub messages: Vec<StoredMessage>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ThreadStore {
    pub active: String,
    pub threads: Vec<Thread>,
}

#[derive(Clone, Serialize)]
pub struct ThreadMeta {
    pub id: String,
    pub title: String,
    pub updated: i64,
    pub count: usize,
    pub active: bool,
}

fn thread_title(text: &str) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = clean.chars().take(42).collect();
    if clean.chars().count() > 42 {
        format!("{cut}…")
    } else if cut.is_empty() {
        "New chat".into()
    } else {
        cut
    }
}

impl ThreadStore {
    fn fresh() -> Self {
        let now = chrono::Utc::now().timestamp();
        let id = format!("t{}", chrono::Utc::now().timestamp_millis());
        Self {
            active: id.clone(),
            threads: vec![Thread {
                id,
                title: "New chat".into(),
                created: now,
                updated: now,
                messages: Vec::new(),
            }],
        }
    }

    fn ensure_active(&mut self) {
        if !self.threads.iter().any(|t| t.id == self.active) {
            if let Some(first) = self.threads.iter().max_by_key(|t| t.updated) {
                self.active = first.id.clone();
            } else {
                *self = Self::fresh();
            }
        }
    }

    fn active_thread(&self) -> Option<&Thread> {
        self.threads.iter().find(|t| t.id == self.active)
    }

    fn active_mut(&mut self) -> Option<&mut Thread> {
        let active = self.active.clone();
        self.threads.iter_mut().find(|t| t.id == active)
    }

    fn metas(&self) -> Vec<ThreadMeta> {
        let mut list: Vec<ThreadMeta> = self
            .threads
            .iter()
            .map(|t| ThreadMeta {
                id: t.id.clone(),
                title: t.title.clone(),
                updated: t.updated,
                count: t.messages.len(),
                active: t.id == self.active,
            })
            .collect();
        list.sort_by(|a, b| b.updated.cmp(&a.updated));
        list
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
    threads: Mutex<ThreadStore>,
    notes: Mutex<Vec<Note>>,
    routines: Mutex<Vec<Routine>>,
    mcp_servers: Mutex<Vec<McpServerConfig>>,
    mcp: McpManager,
    discord: Mutex<DiscordConfig>,
    discord_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    notch_config: Mutex<NotchConfig>,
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

fn apply_window_config(app: &AppHandle, config: &NotchConfig) {
    if let Some(window) = app.get_webview_window("notch") {
        let _ = window.set_always_on_top(config.always_on_top);
    }
}

#[tauri::command]
fn get_notch_config(state: State<AppState>) -> NotchConfig {
    state.notch_config.lock().unwrap().clone()
}

#[tauri::command]
fn save_notch_config(app: AppHandle, state: State<AppState>, config: NotchConfig) -> Result<NotchConfig, String> {
    let config = config.normalized();
    *state.notch_config.lock().unwrap() = config.clone();
    save_json(&state.data_dir, "notch.json", &config)?;
    apply_window_config(&app, &config);
    let _ = app.emit("notch:config", &config);
    Ok(config)
}

#[tauri::command]
fn reset_notch_config(app: AppHandle, state: State<AppState>) -> Result<NotchConfig, String> {
    let config = NotchConfig::default();
    *state.notch_config.lock().unwrap() = config.clone();
    save_json(&state.data_dir, "notch.json", &config)?;
    apply_window_config(&app, &config);
    let _ = app.emit("notch:config", &config);
    Ok(config)
}

/// Open (or focus) the standalone Settings window.
/// Must be async: sync commands run on the main thread, where building a new
/// webview would stall the event loop and leave the window stuck at about:blank.
#[tauri::command]
async fn open_settings_window(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    // In debug builds the Vite dev server holds the pages; WebviewUrl::App can
    // resolve through the tauri protocol which is only populated in release.
    // Release builds use App("settings.html") from the bundled dist.
    let dev_url = app.config().build.dev_url.clone();
    let url = if cfg!(debug_assertions) {
        match dev_url.clone().and_then(|base| base.join("settings.html").ok()) {
            Some(u) => tauri::WebviewUrl::External(u),
            None => tauri::WebviewUrl::App("settings.html".into()),
        }
    } else {
        tauri::WebviewUrl::App("settings.html".into())
    };
    tauri::WebviewWindowBuilder::new(&app, "settings", url)
        .title("NOTCH Settings")
        .inner_size(940.0, 680.0)
        .min_inner_size(760.0, 540.0)
        .resizable(true)
        .center()
        .background_color(tauri::window::Color(11, 11, 14, 255))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn open_data_dir(state: State<AppState>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&state.data_dir)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = state;
        Err("only supported on Windows".into())
    }
}

#[tauri::command]
fn get_notes(state: State<AppState>) -> Vec<Note> {
    state.notes.lock().unwrap().clone()
}

#[tauri::command]
fn clear_notes(state: State<AppState>) -> Result<(), String> {
    state.notes.lock().unwrap().clear();
    save_json(&state.data_dir, "memory.json", &Vec::<Note>::new())
}

#[tauri::command]
fn data_dir_path(state: State<AppState>) -> String {
    state.data_dir.to_string_lossy().to_string()
}

#[tauri::command]
fn get_history(state: State<AppState>) -> Vec<StoredMessage> {
    let store = state.threads.lock().unwrap();
    store
        .active_thread()
        .map(|t| t.messages.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn clear_history(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    {
        let mut store = state.threads.lock().unwrap();
        if let Some(t) = store.active_mut() {
            t.messages.clear();
            t.title = "New chat".into();
            t.updated = chrono::Utc::now().timestamp();
        }
        save_json(&state.data_dir, "threads.json", &*store)?;
    }
    let _ = app.emit("threads:changed", ());
    Ok(())
}

#[tauri::command]
fn get_threads(state: State<AppState>) -> Vec<ThreadMeta> {
    state.threads.lock().unwrap().metas()
}

#[tauri::command]
fn new_thread(app: AppHandle, state: State<AppState>) -> Result<ThreadMeta, String> {
    let now = chrono::Utc::now().timestamp();
    let id = format!("t{}", chrono::Utc::now().timestamp_millis());
    let meta = {
        let mut store = state.threads.lock().unwrap();
        store.threads.push(Thread {
            id: id.clone(),
            title: "New chat".into(),
            created: now,
            updated: now,
            messages: Vec::new(),
        });
        store.active = id.clone();
        save_json(&state.data_dir, "threads.json", &*store)?;
        ThreadMeta {
            id,
            title: "New chat".into(),
            updated: now,
            count: 0,
            active: true,
        }
    };
    let _ = app.emit("threads:changed", ());
    Ok(meta)
}

#[tauri::command]
fn switch_thread(app: AppHandle, state: State<AppState>, id: String) -> Result<Vec<StoredMessage>, String> {
    let messages = {
        let mut store = state.threads.lock().unwrap();
        let Some(thread) = store.threads.iter().find(|t| t.id == id) else {
            return Err("thread not found".into());
        };
        let messages = thread.messages.clone();
        store.active = id;
        save_json(&state.data_dir, "threads.json", &*store)?;
        messages
    };
    let _ = app.emit("threads:changed", ());
    Ok(messages)
}

#[tauri::command]
fn delete_thread(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    let active_after = {
        let mut store = state.threads.lock().unwrap();
        store.threads.retain(|t| t.id != id);
        if store.threads.is_empty() {
            *store = ThreadStore::fresh();
        }
        store.ensure_active();
        save_json(&state.data_dir, "threads.json", &*store)?;
        store.active.clone()
    };
    let _ = app.emit("threads:changed", ());
    let _ = active_after;
    Ok(())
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

    let (max_steps, perms) = {
        let cfg = st.notch_config.lock().unwrap();
        (cfg.max_steps as usize, cfg.computer_perms())
    };
    let system_prompt = agent::build_system_prompt(&settings, &workspace, &notes, &st.skills_dir, &perms);
    let history = {
        let store = st.threads.lock().unwrap();
        store
            .active_thread()
            .map(|t| t.messages.clone())
            .unwrap_or_default()
    };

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
        max_steps,
        perms,
    )
    .await;

    match result {
        Ok(reply) => {
            {
                let mut store = st.threads.lock().unwrap();
                if let Some(thread) = store.active_mut() {
                    if thread.title.trim().is_empty() || thread.title == "New chat" {
                        thread.title = thread_title(&text);
                    }
                    thread.messages.push(StoredMessage {
                        role: "user".into(),
                        content: text.clone(),
                    });
                    thread.messages.push(StoredMessage {
                        role: "assistant".into(),
                        content: reply.clone(),
                    });
                    thread.updated = chrono::Utc::now().timestamp();
                }
                let _ = save_json(&st.data_dir, "threads.json", &*store);
            }
            st.busy.store(false, Ordering::SeqCst);
            let _ = app.emit("threads:changed", ());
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
            let mut threads = load_json::<ThreadStore>(&data_dir, "threads.json").unwrap_or_else(|| {
                // One-time migration from the single-history format.
                let old = load_json::<Vec<StoredMessage>>(&data_dir, "history.json").unwrap_or_default();
                let mut store = ThreadStore::fresh();
                if !old.is_empty() {
                    if let Some(thread) = store.threads.first_mut() {
                        let first_user = old
                            .iter()
                            .find(|m| m.role == "user")
                            .map(|m| m.content.as_str())
                            .unwrap_or("");
                        thread.title = thread_title(first_user);
                        thread.messages = old;
                    }
                }
                store
            });
            threads.ensure_active();
            let notes = load_json::<Vec<Note>>(&data_dir, "memory.json").unwrap_or_default();
            let routines = load_json::<Vec<Routine>>(&data_dir, "routines.json").unwrap_or_default();
            let mcp_servers = load_json::<Vec<McpServerConfig>>(&data_dir, "mcp.json").unwrap_or_default();
            let discord = load_json::<DiscordConfig>(&data_dir, "discord.json").unwrap_or_default();
            let notch_config = load_json::<NotchConfig>(&data_dir, "notch.json")
                .unwrap_or_default()
                .normalized();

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
                threads: Mutex::new(threads),
                notes: Mutex::new(notes),
                routines: Mutex::new(routines),
                mcp_servers: Mutex::new(mcp_servers),
                mcp: McpManager::new(),
                discord: Mutex::new(discord),
                discord_task: Mutex::new(discord_task),
                notch_config: Mutex::new(notch_config.clone()),
                busy: AtomicBool::new(false),
            });

            if let Some(window) = app.get_webview_window("notch") {
                center_top(&window);
                let _ = window.set_always_on_top(notch_config.always_on_top);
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
            get_threads,
            new_thread,
            switch_thread,
            delete_thread,
            get_routines,
            save_routines,
            get_mcp_servers,
            save_mcp_servers,
            get_discord,
            save_discord,
            send_message,
            get_notch_config,
            save_notch_config,
            reset_notch_config,
            open_settings_window,
            open_data_dir,
            get_notes,
            clear_notes,
            data_dir_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running NOTCH");
}
