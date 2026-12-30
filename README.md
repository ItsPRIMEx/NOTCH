# NOTCH

Desktop app built with Tauri 2 (Rust) and TypeScript (Vite).

## Stack

- **Shell:** Tauri 2 — a transparent, always-on-top, frameless window parked at the top-center of the primary monitor.
- **Frontend:** TypeScript + Vite, no framework.
- **Backend:** Rust (`src-tauri/`).

## Layout

| Path | Contents |
| --- | --- |
| `src/` | Frontend TypeScript and CSS |
| `index.html` | Webview entry |
| `src-tauri/` | Rust crate, window config, capabilities, icons |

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
