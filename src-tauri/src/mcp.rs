use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex as AsyncMutex};

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

#[cfg(windows)]
fn quote_win(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".into();
    }
    if s.contains(' ') || s.contains('\t') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn build_command(cfg: &McpServerConfig) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut line = quote_win(&cfg.command);
        for arg in &cfg.args {
            line.push(' ');
            line.push_str(&quote_win(arg));
        }
        let mut c = Command::new("cmd");
        c.arg("/C");
        c.as_std_mut().raw_arg(line);
        for (k, v) in &cfg.env {
            c.env(k, v);
        }
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(&cfg.command);
        c.args(&cfg.args);
        for (k, v) in &cfg.env {
            c.env(k, v);
        }
        c
    }
}

pub struct McpConn {
    stdin: AsyncMutex<ChildStdin>,
    pending: AsyncMutex<HashMap<u64, oneshot::Sender<Value>>>,
    next_id: AtomicU64,
    _child: AsyncMutex<Child>,
}

impl McpConn {
    async fn write(&self, msg: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .lock()
            .await
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("mcp write failed: {e}"))
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(e) = self.write(&msg).await {
            self.pending.lock().await.remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(Duration::from_secs(45), rx).await {
            Ok(Ok(v)) => {
                if let Some(err) = v.get("error") {
                    Err(format!("mcp error: {err}"))
                } else {
                    Ok(v.get("result").cloned().unwrap_or(Value::Null))
                }
            }
            Ok(Err(_)) => Err("mcp server closed the connection".into()),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(format!("mcp `{method}` timed out"))
            }
        }
    }
}

#[derive(Default)]
pub struct McpManager {
    connections: AsyncMutex<HashMap<String, Arc<McpConn>>>,
    tool_map: AsyncMutex<HashMap<String, (String, String)>>,
}

impl McpManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn drop_all(&self) {
        self.connections.lock().await.clear();
        self.tool_map.lock().await.clear();
    }

    async fn connect(&self, cfg: &McpServerConfig) -> Result<Arc<McpConn>, String> {
        let mut conns = self.connections.lock().await;
        if let Some(existing) = conns.get(&cfg.name) {
            return Ok(existing.clone());
        }
        let mut cmd = build_command(cfg);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn `{}`: {e}", cfg.command))?;
        let stdin = child.stdin.take().ok_or("mcp: no stdin")?;
        let stdout = child.stdout.take().ok_or("mcp: no stdout")?;

        let conn = Arc::new(McpConn {
            stdin: AsyncMutex::new(stdin),
            pending: AsyncMutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            _child: AsyncMutex::new(child),
        });

        let reader_conn = conn.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(id) = value.get("id").and_then(|x| x.as_u64()) {
                    let tx = reader_conn.pending.lock().await.remove(&id);
                    if let Some(tx) = tx {
                        let _ = tx.send(value);
                    }
                }
            }
        });

        let init = conn
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "notch", "version": "0.3.0" }
                }),
            )
            .await
            .map_err(|e| format!("{}: {e}", cfg.name))?;
        let _ = init;
        conn.notify("notifications/initialized", json!({}))
            .await
            .map_err(|e| format!("{}: {e}", cfg.name))?;

        conns.insert(cfg.name.clone(), conn.clone());
        Ok(conn)
    }

    /// Connect every enabled server, list its tools, and return OpenAI-style definitions.
    pub async fn collect_tools(&self, configs: &[McpServerConfig]) -> (Vec<Value>, Vec<String>) {
        let mut defs = Vec::new();
        let mut errors = Vec::new();
        let mut map = self.tool_map.lock().await;
        map.clear();

        for cfg in configs.iter().filter(|c| c.enabled) {
            let conn = match self.connect(cfg).await {
                Ok(c) => c,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            match conn.request("tools/list", json!({})).await {
                Ok(result) => {
                    let tools = result
                        .get("tools")
                        .and_then(|x| x.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for tool in tools {
                        let Some(original) = tool.get("name").and_then(|x| x.as_str()) else {
                            continue;
                        };
                        let exposed = format!("mcp__{}__{}", sanitize(&cfg.name), sanitize(original));
                        let mut desc = tool
                            .get("description")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        desc = format!("[MCP {}] {}", cfg.name, desc);
                        let schema = tool
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type":"object","properties":{}}));
                        map.insert(exposed.clone(), (cfg.name.clone(), original.to_string()));
                        defs.push(json!({
                            "type": "function",
                            "function": {
                                "name": exposed,
                                "description": desc,
                                "parameters": schema
                            }
                        }));
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", cfg.name)),
            }
        }
        (defs, errors)
    }

    pub async fn call_tool(&self, exposed: &str, raw_args: &str) -> String {
        let mapping = self.tool_map.lock().await.get(exposed).cloned();
        let Some((server, original)) = mapping else {
            return format!("error: unknown mcp tool {exposed}");
        };
        let conn = self.connections.lock().await.get(&server).cloned();
        let Some(conn) = conn else {
            return format!("error: mcp server {server} is not connected");
        };
        let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
        match conn
            .request("tools/call", json!({ "name": original, "arguments": args }))
            .await
        {
            Ok(result) => {
                let mut out = String::new();
                if let Some(content) = result.get("content").and_then(|x| x.as_array()) {
                    for item in content {
                        match item.get("type").and_then(|x| x.as_str()) {
                            Some("text") => {
                                out.push_str(item.get("text").and_then(|x| x.as_str()).unwrap_or(""));
                                out.push('\n');
                            }
                            Some(other) => out.push_str(&format!("[{other} content]\n")),
                            None => {}
                        }
                    }
                }
                if out.trim().is_empty() {
                    out = result.to_string();
                }
                if result.get("isError").and_then(|x| x.as_bool()).unwrap_or(false) {
                    format!("error: {}", out.trim())
                } else {
                    out.trim().to_string()
                }
            }
            Err(e) => format!("mcp error: {e}"),
        }
    }
}
