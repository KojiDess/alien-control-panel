mod activity;
mod engine;
mod games;
mod lighting;
mod settings;
mod shortcuts;
mod system;
mod thermal;

use engine::{Cmd, EngineHandle, Snapshot};
use settings::{FanSetting, GameProfile, LightMeta, LightingSetting};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};

type R = Result<(), String>;

static SHUT_DOWN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn snapshot(e: State<EngineHandle>) -> Snapshot {
    e.snapshot.lock().map(|s| s.clone()).unwrap_or_default()
}
#[tauri::command]
fn set_fan(e: State<EngineHandle>, id: u8, setting: FanSetting) -> R {
    e.send(Cmd::SetFan(id, setting))
}
#[tauri::command]
fn set_thermal_profile(e: State<EngineHandle>, id: u8) -> R {
    e.send(Cmd::SetThermalProfile(id))
}
#[tauri::command]
fn restore_bios(e: State<EngineHandle>) -> R {
    e.send(Cmd::RestoreBios)
}
#[tauri::command]
fn set_kill_switch(e: State<EngineHandle>, on: bool) -> R {
    e.send(Cmd::SetKillSwitch(on))
}
#[tauri::command]
fn set_turbo_off(e: State<EngineHandle>, off: bool) -> R {
    e.send(Cmd::SetTurboOff(off))
}
#[tauri::command]
fn set_lighting(e: State<EngineHandle>, setting: LightingSetting) -> R {
    e.send(Cmd::SetLighting(setting))
}
#[tauri::command]
fn set_light_meta(e: State<EngineHandle>, key: String, meta: LightMeta) -> R {
    e.send(Cmd::SetLightMeta(key, meta))
}
#[tauri::command]
fn add_light(e: State<EngineHandle>, device: String, id: u8) -> R {
    e.send(Cmd::AddLight(device, id))
}
#[tauri::command]
fn identify_light(e: State<EngineHandle>, device: String, id: u8) -> R {
    e.send(Cmd::Identify(device, id))
}
#[tauri::command]
fn save_light_setup(e: State<EngineHandle>, device: String, lights: Vec<lighting::setup::SetupLight>) -> R {
    e.send(Cmd::SaveLightSetup(device, lights))
}
#[tauri::command]
fn set_game_profile(e: State<EngineHandle>, id: String, profile: GameProfile) -> R {
    e.send(Cmd::SetGameProfile(id, profile))
}
/// Recording answers when a key arrives, so it must not wait on the UI thread.
async fn wait_for_key(e: State<'_, EngineHandle>, cmd: Cmd) -> R {
    let e = e.inner().clone();
    tauri::async_runtime::spawn_blocking(move || e.send(cmd)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn record_key(e: State<'_, EngineHandle>, on: bool) -> R {
    wait_for_key(e, Cmd::RecordKey(on)).await
}
#[tauri::command]
async fn record_shortcut(e: State<'_, EngineHandle>, action: Option<String>) -> R {
    wait_for_key(e, Cmd::RecordShortcut(action)).await
}
#[tauri::command]
fn clear_shortcut(e: State<EngineHandle>, action: String) -> R {
    e.send(Cmd::ClearShortcut(action))
}
#[tauri::command]
fn save_theme(e: State<EngineHandle>, name: String) -> R {
    e.send(Cmd::SaveTheme(name))
}
#[tauri::command]
fn delete_theme(e: State<EngineHandle>, name: String) -> R {
    e.send(Cmd::DeleteTheme(name))
}
#[tauri::command]
fn apply_theme(e: State<EngineHandle>, name: String) -> R {
    e.send(Cmd::ApplyTheme(name))
}
#[tauri::command]
fn set_brightness_key(e: State<EngineHandle>, vk: u16) -> R {
    e.send(Cmd::SetBrightnessKey(vk))
}
#[tauri::command]
fn add_game(e: State<EngineHandle>, exe: String) -> R {
    e.send(Cmd::AddGame(exe))
}
#[tauri::command]
fn hide_game(e: State<EngineHandle>, id: String, hide: bool) -> R {
    e.send(Cmd::HideGame(id, hide))
}
#[tauri::command]
fn rescan_games(e: State<EngineHandle>) -> R {
    e.send(Cmd::Rescan)
}
#[tauri::command]
fn set_app_options(e: State<EngineHandle>, close_to_tray: bool, start_with_windows: bool) -> R {
    e.send(Cmd::SetAppOptions { close_to_tray, start_with_windows })
}
#[tauri::command]
fn follow_battery_saver(e: State<EngineHandle>, on: bool) -> R {
    e.send(Cmd::FollowBatterySaver(on))
}
/// Called by the update popup right before the installer starts: the installer closes the
/// app without the normal quit path, so hand fans, AWCC and Turbo back now.
#[tauri::command]
fn prepare_update(e: State<EngineHandle>) -> R {
    if !SHUT_DOWN.swap(true, Ordering::SeqCst) {
        e.send(Cmd::Shutdown)?;
    }
    Ok(())
}

#[tauri::command]
async fn game_image(e: State<'_, EngineHandle>, id: String) -> Result<Option<String>, String> {
    let game = e.snapshot.lock().ok().and_then(|s| s.games.iter().find(|g| g.id == id).cloned());
    Ok(game.and_then(|g| games::image_data_url(&g)))
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn quit(app: &tauri::AppHandle) {
    if !SHUT_DOWN.swap(true, Ordering::SeqCst) {
        if let Some(e) = app.try_state::<EngineHandle>() {
            let _ = e.send(Cmd::Shutdown); // release fans, restore AWCC and turbo
        }
    }
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let engine = engine::spawn(move |s| {
                let _ = handle.emit("snapshot", s);
            });
            let quitter = app.handle().clone();
            system::quit_signal::listen(move || quit(&quitter));
            let keys = engine.clone();
            system::hotkey::spawn(move |c| keys.post(Cmd::KeyPressed(c)));
            app.manage(engine);

            let show = MenuItem::with_id(app, "show", "Open Alien Panel", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit (fans back to BIOS)", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit_item])?;
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("icon"))
                .tooltip("Alien Control Panel")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "show" => show_main(app),
                    "quit" => quit(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            if std::env::args().any(|a| a == "--minimized") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Keys pressed from now on are meant for something else: stop recording one
            if matches!(event, WindowEvent::Focused(false) | WindowEvent::CloseRequested { .. }) {
                if let Some(e) = window.app_handle().try_state::<EngineHandle>() {
                    e.post(Cmd::LeaveWindow);
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let to_tray = window
                    .app_handle()
                    .try_state::<EngineHandle>()
                    .and_then(|e| e.snapshot.lock().ok().map(|s| s.settings.close_to_tray))
                    .unwrap_or(true);
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    api.prevent_close();
                    quit(window.app_handle());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            set_fan,
            set_thermal_profile,
            restore_bios,
            set_kill_switch,
            set_turbo_off,
            set_lighting,
            set_light_meta,
            add_light,
            identify_light,
            save_light_setup,
            set_game_profile,
            add_game,
            record_key,
            set_brightness_key,
            follow_battery_saver,
            record_shortcut,
            clear_shortcut,
            save_theme,
            delete_theme,
            apply_theme,
            hide_game,
            rescan_games,
            set_app_options,
            prepare_update,
            game_image
        ])
        .build(tauri::generate_context!())
        .expect("error while building Alien Control Panel");

    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit = event {
            if !SHUT_DOWN.swap(true, Ordering::SeqCst) {
                if let Some(e) = app.try_state::<EngineHandle>() {
                    let _ = e.send(Cmd::Shutdown);
                }
            }
        }
    });
}
