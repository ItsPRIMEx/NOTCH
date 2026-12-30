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

const DEFAULT_CONFIG: NotchConfig = {
  always_on_top: true,
  collapse_on_blur: true,
  collapsed_width: 264,
  expanded_width: 360,
  bar_height: 46,
  bottom_radius: 20,
  shoulder: 12,
  background: "#000000",
  opacity: 1,
  accent: "#4ade80",
  show_clock: true,
  show_status_dot: true,
  hover_mascot: true,
  show_shadow: true,
  max_steps: 12,
  quiet_enabled: false,
  quiet_start: "22:00",
  quiet_end: "07:00",
  allow_screen: false,
  allow_mouse: false,
  allow_keyboard: false,
};

let config: NotchConfig = { ...DEFAULT_CONFIG };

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

const WINDOW_W = 420;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const notch = $<HTMLElement>("notch");
const shell = document.querySelector<HTMLElement>(".shell")!;

function hex_to_rgb(hex: string): [number, number, number] {
  const c = hex.replace("#", "");
  const full = c.length === 3 ? c.split("").map((ch) => ch + ch).join("") : c;
  const n = parseInt(full, 16);
  if (Number.isNaN(n)) return [0, 0, 0];
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** Hardware-notch silhouette: concave shoulder curves meeting the top
 *  edge, rounded underside. Shoulder and radius come from NotchConfig. */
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

function paint_shell(): void {
  const rect = notch.getBoundingClientRect();
  if (rect.width < 1 || rect.height < 1) return;
  notch.style.clipPath = shell_path(rect.width, rect.height, config.shoulder, config.bottom_radius);
}

new ResizeObserver(paint_shell).observe(notch);
paint_shell();

function apply_config(next: NotchConfig): void {
  config = next;
  const root = document.documentElement.style;
  const [br, bg, bb] = hex_to_rgb(next.background);
  const [ar, ag, ab] = hex_to_rgb(next.accent);
  root.setProperty("--notch-bg", `rgba(${br}, ${bg}, ${bb}, ${next.opacity})`);
  root.setProperty("--accent", next.accent);
  root.setProperty("--accent-rgb", `${ar}, ${ag}, ${ab}`);
  root.setProperty("--collapsed-w", `${next.collapsed_width}px`);
  root.setProperty("--expanded-w", `${next.expanded_width}px`);
  root.setProperty("--bar-h", `${next.bar_height}px`);
  notch.classList.toggle("hide-clock", !next.show_clock);
  notch.classList.toggle("hide-dot", !next.show_status_dot);
  notch.classList.toggle("no-mascot-hover", !next.hover_mascot);
  shell.classList.toggle("no-shadow", !next.show_shadow);
  paint_shell();
  if (route === "idle" || route === "quiet") {
    present(quiet_end_now() ? "quiet" : "idle");
  }
  if (notch.dataset.open === "true") {
    void fit_expanded();
  } else {
    void resize(next.bar_height);
  }
}

const pill = $<HTMLButtonElement>("pill");
const clock = $<HTMLElement>("clock");
const dot = $<HTMLElement>("dot");
const state_el = $<HTMLElement>("state");
const state_label = $<HTMLElement>("state-label");
const chat = $<HTMLElement>("chat");
const empty = $<HTMLElement>("empty");
const status_el = $<HTMLElement>("status");
const composer = $<HTMLFormElement>("composer");
const input = $<HTMLTextAreaElement>("input");
const send = $<HTMLButtonElement>("send");
const open_settings = $<HTMLButtonElement>("open-settings");
const threads_el = $<HTMLElement>("threads");
const thread_list = $<HTMLElement>("thread-list");
const thread_new = $<HTMLButtonElement>("thread-new");
const open_threads = $<HTMLButtonElement>("open-threads");
const close_threads = $<HTMLButtonElement>("close-threads");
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

interface McpServerConfig {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  enabled: boolean;
}

interface ThreadMeta {
  id: string;
  title: string;
  updated: number;
  count: number;
  active: boolean;
}

interface DraftEntry {
  text: string;
  at: number;
}

const DRAFTS_KEY = "notch:drafts";
const DRAFT_TTL = 600_000;
const DRAFT_LIMIT = 100;

let history: StoredMessage[] = [];
let routines: Routine[] = [];
let streaming: HTMLElement | null = null;
let busy = false;
let threads: ThreadMeta[] = [];
let active_thread = "";

type Route = "idle" | "working" | "done" | "failed" | "quiet";
let route: Route = "idle";
let route_timer: number | undefined;

function minutes_of(hhmm: string): number {
  const [h, m] = hhmm.split(":").map((v) => parseInt(v, 10));
  return (Number.isFinite(h) ? h : 0) * 60 + (Number.isFinite(m) ? m : 0);
}

/** Quiet hours: returns the end label while currently quiet. */
function quiet_end_now(): string | null {
  if (!config.quiet_enabled) return null;
  const start = minutes_of(config.quiet_start);
  const end = minutes_of(config.quiet_end);
  if (start === end) return null;
  const now = new Date();
  const cur = now.getHours() * 60 + now.getMinutes();
  const quiet = start < end ? cur >= start && cur < end : cur >= start || cur < end;
  return quiet ? config.quiet_end : null;
}

/** Status routes: idle | working | done | failed | quiet. */
function present(next: Route, hold_ms?: number): void {
  if (route_timer !== undefined) {
    window.clearTimeout(route_timer);
    route_timer = undefined;
  }
  route = next;
  notch.dataset.route = next;
  state_el.dataset.state = next;
  state_label.textContent =
    next === "working"
      ? "Working"
      : next === "done"
        ? "Done"
        : next === "failed"
          ? "Failed"
          : next === "quiet"
            ? `Quiet until ${quiet_end_now() ?? config.quiet_end}`
            : "";
  if (hold_ms !== undefined) {
    route_timer = window.setTimeout(() => {
      route_timer = undefined;
      present(quiet_end_now() ? "quiet" : "idle");
    }, hold_ms);
  }
}

/** Per-thread drafts (per-thread drafts): 10 min TTL, capped at 100. */
function load_drafts(): Record<string, DraftEntry> {
  try {
    const raw = localStorage.getItem(DRAFTS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, DraftEntry>) : {};
  } catch {
    return {};
  }
}

function save_draft(id: string, text: string): void {
  if (!id) return;
  const drafts = load_drafts();
  const now = Date.now();
  for (const [key, entry] of Object.entries(drafts)) {
    if (now - entry.at >= DRAFT_TTL) delete drafts[key];
  }
  if (text.trim()) drafts[id] = { text, at: now };
  else delete drafts[id];
  while (Object.keys(drafts).length > DRAFT_LIMIT) {
    const oldest = Object.entries(drafts).sort((a, b) => a[1].at - b[1].at)[0];
    if (!oldest) break;
    delete drafts[oldest[0]];
  }
  try {
    localStorage.setItem(DRAFTS_KEY, JSON.stringify(drafts));
  } catch {
    /* storage unavailable */
  }
}

function restore_draft(id: string): void {
  const entry = id ? load_drafts()[id] : undefined;
  input.value = entry && Date.now() - entry.at < DRAFT_TTL ? entry.text : "";
  autogrow();
}

function format_thread_time(ts: number): string {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  const now = new Date();
  if (d.toDateString() === now.toDateString()) {
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  }
  return `${d.getMonth() + 1}/${d.getDate()}`;
}

function render_threads(): void {
  thread_list.replaceChildren();
  if (threads.length === 0) {
    const p = document.createElement("p");
    p.className = "hint";
    p.textContent = "No threads yet.";
    thread_list.appendChild(p);
    return;
  }
  for (const thread of threads) {
    const row = document.createElement("div");
    row.className = `thread-item${thread.active ? " active" : ""}`;

    const meta = document.createElement("div");
    meta.className = "thread-meta";
    const title = document.createElement("strong");
    title.textContent = thread.title || "New chat";
    const sub = document.createElement("span");
    sub.textContent = `${thread.count} msg · ${format_thread_time(thread.updated)}`;
    meta.append(title, sub);

    const del = document.createElement("button");
    del.type = "button";
    del.className = "thread-del";
    del.textContent = "×";
    del.title = "Delete thread";
    del.addEventListener("click", (event) => {
      event.stopPropagation();
      void remove_thread(thread.id);
    });

    row.addEventListener("click", () => void open_thread(thread.id));
    row.append(meta, del);
    thread_list.appendChild(row);
  }
}

async function refresh_threads(): Promise<void> {
  threads = await invoke<ThreadMeta[]>("get_threads");
  const active = threads.find((t) => t.active);
  if (active) active_thread = active.id;
  if (!threads_el.hidden) render_threads();
}

async function show_threads(): Promise<void> {
  show_panel("threads");
  await refresh_threads();
  render_threads();
}

async function open_thread(id: string): Promise<void> {
  if (busy) return;
  if (id === active_thread) {
    show_panel("chat");
    input.focus();
    return;
  }
  save_draft(active_thread, input.value);
  history = await invoke<StoredMessage[]>("switch_thread", { id });
  active_thread = id;
  chat.replaceChildren();
  for (const msg of history) render_message(msg);
  refresh_empty();
  restore_draft(active_thread);
  show_panel("chat");
  input.focus();
}

async function create_thread(): Promise<void> {
  if (busy) return;
  save_draft(active_thread, input.value);
  const meta = await invoke<ThreadMeta>("new_thread");
  active_thread = meta.id;
  history = [];
  chat.replaceChildren();
  refresh_empty();
  restore_draft(active_thread);
  show_panel("chat");
  input.focus();
}

async function remove_thread(id: string): Promise<void> {
  if (busy) return;
  const was_active = id === active_thread;
  await invoke("delete_thread", { id });
  await refresh_threads();
  if (was_active) {
    history = await invoke<StoredMessage[]>("get_history");
    chat.replaceChildren();
    for (const msg of history) render_message(msg);
    refresh_empty();
    restore_draft(active_thread);
  }
  render_threads();
}

async function resize(height: number): Promise<void> {
  try {
    await getCurrentWindow().setSize(new LogicalSize(WINDOW_W, height));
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

function show_panel(name: "chat" | "threads" | "routines" | "mcp"): void {
  panel_el.style.display = name === "chat" ? "" : "none";
  threads_el.hidden = name !== "threads";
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
  void resize(open ? 700 : config.bar_height);
  if (open) {
    show_panel("chat");
    void fit_expanded();
    input.focus();
  }
}

function open_settings_app(): void {
  void invoke("open_settings_window").catch(() => {});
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
    set_open(false);
    open_settings_app();
    input.value = text;
    return;
  }

  save_draft(active_thread, "");
  history.push({ role: "user", content: text });
  render_message({ role: "user", content: text });
  refresh_empty();
  set_busy(true);
  present("working");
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
    present("failed", 9000);
    streaming.remove();
    streaming = null;
    render_message({ role: "assistant", content: `error: ${String(err)}` });
  }
}

async function init(): Promise<void> {
  render_time();
  setInterval(render_time, 1_000);

  [history, threads] = await Promise.all([
    invoke<StoredMessage[]>("get_history"),
    invoke<ThreadMeta[]>("get_threads"),
  ]);
  active_thread = threads.find((t) => t.active)?.id ?? threads[0]?.id ?? "";
  for (const msg of history) render_message(msg);
  refresh_empty();
  restore_draft(active_thread);

  await listen("threads:changed", () => void refresh_threads());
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
    present("done", 3500);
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
    present("failed", 9000);
    set_status("");
    scroll_bottom();
  });

  pill.addEventListener("click", () => set_open(notch.dataset.open !== "true"));
  void getCurrentWindow()
    .onFocusChanged(({ payload: focused }) => {
      if (!focused && notch.dataset.open === "true" && config.collapse_on_blur) set_open(false);
    })
    .catch(() => {});
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (!threads_el.hidden || !routines_el.hidden || !mcp_el.hidden) {
        show_panel("chat");
      } else {
        set_open(false);
      }
    }
  });

  apply_config(await invoke<NotchConfig>("get_notch_config"));
  present(quiet_end_now() ? "quiet" : "idle");
  await listen<NotchConfig>("notch:config", (event) => apply_config(event.payload));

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
  input.addEventListener("input", () => {
    autogrow();
    save_draft(active_thread, input.value);
  });

  open_threads.addEventListener("click", () => void show_threads());
  close_threads.addEventListener("click", () => {
    show_panel("chat");
    input.focus();
  });
  thread_new.addEventListener("click", () => void create_thread());

  open_settings.addEventListener("click", () => {
    set_open(false);
    open_settings_app();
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
