#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_opener::OpenerExt;

const GITHUB: &str = "https://github.com/pedroamericodev";

fn data_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("tarefas.json"))
}

/// Lê o arquivo de tarefas. `None` quando ainda não existe (primeira abertura).
#[tauri::command]
fn load_tasks(app: AppHandle) -> Result<Option<String>, String> {
    let path = data_file(&app)?;
    if !path.exists() {
        return Ok(None);
    }
    fs::read_to_string(path).map(Some).map_err(|e| e.to_string())
}

/// Grava num temporário e troca pelo definitivo, para não corromper se o PC desligar no meio.
#[tauri::command]
fn save_tasks(app: AppHandle, data: String) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(&data).map_err(|e| e.to_string())?;
    let path = data_file(&app)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    if path.exists() {
        let _ = fs::copy(&path, path.with_extension("json.bak"));
    }
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_dir(app: AppHandle) -> Result<(), String> {
    let path = data_file(&app)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .or_else(|_| app.opener().open_path(path.parent().unwrap().to_string_lossy(), None::<&str>))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_github(app: AppHandle) -> Result<(), String> {
    app.opener().open_url(GITHUB, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_pinned(window: WebviewWindow, pinned: bool) -> Result<(), String> {
    window.set_always_on_top(pinned).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<(), String> {
    let l = app.autolaunch();
    if enabled { l.enable() } else { l.disable() }.map_err(|e| e.to_string())
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            load_tasks,
            save_tasks,
            open_data_dir,
            open_github,
            set_pinned,
            get_autostart,
            set_autostart,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar");
}
