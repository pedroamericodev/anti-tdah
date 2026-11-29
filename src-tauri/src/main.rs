#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{fs, path::PathBuf, time::UNIX_EPOCH};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WebviewWindow, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_window_state::StateFlags;

const GITHUB: &str = "https://github.com/pedroamericodev";
const SHORTCUT: &str = "Ctrl+Alt+T";
const FILE: &str = "tarefas.json";

/// Pasta dos dados: a do executável (instalação por usuário em %LOCALAPPDATA%\Anti TDAH).
/// Se ela não aceitar escrita, cai para %APPDATA%\com.pedro.notas.
fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        let probe = dir.join(".tarefas-write-test");
        if fs::write(&probe, b"").is_ok() {
            let _ = fs::remove_file(probe);
            return Ok(dir);
        }
    }
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn data_file(app: &AppHandle) -> Result<PathBuf, String> {
    let path = data_dir(app)?.join(FILE);
    // Na primeira abertura, traz o arquivo de onde as versões anteriores gravavam:
    // a instalação "Tarefas" (%LOCALAPPDATA%\Tarefas, irmã desta) e, antes dela, %APPDATA%\com.pedro.notas.
    if !path.exists() {
        let mut old = Vec::new();
        if let Some(parent) = path.parent().and_then(|d| d.parent()) {
            old.push(parent.join("Tarefas").join(FILE));
        }
        if let Ok(d) = app.path().app_data_dir() {
            old.push(d.join(FILE));
        }
        if let Some(src) = old.into_iter().find(|o| o.exists() && *o != path) {
            let _ = fs::copy(&src, &path);
            let bak = src.with_extension("json.bak");
            if bak.exists() {
                let _ = fs::copy(&bak, path.with_extension("json.bak"));
            }
        }
    }
    Ok(path)
}

/// A instalação antiga se chamava "Tarefas" e registrou o início com o Windows com esse nome.
/// Se esse registro existir, troca pelo do app atual para não abrir as duas versões.
#[cfg(windows)]
fn migrate_autostart(app: &AppHandle) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const NO_WINDOW: u32 = 0x0800_0000;
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let had_old = Command::new("reg")
        .args(["query", RUN, "/v", "Tarefas"])
        .creation_flags(NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if had_old {
        let _ = Command::new("reg")
            .args(["delete", RUN, "/v", "Tarefas", "/f"])
            .creation_flags(NO_WINDOW)
            .output();
        let _ = app.autolaunch().enable();
    }
}

fn mtime(path: &PathBuf) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[tauri::command]
fn load_tasks(app: AppHandle) -> Result<Option<String>, String> {
    let path = data_file(&app)?;
    if !path.exists() {
        return Ok(None);
    }
    fs::read_to_string(path).map(Some).map_err(|e| e.to_string())
}

/// Grava num temporário e troca pelo definitivo; guarda a versão anterior em .bak.
/// Devolve o mtime novo, para a interface distinguir a própria gravação de uma edição externa.
#[tauri::command]
fn save_tasks(app: AppHandle, data: String) -> Result<u64, String> {
    serde_json::from_str::<serde_json::Value>(&data).map_err(|e| format!("JSON inválido: {e}"))?;
    let path = data_file(&app)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    if path.exists() {
        let _ = fs::copy(&path, path.with_extension("json.bak"));
    }
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(mtime(&path))
}

#[tauri::command]
fn data_mtime(app: AppHandle) -> Result<u64, String> {
    Ok(mtime(&data_file(&app)?))
}

#[tauri::command]
fn load_backup(app: AppHandle) -> Result<Option<String>, String> {
    let bak = data_file(&app)?.with_extension("json.bak");
    if !bak.exists() {
        return Ok(None);
    }
    fs::read_to_string(bak).map(Some).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_dir(app: AppHandle) -> Result<(), String> {
    let path = data_file(&app)?;
    app.opener().reveal_item_in_dir(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_github(app: AppHandle) -> Result<(), String> {
    app.opener().open_url(GITHUB, None::<&str>).map_err(|e| e.to_string())
}

/// Abre um link de tarefa no navegador padrão. Só http(s), para um texto não virar
/// atalho para abrir arquivo ou programa local.
#[tauri::command]
fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("só links http(s)".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
    app.notification().builder().title(title).body(body).show().map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    Ok(updater.check().await.map_err(|e| e.to_string())?.map(|u| u.version))
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    if let Some(update) = updater.check().await.map_err(|e| e.to_string())? {
        update.download_and_install(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        app.restart();
    }
    Ok(())
}

#[tauri::command]
fn set_pinned(window: WebviewWindow, pinned: bool) -> Result<(), String> {
    window.set_always_on_top(pinned).map_err(|e| e.to_string())
}

/// Puxa a janela de volta para dentro da área útil do monitor (sem a barra de tarefas).
/// A posição salva e a troca de tamanho podem deixar o topo ou o rodapé fora da tela.
fn keep_on_screen(window: &WebviewWindow) {
    let (Ok(Some(monitor)), Ok(pos), Ok(size)) =
        (window.current_monitor(), window.outer_position(), window.outer_size())
    else {
        return;
    };
    let area = monitor.work_area();
    let (ax, ay) = (area.position.x, area.position.y);
    let (aw, ah) = (area.size.width as i32, area.size.height as i32);
    let (w, h) = (size.width as i32, size.height as i32);
    let x = pos.x.clamp(ax, (ax + aw - w).max(ax));
    let y = pos.y.clamp(ay, (ay + ah - h).max(ay));
    if (x, y) != (pos.x, pos.y) {
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

/// Dois tamanhos fixos: normal 340x560 e grande 440x720 (pixels lógicos, respeitam a escala do Windows).
#[tauri::command]
fn set_window_size(window: WebviewWindow, large: bool) -> Result<(), String> {
    let (w, h) = if large { (440.0, 720.0) } else { (340.0, 560.0) };
    window
        .set_size(tauri::LogicalSize::new(w, h))
        .map_err(|e| e.to_string())?;
    keep_on_screen(&window);
    Ok(())
}

#[tauri::command]
fn hide_window(window: WebviewWindow) -> Result<(), String> {
    window.hide().map_err(|e| e.to_string())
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
fn shortcut_label() -> &'static str {
    SHORTCUT
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        keep_on_screen(&w);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn toggle(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let visible = w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false);
        if visible && w.is_focused().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show(app);
        }
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::POSITION)
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let _ = app.global_shortcut().register(SHORTCUT);
            #[cfg(windows)]
            migrate_autostart(app.handle());
            if let Some(w) = app.get_webview_window("main") {
                keep_on_screen(&w);
            }

            let open = MenuItem::with_id(app, "show", "Mostrar", true, None::<&str>)?;
            let update = MenuItem::with_id(app, "update", "Verificar atualizações", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let exit = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &update, &sep, &exit])?;
            TrayIconBuilder::with_id("tray")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Anti TDAH")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "show" => show(app),
                    // A interface faz a verificação e mostra o resultado no aviso de baixo.
                    "update" => {
                        show(app);
                        let _ = app.emit("check-update", ());
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        toggle(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Alt+F4 e o X nativo escondem na bandeja; sair é pelo menu ou pela bandeja.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_tasks,
            save_tasks,
            data_mtime,
            load_backup,
            open_data_dir,
            open_github,
            open_link,
            notify,
            check_update,
            install_update,
            set_pinned,
            hide_window,
            set_window_size,
            get_autostart,
            set_autostart,
            shortcut_label,
            quit
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar");
}
