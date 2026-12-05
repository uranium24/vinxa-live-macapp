pub mod audio;
pub mod commands;
pub mod models;
pub mod shortcuts;
pub mod storage;
pub mod whisper;

use std::sync::{Arc, Mutex};

use commands::{
    delete_session, do_start_transcription, do_stop_transcription, do_toggle_pause,
    get_model_status, get_shortcut_statuses, get_transcription_state, hide_overlay,
    list_audio_devices, list_sessions, load_segments, pause_transcription, relabel_segment,
    reset_shortcuts, resume_transcription, search_transcripts, set_capture_preferences,
    set_model_path, start_mock_capture, start_transcription, stop_transcription, update_shortcut,
    DbState, TranscriptionState,
};
use shortcuts::{
    ShortcutManager, ACTION_START, ACTION_STOP, ACTION_TOGGLE_OVERLAY, ACTION_TOGGLE_PAUSE,
};
use storage::{keychain, SqliteStorage};
use tauri::Manager;
use tauri_plugin_global_shortcut::ShortcutState;
use whisper::{resolve_model_candidate, start_background_load, ModelManager};

pub fn toggle_overlay_window(app: &tauri::AppHandle) {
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
    let shortcut_manager = Arc::new(ShortcutManager::new());
    let shortcut_handler_mgr = Arc::clone(&shortcut_manager);

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let Some(action) = shortcut_handler_mgr.action_for_shortcut(shortcut) else {
                        return;
                    };

                    match action.as_str() {
                        ACTION_TOGGLE_OVERLAY => toggle_overlay_window(app),
                        ACTION_START => {
                            let handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ =
                                    do_start_transcription(handle, None, None, None, None).await;
                            });
                        }
                        ACTION_TOGGLE_PAUSE => {
                            let _ = do_toggle_pause(app);
                        }
                        ACTION_STOP => {
                            let handle = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = do_stop_transcription(handle).await;
                            });
                        }
                        _ => {}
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
            app.manage(Arc::new(TranscriptionState::new()));

            let model_manager = Arc::new(ModelManager::new());
            app.manage(Arc::clone(&model_manager));

            shortcut_manager.init_from_settings(app.handle());
            app.manage(Arc::clone(&shortcut_manager));

            if let Some(model_path) = resolve_model_candidate(app.handle()) {
                start_background_load(app.handle().clone(), model_manager, model_path);
            }

            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.show();
                let _ = main_win.set_focus();
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_transcription,
            pause_transcription,
            resume_transcription,
            stop_transcription,
            get_transcription_state,
            set_capture_preferences,
            hide_overlay,
            list_audio_devices,
            get_model_status,
            set_model_path,
            get_shortcut_statuses,
            update_shortcut,
            reset_shortcuts,
            start_mock_capture,
            list_sessions,
            load_segments,
            search_transcripts,
            delete_session,
            relabel_segment
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
