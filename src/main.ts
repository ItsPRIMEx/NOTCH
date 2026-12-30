import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import "./styles.css";

interface Settings {
  base_url: string;
  api_key: string;
  model: string;
  system_prompt: string;
}

interface StoredMessage {
  role: "user" | "assistant";
  content: string;
}

const WIDTH = 420;
const COLLAPSED_H = 52;
const EXPANDED_H = 600;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const notch = $<HTMLElement>("notch");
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
const close_settings = $<HTMLButtonElement>("close-settings");
const save_settings = $<HTMLButtonElement>("save-settings");

let history: StoredMessage[] = [];
let streaming: HTMLElement | null = null;
let busy = false;

async function resize(height: number): Promise<void> {
  try {
    await getCurrentWindow().setSize(new LogicalSize(WIDTH, height));
  } catch {
    /* window resize unavailable outside Tauri */
  }
}

function set_open(open: boolean): void {
  notch.dataset.open = String(open);
  pill.setAttribute("aria-expanded", String(open));
  void resize(open ? EXPANDED_H : COLLAPSED_H);
  if (open) {
    settings_el.hidden = true;
    $<HTMLElement>("panel").style.display = "";
    input.focus();
  }
}

function show_settings(): void {
  $<HTMLElement>("panel").style.display = "none";
  settings_el.hidden = false;
  invoke<Settings>("get_settings").then((s) => {
    const provider = provider_for_base(s.base_url);
    apply_provider(provider, true);
    set_base.value = s.base_url;
    set_key.value = s.api_key;
    set_model.value = s.model;
    set_prompt.value = s.system_prompt;
  });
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
}

function scroll_bottom(): void {
  chat.scrollTop = chat.scrollHeight;
}

function set_status(text: string): void {
  status_el.hidden = !text;
  status_el.textContent = text;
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
  await listen<string>("agent:done", (event) => {
    if (streaming) {
      streaming.classList.remove("streaming");
      streaming.textContent = event.payload;
      streaming = null;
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
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (!settings_el.hidden) {
        settings_el.hidden = true;
        $<HTMLElement>("panel").style.display = "";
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
    settings_el.hidden = true;
    $<HTMLElement>("panel").style.display = "";
    input.focus();
  });
  save_settings.addEventListener("click", async () => {
    const settings: Settings = {
      base_url: set_base.value.trim(),
      api_key: set_key.value.trim(),
      model: set_model.value.trim(),
      system_prompt: set_prompt.value.trim(),
    };
    await invoke("save_settings", { settings });
    settings_el.hidden = true;
    $<HTMLElement>("panel").style.display = "";
    input.focus();
  });
}

void init();
