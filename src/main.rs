#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod history;
mod telemetry;
mod tray;
mod types;
mod win32;

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use tao::dpi::{LogicalSize, Size};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::WindowExtWindows;
use tao::window::WindowBuilder;
use wry::http::{header::CONTENT_TYPE, Response};
use wry::WebViewBuilder;

use telemetry::{now_unix_sec, SharedState};
use types::AppSettings;

const INDEX_HTML: &str = include_str!("../ui/index.html");
const STYLE_CSS: &str = include_str!("../ui/style.css");
const APP_JS: &str = include_str!("../ui/app.js");

#[derive(Debug, Deserialize)]
struct IpcRequest {
    id: u64,
    cmd: String,
    #[serde(default)]
    args: Value,
}

enum UserEvent {
    IpcResponse(String),
    ApplyStyle { dark: bool, always_on_top: bool },
    SetCompact(bool),
    ExitApp,
}

fn handle_ipc_command(cmd: &str, args: &Value, state: &Arc<SharedState>) -> (Value, Option<UserEvent>) {
    let mut side_effect = None;
    let payload = match cmd {
        "get_snapshot" => {
            let guard = state.latest_snapshot.read().unwrap();
            match &*guard {
                Some(snap) => serde_json::to_value(snap).unwrap_or(Value::Null),
                None => Value::Null,
            }
        }
        "get_history" => {
            let range = args.get("range").and_then(|v| v.as_str()).unwrap_or("1h");
            let now = now_unix_sec();
            let h = state.history.lock().unwrap();
            let resp = h.query_history(range, now);
            serde_json::to_value(resp).unwrap_or(Value::Null)
        }
        "get_analytics" => {
            let range = args.get("range").and_then(|v| v.as_str()).unwrap_or("1h");
            let now = now_unix_sec();
            let h = state.history.lock().unwrap();
            let resp = h.query_analytics(range, now);
            serde_json::to_value(resp).unwrap_or(Value::Null)
        }
        "get_settings" => {
            let h = state.history.lock().unwrap();
            serde_json::to_value(&h.settings).unwrap_or(Value::Null)
        }
        "update_settings" => {
            let mut h = state.history.lock().unwrap();
            if let Ok(new_settings) = serde_json::from_value::<AppSettings>(args.clone()) {
                let dark = new_settings.theme != "light";
                let aot = new_settings.always_on_top;
                let compact = new_settings.compact_mode;
                let compact_changed = h.settings.compact_mode != compact;
                h.settings = new_settings.clone();
                h.save_settings();
                if compact_changed {
                    side_effect = Some(UserEvent::SetCompact(compact));
                } else {
                    side_effect = Some(UserEvent::ApplyStyle {
                        dark,
                        always_on_top: aot,
                    });
                }
                serde_json::to_value(&h.settings).unwrap_or(Value::Null)
            } else {
                json!({ "ok": false, "message": "Неверный формат настроек" })
            }
        }
        "clear_history" => {
            let mut h = state.history.lock().unwrap();
            h.clear_history();
            json!({ "ok": true, "message": "История нагрузки очищена" })
        }
        "kill_process" => {
            let pid = args.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let res = win32::kill_process(pid);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "kill_tree" => {
            let pid = args.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let res = win32::kill_process_tree(pid);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "suspend_process" => {
            let pid = args.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let suspend = args.get("suspend").and_then(|v| v.as_bool()).unwrap_or(true);
            let res = win32::suspend_resume_process(pid, suspend);
            if res.ok {
                let mut set = state.suspended_pids.lock().unwrap();
                if suspend {
                    set.insert(pid);
                } else {
                    set.remove(&pid);
                }
            }
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "set_priority" => {
            let pid = args.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let level = args.get("level").and_then(|v| v.as_str()).unwrap_or("normal");
            let res = win32::set_process_priority(pid, level);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "set_eco" => {
            let pid = args.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let enable = args.get("enable").and_then(|v| v.as_bool()).unwrap_or(true);
            let res = win32::set_efficiency_mode(pid, enable);
            if res.ok {
                let mut set = state.eco_pids.lock().unwrap();
                if enable {
                    set.insert(pid);
                } else {
                    set.remove(&pid);
                }
            }
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "open_location" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let res = win32::open_file_location(path);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "open_properties" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let res = win32::open_file_properties(path);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "search_web" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let res = win32::search_web_process(name);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "get_startup" => {
            let list = win32::get_startup_entries();
            serde_json::to_value(list).unwrap_or(Value::Null)
        }
        "set_startup" => {
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let enable = args.get("enable").and_then(|v| v.as_bool()).unwrap_or(true);
            let res = win32::set_startup_enabled(id, enable);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "delete_startup" => {
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let res = win32::delete_startup_entry(id);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "get_services" => {
            let list = win32::list_services();
            serde_json::to_value(list).unwrap_or(Value::Null)
        }
        "control_service" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let res = win32::control_service(name, action);
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "relaunch_admin" => {
            let res = win32::relaunch_as_admin();
            if res.ok {
                side_effect = Some(UserEvent::ExitApp);
            }
            serde_json::to_value(res).unwrap_or(Value::Null)
        }
        "export_report" => {
            let now = now_unix_sec();
            let h = state.history.lock().unwrap();
            let analytics = h.query_analytics("24h", now);
            let history = h.query_history("24h", now);
            let desktop = std::env::var("USERPROFILE")
                .map(|p| std::path::PathBuf::from(p).join("Desktop"))
                .unwrap_or_else(|_| std::env::temp_dir());
            let file_path = desktop.join(format!("rust-task-report-{now}.json"));
            let report = json!({
                "generated_at": now,
                "analytics_24h": analytics,
                "history_24h": history,
            });
            match std::fs::write(&file_path, serde_json::to_string_pretty(&report).unwrap_or_default()) {
                Ok(_) => json!({
                    "ok": true,
                    "message": format!("Отчёт сохранён: {}", file_path.display())
                }),
                Err(e) => json!({
                    "ok": false,
                    "message": format!("Ошибка сохранения: {e}")
                }),
            }
        }
        "get_icons" => {
            static ICON_CACHE: std::sync::OnceLock<
                std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
            > = std::sync::OnceLock::new();
            let cache = ICON_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
            let mut out = serde_json::Map::new();
            if let Some(arr) = args.get("paths").and_then(|v| v.as_array()) {
                for item in arr.iter().take(60) {
                    if let Some(path) = item.as_str() {
                        if path.is_empty() {
                            continue;
                        }
                        let cached = {
                            let guard = cache.lock().unwrap();
                            guard.get(path).cloned()
                        };
                        let icon = match cached {
                            Some(v) => v,
                            None => {
                                let extracted = win32::extract_exe_icon_data_url(path);
                                cache.lock().unwrap().insert(path.to_string(), extracted.clone());
                                extracted
                            }
                        };
                        if let Some(data_url) = icon {
                            out.insert(path.to_string(), Value::String(data_url));
                        }
                    }
                }
            }
            Value::Object(out)
        }
        "toggle_compact" => {
            let compact = args.get("compact").and_then(|v| v.as_bool()).unwrap_or(false);
            {
                let mut h = state.history.lock().unwrap();
                h.settings.compact_mode = compact;
                h.save_settings();
            }
            side_effect = Some(UserEvent::SetCompact(compact));
            json!({ "ok": true, "compact": compact })
        }
        _ => json!({ "ok": false, "message": format!("Неизвестная команда: {cmd}") }),
    };
    (payload, side_effect)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let state = SharedState::new();
    let initial_settings = state.history.lock().unwrap().settings.clone();

    telemetry::start_sampler(Arc::clone(&state));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("RsTskMgr")
        .with_inner_size(LogicalSize::new(1240.0, 780.0))
        .with_min_inner_size(LogicalSize::new(320.0, 170.0))
        .with_always_on_top(initial_settings.always_on_top)
        .build(&event_loop)?;

    let hwnd_raw = window.hwnd();
    win32::apply_window_style(
        hwnd_raw,
        initial_settings.theme != "light",
        initial_settings.always_on_top,
    );
    tray::start_tray_icon(hwnd_raw, Arc::clone(&state));

    let state_ipc = Arc::clone(&state);
    let proxy_ipc = proxy.clone();

    let webview = WebViewBuilder::new()
        .with_custom_protocol("rtm".into(), |_webview_id, request| {
            let path = request.uri().path();
            let (body, mime) = match path {
                "/" | "/index.html" => (INDEX_HTML.as_bytes(), "text/html; charset=utf-8"),
                "/style.css" => (STYLE_CSS.as_bytes(), "text/css; charset=utf-8"),
                "/app.js" => (APP_JS.as_bytes(), "application/javascript; charset=utf-8"),
                _ => (INDEX_HTML.as_bytes(), "text/html; charset=utf-8"),
            };
            Response::builder()
                .header(CONTENT_TYPE, mime)
                .body(body.to_vec().into())
                .unwrap()
        })
        .with_url("rtm://localhost/index.html")
        .with_ipc_handler(move |req| {
            let body = req.body().clone();
            let state_bg = Arc::clone(&state_ipc);
            let proxy_bg = proxy_ipc.clone();
            std::thread::spawn(move || {
                if let Ok(parsed) = serde_json::from_str::<IpcRequest>(&body) {
                    let (data, side_effect) = handle_ipc_command(&parsed.cmd, &parsed.args, &state_bg);
                    let resp = json!({
                        "id": parsed.id,
                        "data": data,
                    });
                    let js = format!("window.__rtmResolve && window.__rtmResolve({});", resp);
                    let _ = proxy_bg.send_event(UserEvent::IpcResponse(js));
                    if let Some(ev) = side_effect {
                        let _ = proxy_bg.send_event(ev);
                    }
                }
            });
        })
        .build(&window)?;

    let mut saved_normal_size = Size::Logical(LogicalSize::new(1240.0, 780.0));
    let state_exit = Arc::clone(&state);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::IpcResponse(js)) => {
                let _ = webview.evaluate_script(&js);
            }
            Event::UserEvent(UserEvent::ApplyStyle { dark, always_on_top }) => {
                win32::apply_window_style(hwnd_raw, dark, always_on_top);
                window.set_always_on_top(always_on_top);
            }
            Event::UserEvent(UserEvent::SetCompact(compact)) => {
                if compact {
                    saved_normal_size = Size::Physical(window.inner_size());
                    window.set_inner_size(LogicalSize::new(360.0, 210.0));
                    window.set_always_on_top(true);
                    win32::set_always_on_top(hwnd_raw, true);
                } else {
                    window.set_inner_size(saved_normal_size);
                    let aot = state_exit.history.lock().unwrap().settings.always_on_top;
                    window.set_always_on_top(aot);
                    win32::set_always_on_top(hwnd_raw, aot);
                }
            }
            Event::UserEvent(UserEvent::ExitApp) => {
                tray::remove_tray_icon(hwnd_raw);
                let now = now_unix_sec();
                if let Ok(mut h) = state_exit.history.lock() {
                    h.save(true, now);
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                tray::remove_tray_icon(hwnd_raw);
                let now = now_unix_sec();
                if let Ok(mut h) = state_exit.history.lock() {
                    h.save(true, now);
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
