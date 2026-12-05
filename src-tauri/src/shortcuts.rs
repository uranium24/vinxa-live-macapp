//! Global shortcut registry, accelerator parser, persistence, and status reporting.
use crate::whisper::{load_app_settings, save_app_settings};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

pub const ACTION_TOGGLE_OVERLAY: &str = "toggle_overlay";
pub const ACTION_START: &str = "start_transcription";
pub const ACTION_STOP: &str = "stop_transcription";
pub const ACTION_TOGGLE_PAUSE: &str = "toggle_pause";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutStatus {
    pub id: String,
    pub label: String,
    pub shortcut: String,
    pub display: String,
    pub registered: bool,
    pub error: Option<String>,
}

struct RegisteredBinding {
    id: String,
    label: String,
    accelerator: String,
    shortcut: Option<Shortcut>,
    registered: bool,
    error: Option<String>,
}

pub struct ShortcutManager {
    bindings: Mutex<Vec<RegisteredBinding>>,
}

fn default_definitions() -> [(&'static str, &'static str, &'static str); 4] {
    [
        (ACTION_TOGGLE_OVERLAY, "Show / Hide Overlay", "Alt+Cmd+R"),
        (ACTION_START, "Start Transcription", "Alt+Cmd+S"),
        (ACTION_TOGGLE_PAUSE, "Pause / Resume", "Alt+Cmd+P"),
        (ACTION_STOP, "Stop Transcription", "Alt+Cmd+X"),
    ]
}

pub fn format_display(accel: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for raw in accel.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match raw.to_lowercase().as_str() {
            "ctrl" | "control" => parts.push("⌃".into()),
            "alt" | "option" | "opt" => parts.push("⌥".into()),
            "shift" => parts.push("⇧".into()),
            "cmd" | "command" | "super" | "meta" => parts.push("⌘".into()),
            other => parts.push(other.to_uppercase()),
        }
    }
    parts.join("")
}

pub fn parse_shortcut_accelerator(accel: &str) -> Result<Shortcut, String> {
    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw in accel.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match raw.to_lowercase().as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "alt" | "option" | "opt" => mods |= Modifiers::ALT,
            "shift" => mods |= Modifiers::SHIFT,
            "cmd" | "command" | "super" | "meta" => mods |= Modifiers::SUPER,
            other => {
                if key_code.is_some() {
                    return Err(format!("Multiple keys specified in shortcut '{accel}'"));
                }
                key_code = Some(parse_key_code(other)?);
            }
        }
    }

    let code = key_code.ok_or_else(|| format!("No key specified in shortcut '{accel}'"))?;
    if mods.is_empty() {
        return Err("Global shortcuts must include at least one modifier (Cmd, Alt, Ctrl, or Shift).".to_string());
    }
    Ok(Shortcut::new(Some(mods), code))
}

fn parse_key_code(key: &str) -> Result<Code, String> {
    let upper = key.to_uppercase();
    let code = match upper.as_str() {
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "P" => Code::KeyP,
        "Q" => Code::KeyQ,
        "R" => Code::KeyR,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "SPACE" => Code::Space,
        _ => return Err(format!("Unsupported shortcut key '{key}'")),
    };
    Ok(code)
}

impl ShortcutManager {
    pub fn new() -> Self {
        Self {
            bindings: Mutex::new(Vec::new()),
        }
    }

    pub fn init_from_settings(&self, app: &AppHandle) {
        let saved = load_app_settings(app).shortcuts.unwrap_or_default();
        let mut next_bindings = Vec::new();

        for (id, label, default_accel) in default_definitions() {
            let accel = saved
                .get(id)
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default_accel)
                .to_string();

            let binding = register_one(app, id, label, &accel);
            next_bindings.push(binding);
        }

        let mut guard = self.bindings.lock().expect("shortcut bindings lock");
        *guard = next_bindings;
    }

    pub fn action_for_shortcut(&self, shortcut: &Shortcut) -> Option<String> {
        let guard = self.bindings.lock().ok()?;
        guard
            .iter()
            .find(|b| b.registered && b.shortcut.as_ref() == Some(shortcut))
            .map(|b| b.id.clone())
    }

    pub fn statuses(&self) -> Vec<ShortcutStatus> {
        let guard = self.bindings.lock().expect("shortcut bindings lock");
        guard
            .iter()
            .map(|b| ShortcutStatus {
                id: b.id.clone(),
                label: b.label.clone(),
                shortcut: b.accelerator.clone(),
                display: format_display(&b.accelerator),
                registered: b.registered,
                error: b.error.clone(),
            })
            .collect()
    }

    pub fn update_binding(
        &self,
        app: &AppHandle,
        id: &str,
        new_accel: &str,
    ) -> Result<Vec<ShortcutStatus>, String> {
        let parsed = parse_shortcut_accelerator(new_accel)?;

        let mut guard = self
            .bindings
            .lock()
            .map_err(|_| "Shortcut lock poisoned".to_string())?;

        // Check for duplicate against other actions
        if let Some(conflict) = guard
            .iter()
            .find(|b| b.id != id && b.shortcut.as_ref() == Some(&parsed))
        {
            return Err(format!(
                "Shortcut '{}' is already assigned to '{}'.",
                format_display(new_accel),
                conflict.label
            ));
        }

        let Some(pos) = guard.iter().position(|b| b.id == id) else {
            return Err(format!("Unknown shortcut action '{id}'"));
        };

        // Unregister old shortcut if it was registered
        if guard[pos].registered {
            if let Some(old_sc) = guard[pos].shortcut {
                let _ = app.global_shortcut().unregister(old_sc);
            }
        }

        let label = guard[pos].label.clone();
        let updated = register_one(app, id, &label, new_accel);
        let err_msg = updated.error.clone();
        guard[pos] = updated;

        // Persist updated map
        let mut map = HashMap::new();
        for b in guard.iter() {
            map.insert(b.id.clone(), b.accelerator.clone());
        }
        let mut settings = load_app_settings(app);
        settings.shortcuts = Some(map);
        save_app_settings(app, &settings)?;

        if let Some(err) = err_msg {
            return Err(err);
        }

        Ok(guard
            .iter()
            .map(|b| ShortcutStatus {
                id: b.id.clone(),
                label: b.label.clone(),
                shortcut: b.accelerator.clone(),
                display: format_display(&b.accelerator),
                registered: b.registered,
                error: b.error.clone(),
            })
            .collect())
    }

    pub fn reset_defaults(&self, app: &AppHandle) -> Vec<ShortcutStatus> {
        {
            let guard = self.bindings.lock().expect("shortcut bindings lock");
            for b in guard.iter() {
                if b.registered {
                    if let Some(sc) = b.shortcut {
                        let _ = app.global_shortcut().unregister(sc);
                    }
                }
            }
        }

        let mut settings = load_app_settings(app);
        settings.shortcuts = None;
        let _ = save_app_settings(app, &settings);

        self.init_from_settings(app);
        self.statuses()
    }
}

impl Default for ShortcutManager {
    fn default() -> Self {
        Self::new()
    }
}

fn register_one(app: &AppHandle, id: &str, label: &str, accel: &str) -> RegisteredBinding {
    match parse_shortcut_accelerator(accel) {
        Ok(sc) => match app.global_shortcut().register(sc) {
            Ok(()) => RegisteredBinding {
                id: id.to_string(),
                label: label.to_string(),
                accelerator: accel.to_string(),
                shortcut: Some(sc),
                registered: true,
                error: None,
            },
            Err(err) => {
                eprintln!(
                    "Warning: could not register global shortcut {accel} ({id}): {err}"
                );
                RegisteredBinding {
                    id: id.to_string(),
                    label: label.to_string(),
                    accelerator: accel.to_string(),
                    shortcut: Some(sc),
                    registered: false,
                    error: Some(format!("Shortcut {accel} is unavailable ({err})")),
                }
            }
        },
        Err(err) => RegisteredBinding {
            id: id.to_string(),
            label: label.to_string(),
            accelerator: accel.to_string(),
            shortcut: None,
            registered: false,
            error: Some(err),
        },
    }
}
