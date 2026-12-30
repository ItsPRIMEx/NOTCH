use tauri::Manager;

/// Park the notch window at the top-center of the primary monitor.
fn center_top(window: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let size = monitor.size();
        let win = window.outer_size().unwrap_or_default();
        let x = (size.width as i32 - win.width as i32) / 2;
        let _ = window.set_position(tauri::PhysicalPosition::new(x.max(0), 0));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if let Some(window) = app.get_webview_window("notch") {
                center_top(&window);
                let _ = window.show();
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running NOTCH");
}
