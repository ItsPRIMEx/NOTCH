// language: Rust, file: src-tauri/src/computer.rs, target: Windows 10/11 x64
// Screen capture (GDI BitBlt -> PNG) and mouse/keyboard injection (SendInput).
// Every entry point takes ComputerPerms and refuses when the matching Settings
// permission is off, so the tools stay inert even if a model tries to call them.

use std::ffi::c_void;
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

#[derive(Clone, Copy, Default, Debug)]
pub struct ComputerPerms {
    pub screen: bool,
    pub mouse: bool,
    pub keyboard: bool,
}

const MAX_SHOT_WIDTH: i32 = 1440;

// ---------- Win32 FFI ----------

type Hwnd = *mut c_void;
type Hdc = *mut c_void;
type Hbitmap = *mut c_void;
type Hgdiobj = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels: i32,
    y_pels: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HardwareInput {
    msg: u32,
    param_l: u16,
    param_h: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    mi: MouseInput,
    ki: KeybdInput,
    hi: HardwareInput,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    kind: u32,
    u: InputUnion,
}

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;

const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;

const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

const SRCCOPY: u32 = 0x00CC_0020;
const CAPTUREBLT: u32 = 0x4000_0000;
const HALFTONE: i32 = 4;
const DIB_RGB_COLORS: u32 = 0;

#[link(name = "user32")]
extern "system" {
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
    fn CreateCompatibleBitmap(hdc: Hdc, width: i32, height: i32) -> Hbitmap;
    fn SelectObject(hdc: Hdc, obj: Hgdiobj) -> Hgdiobj;
    fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
    fn StretchBlt(
        dst: Hdc,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: Hdc,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        rop: u32,
    ) -> i32;
    fn GetDIBits(
        hdc: Hdc,
        bmp: Hbitmap,
        start: u32,
        lines: u32,
        bits: *mut c_void,
        info: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
    fn DeleteObject(obj: Hgdiobj) -> i32;
    fn DeleteDC(hdc: Hdc) -> i32;
}

// ---------- screen capture ----------

fn capture_png() -> Result<(Vec<u8>, i32, i32, i32, i32), String> {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return Err("no screen metrics available".into());
        }
        let scale = if vw > MAX_SHOT_WIDTH {
            MAX_SHOT_WIDTH as f64 / vw as f64
        } else {
            1.0
        };
        let tw = ((vw as f64) * scale).round().max(1.0) as i32;
        let th = ((vh as f64) * scale).round().max(1.0) as i32;

        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("GetDC failed".into());
        }
        let mem = CreateCompatibleDC(screen);
        if mem.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("CreateCompatibleDC failed".into());
        }
        let bmp = CreateCompatibleBitmap(screen, tw, th);
        if bmp.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("CreateCompatibleBitmap failed".into());
        }
        let old = SelectObject(mem, bmp);
        SetStretchBltMode(mem, HALFTONE);
        let drawn = StretchBlt(
            mem,
            0,
            0,
            tw,
            th,
            screen,
            vx,
            vy,
            vw,
            vh,
            SRCCOPY | CAPTUREBLT,
        );

        let mut info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: tw,
                height: -th, // top-down rows
                planes: 1,
                bit_count: 32,
                compression: 0, // BI_RGB
                size_image: 0,
                x_pels: 0,
                y_pels: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0; 3],
        };
        let mut bgra = vec![0u8; (tw as usize) * (th as usize) * 4];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            th as u32,
            bgra.as_mut_ptr() as *mut c_void,
            &mut info,
            DIB_RGB_COLORS,
        );

        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);

        if drawn == 0 {
            return Err("StretchBlt failed to copy the screen".into());
        }
        if lines == 0 {
            return Err("GetDIBits failed to read the bitmap".into());
        }

        // BGRA -> RGB for a compact PNG.
        let mut rgb = Vec::with_capacity((tw as usize) * (th as usize) * 3);
        for px in bgra.chunks_exact(4) {
            rgb.push(px[2]);
            rgb.push(px[1]);
            rgb.push(px[0]);
        }
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, tw as u32, th as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|e| format!("png header: {e}"))?;
            writer
                .write_image_data(&rgb)
                .map_err(|e| format!("png encode: {e}"))?;
        }
        Ok((png_bytes, tw, th, vw, vh))
    }
}

fn screenshot_value(perms: &ComputerPerms) -> String {
    if !perms.screen {
        return "error: screen vision is disabled in Settings (Permissions)".into();
    }
    match capture_png() {
        Ok((png, tw, th, vw, vh)) => {
            let b64 = base64::engine::general_purpose::STANDARD.encode(png);
            json!({
                "type": "screenshot",
                "width": tw,
                "height": th,
                "source_width": vw,
                "source_height": vh,
                "png_base64": b64,
            })
            .to_string()
        }
        Err(e) => format!("error: screenshot failed: {e}"),
    }
}

// ---------- mouse ----------

fn mouse_input(flags: u32, data: i32) -> Input {
    Input {
        kind: INPUT_MOUSE,
        u: InputUnion {
            mi: MouseInput {
                dx: 0,
                dy: 0,
                mouse_data: data as u32,
                flags,
                time: 0,
                extra_info: 0,
            },
        },
    }
}

fn send(events: &[Input]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    let sent = unsafe {
        SendInput(
            events.len() as u32,
            events.as_ptr(),
            std::mem::size_of::<Input>() as i32,
        )
    };
    if sent as usize != events.len() {
        return Err(format!("SendInput inserted {sent}/{} events", events.len()));
    }
    Ok(())
}

fn move_cursor(x: i32, y: i32) -> Result<(), String> {
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    if x < vx || y < vy || x >= vx + vw || y >= vy + vh {
        return Err(format!(
            "({x}, {y}) is outside the virtual screen ({vx},{vy})..({},{})",
            vx + vw,
            vy + vh
        ));
    }
    if unsafe { SetCursorPos(x, y) } == 0 {
        return Err("SetCursorPos failed".into());
    }
    Ok(())
}

fn int_arg(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| v.as_i64())
}

fn mouse_tool(name: &str, args: &Value, perms: &ComputerPerms) -> String {
    if !perms.mouse {
        return "error: mouse control is disabled in Settings (Permissions)".into();
    }
    match name {
        "mouse_move" => {
            let (Some(x), Some(y)) = (int_arg(args, "x"), int_arg(args, "y")) else {
                return "error: mouse_move needs integer x and y".into();
            };
            match move_cursor(x as i32, y as i32) {
                Ok(()) => format!("mouse moved to ({x}, {y})"),
                Err(e) => format!("error: {e}"),
            }
        }
        "mouse_click" => {
            if let (Some(x), Some(y)) = (int_arg(args, "x"), int_arg(args, "y")) {
                if let Err(e) = move_cursor(x as i32, y as i32) {
                    return format!("error: {e}");
                }
            }
            let button = args
                .get("button")
                .and_then(|v| v.as_str())
                .unwrap_or("left")
                .to_lowercase();
            let (down, up) = match button.as_str() {
                "left" => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                other => return format!("error: unknown mouse button {other}"),
            };
            let clicks = args
                .get("clicks")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .clamp(1, 3);
            for i in 0..clicks {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(80));
                }
                if let Err(e) = send(&[mouse_input(down, 0), mouse_input(up, 0)]) {
                    return format!("error: {e}");
                }
            }
            let mut pos = Point { x: 0, y: 0 };
            unsafe {
                GetCursorPos(&mut pos);
            }
            format!(
                "{button} click x{clicks} at ({}, {})",
                pos.x, pos.y
            )
        }
        "mouse_scroll" => {
            if let (Some(x), Some(y)) = (int_arg(args, "x"), int_arg(args, "y")) {
                if let Err(e) = move_cursor(x as i32, y as i32) {
                    return format!("error: {e}");
                }
            }
            let direction = args
                .get("direction")
                .and_then(|v| v.as_str())
                .unwrap_or("down")
                .to_lowercase();
            let sign = match direction.as_str() {
                "up" => 1,
                "down" => -1,
                other => return format!("error: unknown scroll direction {other}"),
            };
            let amount = args
                .get("amount")
                .and_then(|v| v.as_i64())
                .unwrap_or(3)
                .clamp(1, 30);
            let delta = sign * amount as i32 * 120;
            match send(&[mouse_input(MOUSEEVENTF_WHEEL, delta)]) {
                Ok(()) => format!("scrolled {direction} {amount} notches"),
                Err(e) => format!("error: {e}"),
            }
        }
        other => format!("error: unknown mouse tool {other}"),
    }
}

// ---------- keyboard ----------

fn vk_for(name: &str) -> Option<u16> {
    let key = name.trim().to_lowercase();
    if key.len() == 1 {
        let ch = key.chars().next().unwrap();
        if ch.is_ascii_alphanumeric() {
            return Some(ch.to_ascii_uppercase() as u16);
        }
        return match ch {
            '-' => Some(0xBD),
            '=' => Some(0xBB),
            '[' => Some(0xDB),
            ']' => Some(0xDD),
            '\\' => Some(0xDC),
            ';' => Some(0xBA),
            '\'' => Some(0xDE),
            ',' => Some(0xBC),
            '.' => Some(0xBE),
            '/' => Some(0xBF),
            '`' => Some(0xC0),
            _ => None,
        };
    }
    let code = match key.as_str() {
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" | "bksp" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" | "menu" => 0x12,
        "win" | "lwin" | "meta" | "super" => 0x5B,
        "rwin" => 0x5C,
        "capslock" | "caps" => 0x14,
        "printscreen" | "prtsc" => 0x2C,
        _ => {
            if let Some(rest) = key.strip_prefix('f') {
                if let Ok(n) = rest.parse::<u16>() {
                    if (1..=24).contains(&n) {
                        return Some(0x70 + (n - 1));
                    }
                }
            }
            return None;
        }
    };
    Some(code)
}

fn key_input(vk: u16, up: bool) -> Input {
    Input {
        kind: INPUT_KEYBOARD,
        u: InputUnion {
            ki: KeybdInput {
                vk,
                scan: 0,
                flags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                extra_info: 0,
            },
        },
    }
}

fn keyboard_tool(name: &str, args: &Value, perms: &ComputerPerms) -> String {
    if !perms.keyboard {
        return "error: keyboard control is disabled in Settings (Permissions)".into();
    }
    match name {
        "type_text" => {
            let Some(text) = args.get("text").and_then(|v| v.as_str()) else {
                return "error: type_text needs text".into();
            };
            if text.is_empty() {
                return "error: text is empty".into();
            }
            let units: Vec<u16> = text.encode_utf16().collect();
            for chunk in units.chunks(64) {
                let mut events = Vec::with_capacity(chunk.len() * 2);
                for &unit in chunk {
                    events.push(Input {
                        kind: INPUT_KEYBOARD,
                        u: InputUnion {
                            ki: KeybdInput {
                                vk: 0,
                                scan: unit,
                                flags: KEYEVENTF_UNICODE,
                                time: 0,
                                extra_info: 0,
                            },
                        },
                    });
                    events.push(Input {
                        kind: INPUT_KEYBOARD,
                        u: InputUnion {
                            ki: KeybdInput {
                                vk: 0,
                                scan: unit,
                                flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                time: 0,
                                extra_info: 0,
                            },
                        },
                    });
                }
                if let Err(e) = send(&events) {
                    return format!("error: {e}");
                }
            }
            let chars = text.chars().count();
            format!("typed {chars} characters")
        }
        "press_key" => {
            let Some(name) = args.get("key").and_then(|v| v.as_str()) else {
                return "error: press_key needs key".into();
            };
            let Some(vk) = vk_for(name) else {
                return format!("error: unknown key {name}");
            };
            let presses = args
                .get("presses")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .clamp(1, 20);
            for i in 0..presses {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(60));
                }
                if let Err(e) = send(&[key_input(vk, false), key_input(vk, true)]) {
                    return format!("error: {e}");
                }
            }
            format!("pressed {name} x{presses}")
        }
        "hotkey" => {
            let names: Vec<String> = match args.get("keys") {
                Some(Value::Array(list)) => list
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_lowercase()))
                    .filter(|s| !s.is_empty())
                    .collect(),
                Some(Value::String(text)) => text
                    .split(['+', ','])
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect(),
                _ => return "error: hotkey needs keys (e.g. [\"ctrl\",\"c\"])".into(),
            };
            if names.is_empty() {
                return "error: hotkey needs at least one key".into();
            }
            let mut vks = Vec::with_capacity(names.len());
            for name in &names {
                match vk_for(name) {
                    Some(vk) => vks.push((name.clone(), vk)),
                    None => return format!("error: unknown key {name}"),
                }
            }
            let mut events = Vec::with_capacity(vks.len() * 2);
            for (_, vk) in &vks {
                events.push(key_input(*vk, false));
            }
            for (_, vk) in vks.iter().rev() {
                events.push(key_input(*vk, true));
            }
            if let Err(e) = send(&events) {
                return format!("error: {e}");
            }
            let label = vks
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join("+");
            format!("pressed {label}")
        }
        other => format!("error: unknown keyboard tool {other}"),
    }
}

// ---------- dispatch ----------

pub fn is_computer_tool(name: &str) -> bool {
    matches!(
        name,
        "screenshot"
            | "mouse_move"
            | "mouse_click"
            | "mouse_scroll"
            | "type_text"
            | "press_key"
            | "hotkey"
    )
}

/// Tool schema entries for whichever permissions are currently enabled.
pub fn tool_definitions(perms: &ComputerPerms) -> Vec<Value> {
    let mut out = Vec::new();
    if perms.screen {
        out.push(json!({
            "type": "function",
            "function": {
                "name": "screenshot",
                "description": "Capture the current screen and return the image so you can see it. The image is attached to the conversation after this call. Use it before clicking or whenever the user asks about something on screen.",
                "parameters": { "type": "object", "properties": {} }
            }
        }));
    }
    if perms.mouse {
        out.push(json!({
            "type": "function",
            "function": {
                "name": "mouse_move",
                "description": "Move the mouse cursor to absolute screen pixel coordinates (virtual desktop origin top-left).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "x": { "type": "integer", "description": "Absolute X pixel" },
                        "y": { "type": "integer", "description": "Absolute Y pixel" }
                    },
                    "required": ["x", "y"]
                }
            }
        }));
        out.push(json!({
            "type": "function",
            "function": {
                "name": "mouse_click",
                "description": "Click a mouse button. Optionally moves the cursor to (x, y) first.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "x": { "type": "integer", "description": "Optional absolute X pixel" },
                        "y": { "type": "integer", "description": "Optional absolute Y pixel" },
                        "button": { "type": "string", "enum": ["left", "right", "middle"] },
                        "clicks": { "type": "integer", "description": "1-3 clicks (2 = double click), default 1" }
                    }
                }
            }
        }));
        out.push(json!({
            "type": "function",
            "function": {
                "name": "mouse_scroll",
                "description": "Scroll the mouse wheel up or down. Optionally moves the cursor to (x, y) first.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "x": { "type": "integer" },
                        "y": { "type": "integer" },
                        "direction": { "type": "string", "enum": ["up", "down"] },
                        "amount": { "type": "integer", "description": "Notches (1-30), default 3" }
                    }
                }
            }
        }));
    }
    if perms.keyboard {
        out.push(json!({
            "type": "function",
            "function": {
                "name": "type_text",
                "description": "Type literal text into the focused window using unicode keyboard events.",
                "parameters": {
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"]
                }
            }
        }));
        out.push(json!({
            "type": "function",
            "function": {
                "name": "press_key",
                "description": "Press one key by name: letters, digits, enter, esc, tab, space, backspace, delete, arrows, home, end, pageup, pagedown, ctrl, shift, alt, win, f1-f24, punctuation.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "key": { "type": "string" },
                        "presses": { "type": "integer", "description": "How many times, default 1" }
                    },
                    "required": ["key"]
                }
            }
        }));
        out.push(json!({
            "type": "function",
            "function": {
                "name": "hotkey",
                "description": "Press a key combination such as [\"ctrl\",\"c\"] or \"ctrl+shift+esc\". Keys are held in order and released in reverse.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "keys": {
                            "description": "Array of key names or a string joined with +",
                            "oneOf": [
                                { "type": "array", "items": { "type": "string" } },
                                { "type": "string" }
                            ]
                        }
                    },
                    "required": ["keys"]
                }
            }
        }));
    }
    out
}

pub fn execute(name: &str, args: &Value, perms: &ComputerPerms) -> String {
    match name {
        "screenshot" => screenshot_value(perms),
        "mouse_move" | "mouse_click" | "mouse_scroll" => mouse_tool(name, args, perms),
        "type_text" | "press_key" | "hotkey" => keyboard_tool(name, args, perms),
        other => format!("error: unknown computer tool {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn names(perms: &ComputerPerms) -> Vec<String> {
        tool_definitions(perms)
            .iter()
            .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn no_permissions_exposes_no_tools_and_refuses_every_call() {
        let perms = ComputerPerms::default();
        assert!(names(&perms).is_empty());
        assert!(execute("screenshot", &json!({}), &perms).contains("screen vision is disabled"));
        assert!(execute("mouse_move", &json!({"x": 0, "y": 0}), &perms).contains("mouse control is disabled"));
        assert!(execute("mouse_click", &json!({}), &perms).contains("mouse control is disabled"));
        assert!(execute("type_text", &json!({"text": "hi"}), &perms).contains("keyboard control is disabled"));
        assert!(execute("press_key", &json!({"key": "a"}), &perms).contains("keyboard control is disabled"));
        assert!(execute("hotkey", &json!({"keys": ["ctrl", "c"]}), &perms).contains("keyboard control is disabled"));
    }

    #[test]
    fn each_permission_grants_only_its_own_tools() {
        let screen = ComputerPerms { screen: true, ..Default::default() };
        assert_eq!(names(&screen), vec!["screenshot"]);
        let mouse = ComputerPerms { mouse: true, ..Default::default() };
        assert_eq!(names(&mouse), vec!["mouse_move", "mouse_click", "mouse_scroll"]);
        let keyboard = ComputerPerms { keyboard: true, ..Default::default() };
        assert_eq!(names(&keyboard), vec!["type_text", "press_key", "hotkey"]);
        // Even with screen off, keyboard-only still refuses screenshot.
        assert!(execute("screenshot", &json!({}), &keyboard).contains("disabled"));
        // A mouse tool refuses without mouse permission even when keyboard is on.
        assert!(execute("mouse_move", &json!({"x": 5, "y": 5}), &keyboard).contains("disabled"));
    }

    #[test]
    fn key_names_map_to_virtual_keys() {
        assert_eq!(vk_for("Enter"), Some(0x0D));
        assert_eq!(vk_for("escape"), Some(0x1B));
        assert_eq!(vk_for("Ctrl"), Some(0x11));
        assert_eq!(vk_for("a"), Some(0x41));
        assert_eq!(vk_for("F5"), Some(0x74));
        assert_eq!(vk_for("f24"), Some(0x87));
        assert_eq!(vk_for("nope"), None);
        assert_eq!(vk_for("f25"), None);
    }

    #[test]
    fn hotkey_requires_at_least_one_known_key() {
        let perms = ComputerPerms { keyboard: true, ..Default::default() };
        assert!(execute("hotkey", &json!({"keys": "ctrl+bogus"}), &perms).contains("unknown key"));
        assert!(execute("hotkey", &json!({"keys": Value::Null}), &perms).contains("hotkey needs keys"));
        assert!(execute("press_key", &json!({}), &perms).contains("press_key needs key"));
        assert!(execute("type_text", &json!({"text": ""}), &perms).contains("text is empty"));
    }

    #[test]
    fn mouse_tool_validates_arguments_before_touching_the_cursor() {
        let perms = ComputerPerms { mouse: true, ..Default::default() };
        assert!(execute("mouse_move", &json!({"x": "a"}), &perms).contains("integer x and y"));
        assert!(execute("mouse_click", &json!({"button": "banana"}), &perms).contains("unknown mouse button"));
        assert!(execute("mouse_scroll", &json!({"direction": "left"}), &perms).contains("unknown scroll direction"));
    }

    #[test]
    fn capture_produces_a_valid_png() {
        let (png, tw, th, vw, vh) = capture_png().expect("screen capture should succeed");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(tw > 0 && th > 0 && vw >= tw && vh >= th);
        // The PNG header carries the same dimensions.
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        assert_eq!((w as i32, h as i32), (tw, th));
    }

    #[test]
    fn screenshot_value_embeds_base64_png_when_allowed() {
        let perms = ComputerPerms { screen: true, ..Default::default() };
        let raw = execute("screenshot", &json!({}), &perms);
        let v: Value = serde_json::from_str(&raw).expect("json screenshot payload");
        let b64 = v["png_base64"].as_str().expect("png_base64");
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).expect("base64");
        assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(v["width"].as_u64().unwrap() > 0);
    }
}
