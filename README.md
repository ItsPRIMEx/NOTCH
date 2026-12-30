# NOTCH

<img src="brand/notch-logo.svg" width="104" alt="NOTCH logo">

Personal AI agent bot that lives in a notch at the top of your screen. Built with Tauri 2 (Rust) and TypeScript (Vite).

## Features

- **Notch UI** — transparent, frameless, always-on-top notch parked top-center with a hardware-notch silhouette (concave shoulders, rounded underside, pure black surface). Click to open the chat panel; Esc collapses it.
- **Status routes** — the collapsed bar reflects the status states: idle (dot + clock), working (animated wave bars), done (check), failed (cross) and quiet (moon + "Quiet until HH:MM").
- **Settings app** — separate window (opened from the notch's Settings button) with live preview and auto-save for window behavior, geometry, background/opacity/accent, bar elements, quiet hours, provider, workspace, Discord and MCP.
- **Threads** — multiple conversations, each with its own context; switch, create or delete from the Chats panel. Per-thread drafts survive switching (10 min TTL, capped at 100).
- **Quiet hours** — optional window where the bar stays calm and shows the quiet end time.
- **Agent core (Rust)** — streams chat completions from any OpenAI-compatible provider, with a tool-calling loop (configurable steps per turn, default 12). Built-in provider presets for OpenRouter, Groq, and Gemini, plus a custom base URL.
- **Tools**
  - `read_file` / `write_file` / `list_dir` — workspace file access (relative paths, escape-checked)
  - `run_shell` — shell command in the workspace (cmd.exe on Windows, 30 s timeout)
  - `web_fetch` — http/https GET (8k cap)
  - `web_search` — DuckDuckGo search (titles, URLs, snippets, up to 10 results)
  - `get_time` — local clock
  - `remember` / `recall` / `forget` — durable memory notes, injected into the system prompt
  - `read_skill` — load a `SKILL.md` skill into context
  - `mcp__<server>__<tool>` — every tool from connected MCP servers
  - **Computer use (opt-in)** — `screenshot` (see the screen), `mouse_move` / `mouse_click` / `mouse_scroll`, and `type_text` / `press_key` / `hotkey`. Off by default; each capability is only exposed to the model and only executes while its switch is enabled in Settings → General → Permissions. Turning a switch off removes the tool immediately, and Reset always restores all three to off.
- **Permissions UI** — Settings → General → Permissions has separate switches for screen vision, mouse control and keyboard control, saved to `notch.json` (`allow_screen`, `allow_mouse`, `allow_keyboard`).
- **MCP servers (stdio)** — edit the JSON list in the MCP panel (`name`, `command`, `args`, `env`, `enabled`); servers are spawned lazily, initialized per MCP JSON-RPC, and their tools are offered to the model each turn.
- **Discord connector** — bot token + enable switch in Settings. Answers DMs and `@mentions` in guild channels through the same agent (needs Message Content intent enabled in the Discord Developer Portal).
- **Workspace** — every file and shell tool is scoped to the workspace folder (default: app data `workspace/`, configurable in Settings).
- **Memory** — notes persist in `memory.json` and are always in the system prompt; the agent saves facts with `remember`.
- **Skills** — drop a folder with `SKILL.md` into the app data `skills/` directory; its description shows in the agent's prompt and `read_skill` loads the full instructions.
- **Routines** — scheduled prompts run on a timer while NOTCH is open. Manage them from the Routines panel; results land in the chat.
- **Provider settings** — base URL, API key, model, system prompt, workspace path. Persisted to `settings.json`.
- **History** — threads persisted to `threads.json` (legacy `history.json` is migrated automatically).

## Layout

| Path | Contents |
| --- | --- |
| `src/` | Frontend TypeScript and CSS (notch UI, chat, settings, routines) |
| `index.html` | Webview entry |
| `src-tauri/src/lib.rs` | Commands, state, persistence, scheduler, window placement |
| `src-tauri/src/agent.rs` | OpenAI-compatible streaming client, tool loop, system prompt |
| `src-tauri/src/tools.rs` | Tool definitions and execution (incl. web search) |
| `src-tauri/src/mcp.rs` | MCP stdio client: spawn, initialize, tools/list, tools/call |
| `src-tauri/src/discord.rs` | Discord gateway bot: heartbeat, identify, DM/@mention routing |
| `src-tauri/` | Tauri crate, window config, capabilities, icons |

## Dev

```bash
npm install
npm run tauri dev
```

## Build

```bash
npm run tauri build
```

Installers land in `src-tauri/target/release/bundle/`.

## Data

Everything lives under `%APPDATA%/com.primex.notch/` on Windows:

| File | Purpose |
| --- | --- |
| `settings.json` | Provider, key, model, system prompt, workspace |
| `notch.json` | Notch geometry, colors, behavior, quiet hours, agent step limit |
| `threads.json` | Conversation threads (active thread + messages) |
| `memory.json` | Saved memory notes |
| `routines.json` | Scheduled routines |
| `mcp.json` | MCP server definitions |
| `discord.json` | Discord bot token + enabled flag |
| `skills/<name>/SKILL.md` | Skills |
| `workspace/` | Default workspace folder |
