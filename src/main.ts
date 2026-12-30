import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import "./styles.css";

interface Settings {
  base_url: string;
  api_key: string;
  model: string;
  system_prompt: string;
  workspace: string;
}

interface StoredMessage {
  role: "user" | "assistant";
  content: string;
}

interface Routine {
  id: string;
  name: string;
  prompt: string;
  every_minutes: number;
  enabled: boolean;
  last_run: number | null;
}

const WIDTH = 420;
const COLLAPSED_H = 46;
const EXPANDED_H = 700;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const notch = $<HTMLElement>("notch");
const shell = document.querySelector<HTMLElement>(".shell")!;

/** Abacus hardware-notch silhouette: concave shoulder curves meeting the top
 *  edge, 20px rounded underside. Values mirror NOTCH_SPACING in Abacus. */
function shell_path(w: number, h: number): string {
  const shoulder = Math.min(12, w / 4, h / 3);
  const bottom = Math.min(20, (w - 2 * shoulder) / 2, h - shoulder);
  const left = shoulder;
  const right = w - shoulder;
  const n = (v: number) => Math.round(v * 100) / 100;
  return (
    `path("M 0 0 H ${n(w)} ` +
    `C ${n(right)} 0 ${n(right)} 0 ${n(right)} ${n(shoulder)} ` +
    `V ${n(h - bottom)} Q ${n(right)} ${n(h)} ${n(right - bottom)} ${n(h)} ` +
    `H ${n(left + bottom)} Q ${n(left)} ${n(h)} ${n(left)} ${n(h - bottom)} ` +
    `V ${n(shoulder)} C ${n(left)} 0 ${n(left)} 0 0 0 Z")`
  );
}

function paint_shell(): void {
  const rect = notch.getBoundingClientRect();
  if (rect.width < 1 || rect.height < 1) return;
  notch.style.clipPath = shell_path(rect.width, rect.height);
}

new ResizeObserver(paint_shell).observe(notch);
paint_shell();
const pill = $<HTMLButtonElement>("pill");
const clock = $<HTMLElement>("clock");
const dot = $<HTMLElement>("dot");
const chat = $<HTMLElement>("chat");
const empty = $<HTMLElement>("empty");
const status_el = $<HTMLElement>("status");
const composer = $<HTMLFormElement>("composer");
const input = $<HTMLTextAreaElement>("input");
const send = $<HTMLButtonElement>("send");
const new_chat = $<HTMLButtonElement>("new-chat");
const open_settings = $<HTMLButtonElement>("open-settings");
const settings_el = $<HTMLElement>("settings");
const set_base = $<HTMLInputElement>("set-base");
const set_key = $<HTMLInputElement>("set-key");
const set_model = $<HTMLInputElement>("set-model");
const set_provider = $<HTMLSelectElement>("set-provider");
const model_list = $<HTMLDataListElement>("model-list");
const set_prompt = $<HTMLTextAreaElement>("set-prompt");

interface ProviderPreset {
  label: string;
  base_url: string;
  models: string[];
  key_hint: string;
}

const PROVIDERS: Record<string, ProviderPreset> = {
  openrouter: {
    label: "OpenRouter",
    base_url: "https://openrouter.ai/api/v1",
    models: [
      "openrouter/auto",
      "openai/gpt-4o-mini",
      "anthropic/claude-sonnet-4",
      "google/gemini-2.5-flash",
      "deepseek/deepseek-chat",
      "meta-llama/llama-3.3-70b-instruct",
    ],
    key_hint: "sk-or-v1-...",
  },
  groq: {
    label: "Groq",
    base_url: "https://api.groq.com/openai/v1",
    models: [
      "llama-3.3-70b-versatile",
      "llama-3.1-8b-instant",
      "openai/gpt-oss-120b",
      "qwen/qwen3-32b",
    ],
    key_hint: "gsk_...",
  },
  gemini: {
    label: "Gemini",
    base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
    models: ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
    key_hint: "AIza...",
  },
  custom: {
    label: "Custom",
    base_url: "",
    models: [],
    key_hint: "API key (optional for local servers)",
  },
};

function provider_for_base(base_url: string): string {
  const normalized = base_url.trim().replace(/\/+$/, "").toLowerCase();
  for (const [id, preset] of Object.entries(PROVIDERS)) {
    if (id !== "custom" && preset.base_url.toLowerCase() === normalized) return id;
  }
  return "custom";
}

function apply_provider(id: string, keep_model: boolean): void {
  const preset = PROVIDERS[id] ?? PROVIDERS.custom;
  set_provider.value = id;
  set_base.value = preset.base_url;
  set_key.placeholder = preset.key_hint;
  model_list.replaceChildren(
    ...preset.models.map((m) => {
      const option = document.createElement("option");
      option.value = m;
      return option;
    }),
  );
  if (!keep_model || !set_model.value.trim()) {
    set_model.value = preset.models[0] ?? "";
    set_model.placeholder = preset.models[0] ?? "model id";
  }
}
const set_workspace = $<HTMLInputElement>("set-workspace");
const close_settings = $<HTMLButtonElement>("close-settings");
const save_settings = $<HTMLButtonElement>("save-settings");
const routines_el = $<HTMLElement>("routines");
const routine_list = $<HTMLElement>("routine-list");
const routine_add = $<HTMLFormElement>("routine-add");
const r_name = $<HTMLInputElement>("r-name");
const r_prompt = $<HTMLTextAreaElement>("r-prompt");
const r_every = $<HTMLInputElement>("r-every");
const open_routines = $<HTMLButtonElement>("open-routines");
const close_routines = $<HTMLButtonElement>("close-routines");
const panel_el = $<HTMLElement>("panel");
const mcp_el = $<HTMLElement>("mcp");
const mcp_json = $<HTMLTextAreaElement>("mcp-json");
const mcp_status = $<HTMLElement>("mcp-status");
const open_mcp = $<HTMLButtonElement>("open-mcp");
const close_mcp = $<HTMLButtonElement>("close-mcp");
const save_mcp = $<HTMLButtonElement>("save-mcp");
const set_discord_token = $<HTMLInputElement>("set-discord-token");
const set_discord_enabled = $<HTMLInputElement>("set-discord-enabled");

interface McpServerConfig {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  enabled: boolean;
}

interface DiscordConfig {
  token: string;
  enabled: boolean;
}

let history: StoredMessage[] = [];
let routines: Routine[] = [];
let streaming: HTMLElement | null = null;
let busy = false;

async function resize(height: number): Promise<void> {
  try {
    await getCurrentWindow().setSize(new LogicalSize(WIDTH, height));
  } catch {
    /* window resize unavailable outside Tauri */
  }
}

/** Size the window to the notch's real height so rounded corners are never clipped. */
let fitting = false;
async function fit_expanded(): Promise<void> {
  if (notch.dataset.open !== "true" || fitting) return;
  fitting = true;
  try {
    await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
    const h = Math.ceil(shell.getBoundingClientRect().height + 2);
    await resize(Math.max(160, Math.min(h, 840)));
  } finally {
    fitting = false;
  }
}

function show_panel(name: "chat" | "settings" | "routines" | "mcp"): void {
  panel_el.style.display = name === "chat" ? "" : "none";
  settings_el.hidden = name !== "settings";
  routines_el.hidden = name !== "routines";
  mcp_el.hidden = name !== "mcp";
  void fit_expanded();
}

function set_mcp_status(text: string): void {
  mcp_status.hidden = !text;
  mcp_status.textContent = text;
}

async function show_mcp(): Promise<void> {
  show_panel("mcp");
  set_mcp_status("");
  const servers = await invoke<McpServerConfig[]>("get_mcp_servers");
  mcp_json.value = JSON.stringify(servers, null, 2);
}

function set_open(open: boolean): void {
  notch.dataset.open = String(open);
  pill.setAttribute("aria-expanded", String(open));
  void resize(open ? EXPANDED_H : COLLAPSED_H);
  if (open) {
    show_panel("chat");
    void fit_expanded();
    input.focus();
  }
}

function show_settings(): void {
  show_panel("settings");
  invoke<Settings>("get_settings").then((s) => {
    const provider = provider_for_base(s.base_url);
    apply_provider(provider, true);
    set_base.value = s.base_url;
    set_key.value = s.api_key;
    set_model.value = s.model;
    set_prompt.value = s.system_prompt;
    set_workspace.value = s.workspace ?? "";
  });
  invoke<DiscordConfig>("get_discord").then((d) => {
    set_discord_token.value = d.token;
    set_discord_enabled.checked = d.enabled;
  });
}

async function persist_routines(): Promise<void> {
  await invoke("save_routines", { routines });
}

function render_routines(): void {
  routine_list.replaceChildren();
  if (routines.length === 0) {
    const p = document.createElement("p");
    p.className = "hint";
    p.textContent = "No routines yet.";
    routine_list.appendChild(p);
    return;
  }
  for (const routine of routines) {
    const row = document.createElement("div");
    row.className = "routine-item";

    const toggle = document.createElement("input");
    toggle.type = "checkbox";
    toggle.checked = routine.enabled;
    toggle.title = "Enabled";
    toggle.addEventListener("change", async () => {
      routine.enabled = toggle.checked;
      await persist_routines();
    });

    const meta = document.createElement("div");
    meta.className = "routine-meta";
    const name = document.createElement("strong");
    name.textContent = routine.name;
    const sub = document.createElement("span");
    sub.textContent = `every ${routine.every_minutes} min - ${routine.prompt}`;
    meta.append(name, sub);

    const del = document.createElement("button");
    del.type = "button";
    del.className = "routine-del";
    del.textContent = "x";
    del.title = "Delete routine";
    del.addEventListener("click", async () => {
      routines = routines.filter((r) => r.id !== routine.id);
      render_routines();
      await persist_routines();
    });

    row.append(toggle, meta, del);
    routine_list.appendChild(row);
  }
}

async function show_routines(): Promise<void> {
  show_panel("routines");
  routines = await invoke<Routine[]>("get_routines");
  render_routines();
}

function render_message(msg: StoredMessage): HTMLElement {
  const bubble = document.createElement("div");
  bubble.className = `msg ${msg.role}`;
  bubble.textContent = msg.content;
  chat.appendChild(bubble);
  return bubble;
}

function refresh_empty(): void {
  empty.hidden = history.length > 0;
  void fit_expanded();
}

function scroll_bottom(): void {
  chat.scrollTop = chat.scrollHeight;
}

function set_status(text: string): void {
  status_el.hidden = !text;
  status_el.textContent = text;
  void fit_expanded();
}

function set_busy(value: boolean): void {
  busy = value;
  send.disabled = value;
  input.disabled = value;
  dot.dataset.busy = String(value);
}

function render_time(): void {
  const now = new Date();
  clock.textContent = `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}`;
}

function autogrow(): void {
  input.style.height = "auto";
  input.style.height = `${Math.min(input.scrollHeight, 120)}px`;
}

async function submit(): Promise<void> {
  const text = input.value.trim();
  if (!text || busy) return;
  input.value = "";
  autogrow();
  set_open(true);

  const settings = await invoke<Settings>("get_settings");
  if (!settings.api_key && !settings.base_url.includes("localhost") && !settings.base_url.includes("127.0.0.1")) {
    show_settings();
    input.value = text;
    return;
  }

  history.push({ role: "user", content: text });
  render_message({ role: "user", content: text });
  refresh_empty();
  set_busy(true);
  set_status("");

  streaming = document.createElement("div");
  streaming.className = "msg assistant streaming";
  streaming.textContent = "";
  chat.appendChild(streaming);
  scroll_bottom();

  try {
    await invoke("send_message", { text });
  } catch (err) {
    set_busy(false);
    streaming.remove();
    streaming = null;
    render_message({ role: "assistant", content: `error: ${String(err)}` });
  }
}

async function init(): Promise<void> {
  render_time();
  setInterval(render_time, 1_000);

  history = await invoke<StoredMessage[]>("get_history");
  for (const msg of history) render_message(msg);
  refresh_empty();

  await listen<string>("agent:delta", (event) => {
    if (!streaming) return;
    streaming.textContent += event.payload;
    scroll_bottom();
  });
  await listen<string>("agent:status", (event) => {
    set_status(event.payload);
  });
  await listen<string>("chat:user", (event) => {
    history.push({ role: "user", content: event.payload });
    render_message({ role: "user", content: event.payload });
    refresh_empty();
    scroll_bottom();
  });
  await listen<string>("agent:done", (event) => {
    if (streaming) {
      streaming.classList.remove("streaming");
      streaming.textContent = event.payload;
      streaming = null;
    } else {
      render_message({ role: "assistant", content: event.payload });
    }
    history.push({ role: "assistant", content: event.payload });
    set_busy(false);
    set_status("");
    refresh_empty();
    scroll_bottom();
  });
  await listen<string>("agent:error", (event) => {
    if (streaming) {
      streaming.remove();
      streaming = null;
    }
    render_message({ role: "assistant", content: `error: ${event.payload}` });
    set_busy(false);
    set_status("");
    scroll_bottom();
  });

  pill.addEventListener("click", () => set_open(notch.dataset.open !== "true"));
  void getCurrentWindow()
    .onFocusChanged(({ payload: focused }) => {
      if (!focused && notch.dataset.open === "true") set_open(false);
    })
    .catch(() => {});
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (!settings_el.hidden || !routines_el.hidden || !mcp_el.hidden) {
        show_panel("chat");
      } else {
        set_open(false);
      }
    }
  });

  composer.addEventListener("submit", (event) => {
    event.preventDefault();
    void submit();
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void submit();
    }
  });
  input.addEventListener("input", autogrow);

  new_chat.addEventListener("click", async () => {
    if (busy) return;
    await invoke("clear_history");
    history = [];
    chat.innerHTML = "";
    refresh_empty();
    input.focus();
  });

  set_provider.addEventListener("change", () => apply_provider(set_provider.value, false));
  set_base.addEventListener("input", () => {
    set_provider.value = provider_for_base(set_base.value);
  });

  open_settings.addEventListener("click", show_settings);
  close_settings.addEventListener("click", () => {
    show_panel("chat");
    input.focus();
  });
  save_settings.addEventListener("click", async () => {
    const settings: Settings = {
      base_url: set_base.value.trim(),
      api_key: set_key.value.trim(),
      model: set_model.value.trim(),
      system_prompt: set_prompt.value.trim(),
      workspace: set_workspace.value.trim(),
    };
    await invoke("save_settings", { settings });
    const discord: DiscordConfig = {
      token: set_discord_token.value.trim(),
      enabled: set_discord_enabled.checked,
    };
    await invoke("save_discord", { config: discord });
    show_panel("chat");
    input.focus();
  });

  open_mcp.addEventListener("click", () => void show_mcp());
  close_mcp.addEventListener("click", () => {
    show_panel("chat");
    input.focus();
  });
  save_mcp.addEventListener("click", async () => {
    try {
      const parsed = JSON.parse(mcp_json.value.trim() || "[]") as McpServerConfig[];
      if (!Array.isArray(parsed)) throw new Error("top level must be an array");
      const servers = parsed.map((s) => ({
        name: String(s.name ?? ""),
        command: String(s.command ?? ""),
        args: Array.isArray(s.args) ? s.args.map(String) : [],
        env: typeof s.env === "object" && s.env ? s.env : {},
        enabled: s.enabled !== false,
      }));
      await invoke("save_mcp_servers", { servers });
      set_mcp_status("saved");
    } catch (err) {
      set_mcp_status(`error: ${String(err)}`);
    }
  });

  open_routines.addEventListener("click", () => void show_routines());
  close_routines.addEventListener("click", () => {
    show_panel("chat");
    input.focus();
  });
  routine_add.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = r_name.value.trim();
    const prompt = r_prompt.value.trim();
    const every = Math.max(1, parseInt(r_every.value, 10) || 60);
    if (!name || !prompt) return;
    routines.push({
      id: `r${Date.now()}`,
      name,
      prompt,
      every_minutes: every,
      enabled: true,
      last_run: null,
    });
    r_name.value = "";
    r_prompt.value = "";
    render_routines();
    await persist_routines();
  });
}

void init();
