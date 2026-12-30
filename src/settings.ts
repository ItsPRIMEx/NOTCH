import { invoke } from "@tauri-apps/api/core";
import "./settings.css";

interface NotchConfig {
  always_on_top: boolean;
  collapse_on_blur: boolean;
  collapsed_width: number;
  expanded_width: number;
  bar_height: number;
  bottom_radius: number;
  shoulder: number;
  background: string;
  opacity: number;
  accent: string;
  show_clock: boolean;
  show_status_dot: boolean;
  hover_mascot: boolean;
  show_shadow: boolean;
  max_steps: number;
  quiet_enabled: boolean;
  quiet_start: string;
  quiet_end: string;
  allow_screen: boolean;
  allow_mouse: boolean;
  allow_keyboard: boolean;
}

interface Settings {
  base_url: string;
  api_key: string;
  model: string;
  system_prompt: string;
  workspace: string;
}

interface DiscordConfig {
  token: string;
  enabled: boolean;
}

interface McpServerConfig {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  enabled: boolean;
}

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

const DEFAULT_SETTINGS: Settings = {
  base_url: PROVIDERS.openrouter.base_url,
  api_key: "",
  model: "openrouter/auto",
  system_prompt:
    "You are NOTCH, a concise, capable personal AI agent. Use tools when they help. Keep answers tight and useful.",
  workspace: "",
};

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const TAB_META: Record<string, [string, string]> = {
  general: ["General", "Window behavior and agent limits."],
  appearance: ["Appearance", "Shape, colors and bar elements of the notch."],
  provider: ["AI Provider", "Model endpoint, key and agent persona."],
  integrations: ["Integrations", "Discord gateway and MCP servers."],
  data: ["Data & About", "Local storage, cleanup and app info."],
};

let cfg: NotchConfig;
let provider: Settings;
let discord: DiscordConfig;

/* ---------------- helpers ---------------- */

function debounce<A extends unknown[]>(
  fn: (...args: A) => Promise<void> | void,
  ms: number,
): (...args: A) => void {
  let timer: number | undefined;
  return (...args: A) => {
    if (timer !== undefined) window.clearTimeout(timer);
    set_save_state("saving");
    timer = window.setTimeout(() => {
      timer = undefined;
      void Promise.resolve(fn(...args))
        .then(() => set_save_state("saved"))
        .catch((err) => {
          set_save_state("error");
          toast(String(err), true);
        });
    }, ms);
  };
}

function set_save_state(state: "saving" | "saved" | "error"): void {
  const el = $("save-state");
  el.classList.toggle("saving", state === "saving");
  el.classList.toggle("error", state === "error");
  el.textContent =
    state === "saving" ? "Saving…" : state === "error" ? "Save failed" : "All changes saved";
}

let toast_timer: number | undefined;
function toast(text: string, is_error = false): void {
  const el = $("toast");
  el.textContent = text;
  el.classList.toggle("err", is_error);
  el.hidden = false;
  if (toast_timer !== undefined) window.clearTimeout(toast_timer);
  toast_timer = window.setTimeout(() => {
    el.hidden = true;
  }, 2400);
}

function hex_to_rgb(hex: string): [number, number, number] {
  const c = hex.replace("#", "");
  const full = c.length === 3 ? c.split("").map((ch) => ch + ch).join("") : c;
  const n = parseInt(full, 16);
  if (Number.isNaN(n)) return [0, 0, 0];
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function is_hex(value: string): boolean {
  return /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.test(value.trim());
}

function normalize_hex(value: string): string {
  const c = value.trim().toLowerCase();
  if (c.length === 4) {
    return `#${c[1]}${c[1]}${c[2]}${c[2]}${c[3]}${c[3]}`;
  }
  return c;
}

function shell_path(w: number, h: number, shoulder_px: number, bottom_px: number): string {
  const shoulder = Math.min(shoulder_px, w / 4, h / 3);
  const bottom = Math.min(bottom_px, (w - 2 * shoulder) / 2, h - shoulder);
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

/* ---------------- config form ---------------- */

function num(id: string): number {
  return Number(($<HTMLInputElement>(id)).value);
}

function checked(id: string): boolean {
  return $<HTMLInputElement>(id).checked;
}

function read_config(): NotchConfig {
  return {
    always_on_top: checked("tgl-always-on-top"),
    collapse_on_blur: checked("tgl-collapse-blur"),
    collapsed_width: num("rng-collapsed-width"),
    expanded_width: num("rng-expanded-width"),
    bar_height: num("rng-bar-height"),
    bottom_radius: num("rng-bottom-radius"),
    shoulder: num("rng-shoulder"),
    background: $<HTMLInputElement>("txt-background").value.trim() || cfg.background,
    opacity: num("rng-opacity") / 100,
    accent: $<HTMLInputElement>("txt-accent").value.trim() || cfg.accent,
    show_clock: checked("tgl-clock"),
    show_status_dot: checked("tgl-dot"),
    hover_mascot: checked("tgl-mascot"),
    show_shadow: checked("tgl-shadow"),
    max_steps: num("rng-max-steps"),
    quiet_enabled: checked("tgl-quiet-enabled"),
    quiet_start: $<HTMLInputElement>("inp-quiet-start").value || cfg.quiet_start,
    quiet_end: $<HTMLInputElement>("inp-quiet-end").value || cfg.quiet_end,
    allow_screen: checked("tgl-allow-screen"),
    allow_mouse: checked("tgl-allow-mouse"),
    allow_keyboard: checked("tgl-allow-keyboard"),
  };
}

const persist_config = debounce(async (next: NotchConfig) => {
  const saved = await invoke<NotchConfig>("save_notch_config", { config: next });
  cfg = saved;
  render_preview();
}, 180);

function write_config_to_controls(): void {
  $<HTMLInputElement>("tgl-always-on-top").checked = cfg.always_on_top;
  $<HTMLInputElement>("tgl-collapse-blur").checked = cfg.collapse_on_blur;
  $<HTMLInputElement>("rng-max-steps").value = String(cfg.max_steps);
  $("out-max-steps").textContent = String(cfg.max_steps);

  $<HTMLInputElement>("rng-collapsed-width").value = String(cfg.collapsed_width);
  $("out-collapsed-width").textContent = `${cfg.collapsed_width}px`;
  $<HTMLInputElement>("rng-expanded-width").value = String(cfg.expanded_width);
  $("out-expanded-width").textContent = `${cfg.expanded_width}px`;
  $<HTMLInputElement>("rng-bar-height").value = String(cfg.bar_height);
  $("out-bar-height").textContent = `${cfg.bar_height}px`;
  $<HTMLInputElement>("rng-shoulder").value = String(cfg.shoulder);
  $("out-shoulder").textContent = `${cfg.shoulder}px`;
  $<HTMLInputElement>("rng-bottom-radius").value = String(cfg.bottom_radius);
  $("out-bottom-radius").textContent = `${cfg.bottom_radius}px`;

  $<HTMLInputElement>("col-background").value = cfg.background;
  $<HTMLInputElement>("txt-background").value = cfg.background;
  $<HTMLInputElement>("rng-opacity").value = String(Math.round(cfg.opacity * 100));
  $("out-opacity").textContent = `${Math.round(cfg.opacity * 100)}%`;
  $<HTMLInputElement>("col-accent").value = cfg.accent;
  $<HTMLInputElement>("txt-accent").value = cfg.accent;

  $<HTMLInputElement>("tgl-clock").checked = cfg.show_clock;
  $<HTMLInputElement>("tgl-dot").checked = cfg.show_status_dot;
  $<HTMLInputElement>("tgl-mascot").checked = cfg.hover_mascot;
  $<HTMLInputElement>("tgl-shadow").checked = cfg.show_shadow;

  $<HTMLInputElement>("tgl-quiet-enabled").checked = cfg.quiet_enabled;
  $<HTMLInputElement>("inp-quiet-start").value = cfg.quiet_start;
  $<HTMLInputElement>("inp-quiet-end").value = cfg.quiet_end;

  $<HTMLInputElement>("tgl-allow-screen").checked = cfg.allow_screen;
  $<HTMLInputElement>("tgl-allow-mouse").checked = cfg.allow_mouse;
  $<HTMLInputElement>("tgl-allow-keyboard").checked = cfg.allow_keyboard;
}

function write_outputs(): void {
  $("out-max-steps").textContent = String(cfg.max_steps);
  $("out-collapsed-width").textContent = `${cfg.collapsed_width}px`;
  $("out-expanded-width").textContent = `${cfg.expanded_width}px`;
  $("out-bar-height").textContent = `${cfg.bar_height}px`;
  $("out-shoulder").textContent = `${cfg.shoulder}px`;
  $("out-bottom-radius").textContent = `${cfg.bottom_radius}px`;
  $("out-opacity").textContent = `${Math.round(cfg.opacity * 100)}%`;
}

function on_config_change(): void {
  cfg = read_config();
  write_outputs();
  render_preview();
  persist_config(cfg);
}

function sync_width_constraints(changed: "collapsed" | "expanded"): void {
  const col = $<HTMLInputElement>("rng-collapsed-width");
  const exp = $<HTMLInputElement>("rng-expanded-width");
  if (changed === "collapsed" && Number(col.value) > Number(exp.value)) {
    exp.value = col.value;
  } else if (changed === "expanded" && Number(exp.value) < Number(col.value)) {
    col.value = exp.value;
  }
}

function render_preview(): void {
  const [r, g, b] = hex_to_rgb(cfg.background);
  const bg = `rgba(${r}, ${g}, ${b}, ${cfg.opacity})`;
  const collapsed = $("pv-collapsed");
  const expanded = $("pv-expanded");

  for (const [el, w, h] of [
    [collapsed, cfg.collapsed_width, cfg.bar_height],
    [expanded, cfg.expanded_width, cfg.bar_height + 132],
  ] as const) {
    el.style.width = `${w}px`;
    el.style.height = `${h}px`;
    el.style.background = bg;
    el.style.clipPath = shell_path(w, h, cfg.shoulder, cfg.bottom_radius);
    el.style.setProperty("--pv-accent", cfg.accent);
    el.classList.toggle("hide-clock", !cfg.show_clock);
    el.classList.toggle("hide-dot", !cfg.show_status_dot);
    el.classList.toggle("no-shadow", !cfg.show_shadow);
  }

  const bar = expanded.querySelector<HTMLElement>(".pv-bar");
  if (bar) bar.style.height = `${cfg.bar_height}px`;
}

/* ---------------- provider form ---------------- */

function provider_for_base(base_url: string): string {
  const normalized = base_url.trim().replace(/\/+$/, "").toLowerCase();
  for (const [id, preset] of Object.entries(PROVIDERS)) {
    if (id !== "custom" && preset.base_url.toLowerCase() === normalized) return id;
  }
  return "custom";
}

function set_active_chip(id: string): void {
  document.querySelectorAll<HTMLButtonElement>(".chip").forEach((chip) => {
    chip.classList.toggle("active", chip.dataset.provider === id);
  });
}

function apply_preset(id: string, keep_model: boolean): void {
  const preset = PROVIDERS[id] ?? PROVIDERS.custom;
  set_active_chip(id);
  $<HTMLInputElement>("inp-base").value = preset.base_url;
  $<HTMLInputElement>("inp-key").placeholder = preset.key_hint;
  $<HTMLDataListElement>("dl-models").replaceChildren(
    ...preset.models.map((m) => {
      const option = document.createElement("option");
      option.value = m;
      return option;
    }),
  );
  const model = $<HTMLInputElement>("inp-model");
  if (!keep_model || !model.value.trim()) {
    model.value = preset.models[0] ?? "";
    model.placeholder = preset.models[0] ?? "model id";
  }
}

function read_provider(): Settings {
  return {
    base_url: $<HTMLInputElement>("inp-base").value.trim(),
    api_key: $<HTMLInputElement>("inp-key").value.trim(),
    model: $<HTMLInputElement>("inp-model").value.trim(),
    system_prompt: $<HTMLTextAreaElement>("inp-prompt").value.trim(),
    workspace: $<HTMLInputElement>("inp-workspace").value.trim(),
  };
}

const persist_provider = debounce(async (next: Settings) => {
  provider = await next;
  await invoke("save_settings", { settings: next });
}, 300);

function on_provider_change(): void {
  provider = read_provider();
  persist_provider(provider);
}

function write_provider_to_controls(s: Settings): void {
  const active = provider_for_base(s.base_url);
  apply_preset(active, true);
  $<HTMLInputElement>("inp-base").value = s.base_url;
  $<HTMLInputElement>("inp-key").value = s.api_key;
  $<HTMLInputElement>("inp-model").value = s.model;
  $<HTMLTextAreaElement>("inp-prompt").value = s.system_prompt;
  $<HTMLInputElement>("inp-workspace").value = s.workspace ?? "";
}

/* ---------------- integrations ---------------- */

const persist_discord = debounce(async (next: DiscordConfig) => {
  discord = next;
  await invoke("save_discord", { config: next });
}, 300);

function on_discord_change(): void {
  persist_discord({
    token: $<HTMLInputElement>("inp-discord-token").value.trim(),
    enabled: $<HTMLInputElement>("tgl-discord").checked,
  });
}

function set_mcp_status(text: string, kind: "ok" | "err" | "" = ""): void {
  const el = $("mcp-status");
  el.hidden = !text;
  el.textContent = text;
  el.classList.toggle("ok", kind === "ok");
  el.classList.toggle("err", kind === "err");
}

async function load_mcp(): Promise<void> {
  const servers = await invoke<McpServerConfig[]>("get_mcp_servers");
  $<HTMLTextAreaElement>("mcp-json").value = JSON.stringify(servers, null, 2);
  set_mcp_status("");
}

async function save_mcp(): Promise<void> {
  try {
    const parsed = JSON.parse($<HTMLTextAreaElement>("mcp-json").value.trim() || "[]") as McpServerConfig[];
    if (!Array.isArray(parsed)) throw new Error("top level must be a JSON array");
    const servers = parsed.map((s) => ({
      name: String(s.name ?? ""),
      command: String(s.command ?? ""),
      args: Array.isArray(s.args) ? s.args.map(String) : [],
      env: typeof s.env === "object" && s.env ? s.env : {},
      enabled: s.enabled !== false,
    }));
    await invoke("save_mcp_servers", { servers });
    set_mcp_status("Saved. Servers restart on next agent turn.", "ok");
    toast("MCP servers saved");
  } catch (err) {
    set_mcp_status(String(err), "err");
    toast(String(err), true);
  }
}

/* ---------------- data & tabs ---------------- */

async function refresh_stats(): Promise<void> {
  const [history, notes, path] = await Promise.all([
    invoke<unknown[]>("get_history"),
    invoke<unknown[]>("get_notes"),
    invoke<string>("data_dir_path"),
  ]);
  $("stat-history").textContent = String(history.length);
  $("stat-notes").textContent = String(notes.length);
  $("stat-path").textContent = path;
}

function show_tab(tab: string): void {
  document.querySelectorAll<HTMLButtonElement>(".nav-item").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === tab);
  });
  document.querySelectorAll<HTMLElement>(".panel").forEach((panel) => {
    panel.hidden = panel.dataset.panel !== tab;
  });
  const [title, sub] = TAB_META[tab] ?? TAB_META.general;
  $("tab-title").textContent = title;
  $("tab-sub").textContent = sub;
  $("scroll").scrollTop = 0;
  if (tab === "data") void refresh_stats();
  if (tab === "integrations") void load_mcp();
}

function bind_events(): void {
  // navigation
  document.querySelectorAll<HTMLButtonElement>(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => show_tab(btn.dataset.tab ?? "general"));
  });

  // config toggles / ranges / colors
  for (const id of [
    "tgl-always-on-top",
    "tgl-collapse-blur",
    "rng-max-steps",
    "rng-bar-height",
    "rng-shoulder",
    "rng-bottom-radius",
    "rng-opacity",
    "tgl-clock",
    "tgl-dot",
    "tgl-mascot",
    "tgl-shadow",
    "tgl-quiet-enabled",
    "inp-quiet-start",
    "inp-quiet-end",
    "tgl-allow-screen",
    "tgl-allow-mouse",
    "tgl-allow-keyboard",
  ]) {
    $(id).addEventListener("input", on_config_change);
    $(id).addEventListener("change", on_config_change);
  }
  for (const [range_id, changed] of [
    ["rng-collapsed-width", "collapsed"],
    ["rng-expanded-width", "expanded"],
  ] as const) {
    $(range_id).addEventListener("input", () => {
      sync_width_constraints(changed);
      on_config_change();
    });
  }
  $<HTMLInputElement>("col-background").addEventListener("input", (event) => {
    const color = (event.target as HTMLInputElement).value;
    $<HTMLInputElement>("txt-background").value = color;
    on_config_change();
  });
  $<HTMLInputElement>("txt-background").addEventListener("input", (event) => {
    const raw = (event.target as HTMLInputElement).value;
    if (!is_hex(raw)) return;
    $<HTMLInputElement>("col-background").value = normalize_hex(raw);
    on_config_change();
  });
  $<HTMLInputElement>("col-accent").addEventListener("input", (event) => {
    const color = (event.target as HTMLInputElement).value;
    $<HTMLInputElement>("txt-accent").value = color;
    on_config_change();
  });
  $<HTMLInputElement>("txt-accent").addEventListener("input", (event) => {
    const raw = (event.target as HTMLInputElement).value;
    if (!is_hex(raw)) return;
    $<HTMLInputElement>("col-accent").value = normalize_hex(raw);
    on_config_change();
  });

  $("btn-reset-config").addEventListener("click", async () => {
    if (!window.confirm("Reset notch appearance and behavior to defaults?")) return;
    cfg = await invoke<NotchConfig>("reset_notch_config");
    write_config_to_controls();
    render_preview();
    set_save_state("saved");
    toast("Appearance & behavior reset");
  });

  // provider
  document.querySelectorAll<HTMLButtonElement>(".chip").forEach((chip) => {
    chip.addEventListener("click", () => {
      apply_preset(chip.dataset.provider ?? "custom", true);
      on_provider_change();
    });
  });
  $<HTMLInputElement>("inp-base").addEventListener("input", () => {
    set_active_chip(provider_for_base($<HTMLInputElement>("inp-base").value));
    on_provider_change();
  });
  for (const id of ["inp-key", "inp-model", "inp-prompt", "inp-workspace"]) {
    $(id).addEventListener("input", on_provider_change);
  }
  $("btn-reveal-key").addEventListener("click", () => {
    const input = $<HTMLInputElement>("inp-key");
    const reveal = input.type === "password";
    input.type = reveal ? "text" : "password";
    $("btn-reveal-key").textContent = reveal ? "Hide" : "Show";
  });

  // discord
  $("tgl-discord").addEventListener("change", on_discord_change);
  $("inp-discord-token").addEventListener("input", on_discord_change);

  // mcp
  $("btn-mcp-reload").addEventListener("click", () => void load_mcp());
  $("btn-mcp-save").addEventListener("click", () => void save_mcp());

  // data
  const open_data = () => {
    void invoke("open_data_dir").catch((err) => toast(String(err), true));
  };
  $("open-data").addEventListener("click", open_data);
  $("btn-open-data2").addEventListener("click", open_data);
  $("btn-clear-history").addEventListener("click", async () => {
    if (!window.confirm("Clear all chat history?")) return;
    await invoke("clear_history");
    await refresh_stats();
    toast("Chat history cleared");
  });
  $("btn-clear-notes").addEventListener("click", async () => {
    if (!window.confirm("Clear all saved memory notes?")) return;
    await invoke("clear_notes");
    await refresh_stats();
    toast("Memory notes cleared");
  });
  $("btn-reset-all").addEventListener("click", async () => {
    if (!window.confirm("Reset all settings to defaults? History and memory are kept.")) return;
    cfg = await invoke<NotchConfig>("reset_notch_config");
    write_config_to_controls();
    render_preview();
    provider = { ...DEFAULT_SETTINGS };
    await invoke("save_settings", { settings: provider });
    write_provider_to_controls(provider);
    discord = { token: "", enabled: false };
    await invoke("save_discord", { config: discord });
    $<HTMLInputElement>("tgl-discord").checked = false;
    $<HTMLInputElement>("inp-discord-token").value = "";
    set_save_state("saved");
    toast("All settings reset");
  });

  // provider reveal/status esc etc.
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      (document.activeElement as HTMLElement | null)?.blur();
    }
  });
}

async function init(): Promise<void> {
  bind_events();
  const [config, settings, discord_cfg] = await Promise.all([
    invoke<NotchConfig>("get_notch_config"),
    invoke<Settings>("get_settings"),
    invoke<DiscordConfig>("get_discord"),
  ]);
  cfg = config;
  provider = settings;
  discord = discord_cfg;

  write_config_to_controls();
  write_provider_to_controls(settings);
  $<HTMLInputElement>("tgl-discord").checked = discord.enabled;
  $<HTMLInputElement>("inp-discord-token").value = discord.token;

  render_preview();
  await refresh_stats();
  await load_mcp();
  set_save_state("saved");
}

void init();
