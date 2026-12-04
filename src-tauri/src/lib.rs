pub mod audio;
pub mod commands;
pub mod models;
pub mod storage;
pub mod whisper;

use std::sync::{Arc, Mutex};

use commands::{
    delete_session, get_model_status, list_audio_devices, list_sessions, load_segments,
    search_transcripts, set_model_path, start_mock_capture, start_transcription,
    stop_transcription, DbState, TranscriptionState,
};
use storage::{keychain, SqliteStorage};
use tauri::Manager;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use whisper::{resolve_model_candidate, start_background_load, ModelManager};

fn toggle_overlay_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("overlay") {
        match window.is_visible() {
            Ok(true) => {
                if let Err(err) = window.hide() {
                    eprintln!("Failed to hide overlay window: {err}");
                }
            }
            Ok(false) => {
                if let Err(err) = window.show() {
                    eprintln!("Failed to show overlay window: {err}");
                }
                let _ = window.set_focus();
            }
            Err(err) => eprintln!("Failed to read overlay visibility: {err}"),
        }
    }
}

fn init_storage(app: &tauri::App) -> Result<SqliteStorage, String> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data dir: {e}"))?;
    let db_path = data_dir.join("vinxa-live.db");
    let key = keychain::get_or_create_db_key()?;
    SqliteStorage::open(&db_path, &key)
        .map_err(|e| format!("Failed to open encrypted database: {e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let toggle_shortcut = Shortcut::new(Some(Modifiers::ALT | Modifiers::SUPER), Code::KeyR);

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if shortcut == &toggle_shortcut && event.state() == ShortcutState::Pressed {
                        toggle_overlay_window(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let db_result = init_storage(app);
            if let Err(ref err) = db_result {
                eprintln!("Warning: storage initialization failed: {err}");
            }
            app.manage(DbState(Mutex::new(db_result)));
            app.manage(TranscriptionState::new());

            let model_manager = Arc::new(ModelManager::new());
            app.manage(Arc::clone(&model_manager));

            if let Some(model_path) = resolve_model_candidate(app.handle()) {
                start_background_load(app.handle().clone(), model_manager, model_path);
            }

            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }

            if let Err(err) = app.global_shortcut().register(toggle_shortcut) {
                eprintln!("Warning: could not register global shortcut Alt+Cmd+R: {err}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_transcription,
            stop_transcription,
            list_audio_devices,
            get_model_status,
            set_model_path,
            start_mock_capture,
            list_sessions,
            load_segments,
            search_transcripts,
            delete_session
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
