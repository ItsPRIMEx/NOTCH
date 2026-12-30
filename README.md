# NOTCH

Personal AI agent bot that lives in a notch at the top of your screen. Built with Tauri 2 (Rust) and TypeScript (Vite).

## Features

- **Notch UI** — transparent, frameless, always-on-top pill parked top-center. Click to open the chat panel; Esc collapses it.
- **Agent core (Rust)** — streams chat completions from any OpenAI-compatible provider (`/chat/completions`), with a tool-calling loop (up to 8 steps per turn).
- **Tools** — `get_time` (local clock) and `web_fetch` (http/https GET, truncated to 8k chars).
- **Settings** — base URL, API key, model, system prompt. Persisted to the app data dir (`settings.json`).
- **History** — conversation persisted to `history.json`; "New chat" clears it.

Works with OpenAI, OpenRouter, Groq, DeepSeek, Ollama (`http://localhost:11434/v1`), and anything else speaking the OpenAI chat-completions API.

## Layout

| Path | Contents |
| --- | --- |
| `src/` | Frontend TypeScript and CSS (notch UI, chat, settings) |
| `index.html` | Webview entry |
| `src-tauri/src/lib.rs` | Commands, state, persistence, window placement |
| `src-tauri/src/agent.rs` | OpenAI-compatible streaming client, tool loop, tools |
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

Settings and history live under `%APPDATA%/com.primex.notch/` on Windows.
