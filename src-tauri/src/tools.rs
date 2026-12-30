use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::process::Command;

use crate::{save_notes, AppState, Note};

const SHELL_TIMEOUT: Duration = Duration::from_secs(30);
const FETCH_LIMIT: usize = 8_000;
const READ_LIMIT: usize = 12_000;

fn ws_limit() -> &'static str {
    "[truncated]"
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "get_time",
                "description": "Get the current local date and time on the user's machine.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_fetch",
                "description": "Fetch an http(s) URL and return its text content (truncated).",
                "parameters": {
                    "type": "object",
                    "properties": { "url": { "type": "string", "description": "Absolute http or https URL" } },
                    "required": ["url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a text file from the workspace. Path is relative to the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a text file in the workspace. Path is relative to the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List files and folders in the workspace (or a subfolder of it).",
                "parameters": {
                    "type": "object",
                    "properties": { "path": { "type": "string", "description": "Relative path, defaults to ." } }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": "Run a shell command in the workspace (cmd.exe on Windows) with a 30 second timeout. Returns exit code, stdout and stderr.",
                "parameters": {
                    "type": "object",
                    "properties": { "command": { "type": "string" } },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "web_search",
                "description": "Search the web (DuckDuckGo) and return top results with titles, URLs and snippets.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query" },
                        "max_results": { "type": "integer", "description": "How many results (1-10), default 5" }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "remember",
                "description": "Save a durable memory note about the user, their preferences, or ongoing projects. Notes persist across chats.",
                "parameters": {
                    "type": "object",
                    "properties": { "text": { "type": "string", "description": "One concise fact or preference" } },
                    "required": ["text"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "recall",
                "description": "Search saved memory notes. Omit the query to list every note.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "forget",
                "description": "Delete a saved memory note by its id.",
                "parameters": {
                    "type": "object",
                    "properties": { "id": { "type": "string" } },
                    "required": ["id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_skill",
                "description": "Read the full SKILL.md instructions for a skill listed in the system prompt.",
                "parameters": {
                    "type": "object",
                    "properties": { "name": { "type": "string" } },
                    "required": ["name"]
                }
            }
        }
    ])
}

/// Resolve a model-supplied path inside the workspace and reject escapes.
fn workspace_path(workspace: &Path, rel: &str) -> Result<PathBuf, String> {
    let candidate = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        workspace.join(rel)
    };
    let mut out = PathBuf::new();
    for comp in candidate.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    let base = normalize(workspace);
    if !out.starts_with(&base) {
        return Err(format!("path escapes workspace: {rel}"));
    }
    Ok(out)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let cut: String = text.chars().take(limit).collect();
    format!("{cut}\n{}", ws_limit())
}

/// `- name: description` lines for every skill folder with a SKILL.md.
pub fn skill_index(skills_dir: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(skills_dir) else {
        return String::new();
    };
    let mut lines = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let md = dir.join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&md) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        lines.push(format!("- {name}: {}", skill_description(&text)));
    }
    lines.sort();
    lines.join("\n")
}

fn skill_description(text: &str) -> String {
    let mut lines = text.lines();
    if let Some(first) = lines.next() {
        if first.trim() == "---" {
            for line in lines.by_ref() {
                let t = line.trim();
                if t == "---" {
                    break;
                }
                if let Some(d) = t.strip_prefix("description:") {
                    return d.trim().trim_matches('"').chars().take(160).collect();
                }
            }
        }
    }
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t == "---" {
            continue;
        }
        return t.chars().take(160).collect();
    }
    "(no description)".into()
}

pub async fn execute(app: &AppHandle, workspace: &Path, name: &str, raw_args: &str) -> String {
    let args: Value = serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));
    let arg = |key: &str| args.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string();

    // Computer-use tools re-check the live Settings permissions on every call.
    if crate::computer::is_computer_tool(name) {
        let perms = {
            let st = app.state::<AppState>();
            let cfg = st.notch_config.lock().unwrap();
            cfg.computer_perms()
        };
        return crate::computer::execute(name, &args, &perms);
    }

    match name {
        "get_time" => chrono::Local::now()
            .format("%A, %d %B %Y %H:%M:%S %Z")
            .to_string(),
        "web_fetch" => web_fetch(&arg("url")).await,
        "web_search" => {
            let query = arg("query");
            if query.trim().is_empty() {
                return "error: missing query".into();
            }
            let count = args
                .get("max_results")
                .and_then(|x| x.as_u64())
                .unwrap_or(5)
                .clamp(1, 10) as usize;
            web_search(&query, count).await
        }
        "read_file" => {
            let path = arg("path");
            if path.is_empty() {
                return "error: missing path".into();
            }
            match workspace_path(workspace, &path) {
                Ok(full) => match std::fs::read_to_string(&full) {
                    Ok(text) => truncate(&text, READ_LIMIT),
                    Err(e) => format!("error reading {path}: {e}"),
                },
                Err(e) => e,
            }
        }
        "write_file" => {
            let path = arg("path");
            let content = arg("content");
            if path.is_empty() {
                return "error: missing path".into();
            }
            match workspace_path(workspace, &path) {
                Ok(full) => {
                    if let Some(parent) = full.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::write(&full, &content) {
                        Ok(_) => format!("wrote {} bytes to {path}", content.len()),
                        Err(e) => format!("error writing {path}: {e}"),
                    }
                }
                Err(e) => e,
            }
        }
        "list_dir" => {
            let rel = {
                let p = arg("path");
                if p.is_empty() { ".".to_string() } else { p }
            };
            match workspace_path(workspace, &rel) {
                Ok(full) => match std::fs::read_dir(&full) {
                    Ok(entries) => {
                        let mut items: Vec<(bool, String)> = entries
                            .flatten()
                            .map(|e| {
                                let is_dir = e.path().is_dir();
                                (is_dir, e.file_name().to_string_lossy().to_string())
                            })
                            .collect();
                        items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
                        let out: Vec<String> = items
                            .iter()
                            .take(200)
                            .map(|(is_dir, n)| if *is_dir { format!("{n}/") } else { n.clone() })
                            .collect();
                        if out.is_empty() { "(empty)".into() } else { out.join("\n") }
                    }
                    Err(e) => format!("error listing {rel}: {e}"),
                },
                Err(e) => e,
            }
        }
        "run_shell" => {
            let command = arg("command");
            if command.trim().is_empty() {
                return "error: missing command".into();
            }
            run_shell(workspace, &command).await
        }
        "remember" => {
            let text = arg("text").trim().to_string();
            if text.is_empty() {
                return "error: missing text".into();
            }
            let st = app.state::<AppState>();
            let id = format!("n{}", chrono::Utc::now().timestamp_millis());
            let note = Note {
                id: id.clone(),
                text: truncate(&text, 1000),
                created: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            };
            st.notes.lock().unwrap().push(note);
            let _ = save_notes(&st);
            format!("saved note {id}")
        }
        "recall" => {
            let query = arg("query").to_lowercase();
            let st = app.state::<AppState>();
            let notes = st.notes.lock().unwrap();
            let matched: Vec<String> = notes
                .iter()
                .filter(|n| query.is_empty() || n.text.to_lowercase().contains(&query))
                .take(50)
                .map(|n| format!("[{}] ({}) {}", n.id, n.created, n.text))
                .collect();
            if matched.is_empty() {
                "no matching notes".into()
            } else {
                matched.join("\n")
            }
        }
        "forget" => {
            let id = arg("id");
            let st = app.state::<AppState>();
            let removed = {
                let mut notes = st.notes.lock().unwrap();
                let before = notes.len();
                notes.retain(|n| n.id != id);
                before != notes.len()
            };
            if removed {
                let _ = save_notes(&st);
                format!("forgot {id}")
            } else {
                format!("no note with id {id}")
            }
        }
        "read_skill" => {
            let name = arg("name");
            if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
                return "error: invalid skill name".into();
            }
            let st = app.state::<AppState>();
            let md = st.skills_dir.join(&name).join("SKILL.md");
            match std::fs::read_to_string(&md) {
                Ok(text) => truncate(&text, 12_000),
                Err(e) => format!("error reading skill {name}: {e}"),
            }
        }
        other => format!("error: unknown tool {other}"),
    }
}

async fn web_fetch(url: &str) -> String {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return "error: url must be http(s)".into();
    }
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (compatible; NOTCH/0.2)")
        .build()
    {
        Ok(c) => c,
        Err(e) => return format!("error: {e}"),
    };
    match client.get(url).send().await {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            format!("HTTP {status}\n{}", truncate(&text, FETCH_LIMIT))
        }
        Err(e) => format!("fetch failed: {e}"),
    }
}

fn html_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in text.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    html_entities(out.trim())
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn unwrap_ddg_url(href: &str) -> String {
    let href = html_entities(href);
    if let Some(pos) = href.find("uddg=") {
        let rest = &href[pos + 5..];
        let end = rest.find('&').unwrap_or(rest.len());
        return percent_decode(&rest[..end]);
    }
    if let Some(stripped) = href.strip_prefix("//") {
        return format!("https://{stripped}");
    }
    href
}

struct SearchHit {
    title: String,
    url: String,
    snippet: String,
}

fn parse_ddg(html: &str) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    // html.duckduckgo.com: anchors carry class="result__a", snippets class="result__snippet".
    let mut rest = html;
    while let Some(pos) = rest.find("class=\"result__a\"") {
        let after_class = &rest[pos..];
        let Some(href_pos) = after_class.find("href=\"") else { break };
        let href_rest = &after_class[href_pos + 6..];
        let Some(href_end) = href_rest.find('"') else { break };
        let url = unwrap_ddg_url(&href_rest[..href_end]);
        let Some(gt) = href_rest[href_end..].find('>') else { break };
        let title_rest = &href_rest[href_end + gt + 1..];
        let Some(title_end) = title_rest.find("</a>") else { break };
        let title = strip_tags(&title_rest[..title_end]);
        let consumed = rest.len() - title_rest.len() + title_end;
        let tail = &rest[consumed..];
        let mut snippet = String::new();
        if let Some(sp) = tail.find("class=\"result__snippet\"") {
            let snippet_region = &tail[sp..];
            if let Some(gt2) = snippet_region.find('>') {
                let body = &snippet_region[gt2 + 1..];
                if let Some(end) = body.find("</a>") {
                    snippet = strip_tags(&body[..end]);
                }
            }
        }
        if !url.is_empty() {
            hits.push(SearchHit { title, url, snippet });
        }
        rest = &rest[consumed..];
    }
    if hits.is_empty() {
        // lite.duckduckgo.com: links carry class="result-link", snippets class="result-snippet".
        let mut rest = html;
        while let Some(pos) = rest.find("class=\"result-link\"") {
            let before = &rest[..pos];
            let anchor_start = before.rfind("<a ").unwrap_or(0);
            let anchor = &rest[anchor_start..];
            let Some(href_pos) = anchor.find("href=\"") else { break };
            let href_rest = &anchor[href_pos + 6..];
            let Some(href_end) = href_rest.find('"') else { break };
            let url = unwrap_ddg_url(&href_rest[..href_end]);
            let Some(gt) = href_rest[href_end..].find('>') else { break };
            let title_rest = &href_rest[href_end + gt + 1..];
            let Some(title_end) = title_rest.find("</a>") else { break };
            let title = strip_tags(&title_rest[..title_end]);
            let consumed = rest.len() - title_rest.len() + title_end;
            let tail = &rest[consumed..];
            let mut snippet = String::new();
            if let Some(sp) = tail.find("class=\"result-snippet\"") {
                let region = &tail[sp..];
                if let Some(gt2) = region.find('>') {
                    let body = &region[gt2 + 1..];
                    if let Some(end) = body.find("</td>") {
                        snippet = strip_tags(&body[..end]);
                    }
                }
            }
            if !url.is_empty() {
                hits.push(SearchHit { title, url, snippet });
            }
            rest = &rest[consumed..];
        }
    }
    hits
}

async fn web_search(query: &str, max_results: usize) -> String {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
        .build()
    {
        Ok(c) => c,
        Err(e) => return format!("error: {e}"),
    };
    let mut hits = Vec::new();
    for endpoint in [
        "https://html.duckduckgo.com/html/",
        "https://lite.duckduckgo.com/lite/",
    ] {
        match client.get(endpoint).query(&[("q", query)]).send().await {
            Ok(resp) => {
                let html = resp.text().await.unwrap_or_default();
                hits = parse_ddg(&html);
                if !hits.is_empty() {
                    break;
                }
            }
            Err(_) => continue,
        }
    }
    if hits.is_empty() {
        return format!("no results for: {query}");
    }
    hits.into_iter()
        .take(max_results)
        .enumerate()
        .map(|(i, h)| format!("{}. {}\n   {}\n   {}", i + 1, h.title, h.url, h.snippet))
        .collect::<Vec<_>>()
        .join("\n")
}

async fn run_shell(workspace: &Path, command: &str) -> String {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/D", "/S", "/C", command]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(workspace)
        .stdin(Stdio::null())
        .kill_on_drop(true);

    match tokio::time::timeout(SHELL_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => {
            let mut s = String::new();
            s.push_str(&String::from_utf8_lossy(&out.stdout));
            if !out.stderr.is_empty() {
                s.push_str("\n[stderr]\n");
                s.push_str(&String::from_utf8_lossy(&out.stderr));
            }
            format!(
                "exit: {}\n{}",
                out.status.code().unwrap_or(-1),
                truncate(&s, 8_000)
            )
        }
        Ok(Err(e)) => format!("shell error: {e}"),
        Err(_) => "shell timed out after 30s (process killed)".into(),
    }
}
