use std::collections::HashMap;
use std::fs;

use winit::keyboard::KeyCode;

pub const CONFIG_PATH: &str = "ps1_emu.cfg";

/// Names used by the rebinding prompt and the config file, indexed by pad bit.
pub const BUTTON_NAMES: [&str; 16] = [
    "Select",
    "L3",
    "R3",
    "Start",
    "Up",
    "Right",
    "Down",
    "Left",
    "L2",
    "R2",
    "L1",
    "R1",
    "Triangle",
    "Circle",
    "Cross",
    "Square",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AspectMode {
    Square,
    Aspect4x3,
    Integer,
}

impl AspectMode {
    pub fn next(self) -> AspectMode {
        match self {
            AspectMode::Square => AspectMode::Aspect4x3,
            AspectMode::Aspect4x3 => AspectMode::Integer,
            AspectMode::Integer => AspectMode::Square,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AspectMode::Square => "1:1",
            AspectMode::Aspect4x3 => "4:3",
            AspectMode::Integer => "integer",
        }
    }

    fn from_name(name: &str) -> Option<AspectMode> {
        match name.trim().to_ascii_lowercase().as_str() {
            "square" | "1:1" => Some(AspectMode::Square),
            "4:3" | "aspect" => Some(AspectMode::Aspect4x3),
            "integer" | "int" => Some(AspectMode::Integer),
            _ => None,
        }
    }
}

pub const DEFAULT_BINDINGS: [Option<KeyCode>; 16] = [
    Some(KeyCode::ShiftRight), // Select
    None,                      // L3
    None,                      // R3
    Some(KeyCode::Enter),      // Start
    Some(KeyCode::ArrowUp),
    Some(KeyCode::ArrowRight),
    Some(KeyCode::ArrowDown),
    Some(KeyCode::ArrowLeft),
    Some(KeyCode::KeyE), // L2
    Some(KeyCode::KeyR), // R2
    Some(KeyCode::KeyQ), // L1
    Some(KeyCode::KeyW), // R1
    Some(KeyCode::KeyS), // Triangle
    Some(KeyCode::KeyX), // Circle
    Some(KeyCode::KeyZ), // Cross
    Some(KeyCode::KeyA), // Square
];

#[derive(Clone, Debug)]
pub struct Settings {
    pub window_width: u32,
    pub window_height: u32,
    pub fullscreen: bool,
    pub aspect: AspectMode,
    pub volume: f32,
    pub muted: bool,
    pub deadzone: f32,
    pub gamepad: bool,
    pub bindings: [Option<KeyCode>; 16],
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            window_width: 1024,
            window_height: 768,
            fullscreen: false,
            aspect: AspectMode::Square,
            volume: 0.7,
            muted: false,
            deadzone: 0.35,
            gamepad: true,
            bindings: DEFAULT_BINDINGS,
        }
    }
}

impl Settings {
    pub fn load() -> Settings {
        let mut settings = Settings::default();
        let Ok(text) = fs::read_to_string(CONFIG_PATH) else {
            return settings;
        };

        let mut values = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                values.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
            }
        }

        let get = |key: &str| values.get(key).cloned();
        let parse_u32 = |key: &str| get(key).and_then(|v| v.parse::<u32>().ok());
        let parse_f32 = |key: &str| get(key).and_then(|v| v.parse::<f32>().ok());
        let parse_bool = |key: &str| get(key).map(|v| v == "1" || v.eq_ignore_ascii_case("true"));

        if let Some(v) = parse_u32("window_width") {
            settings.window_width = v.clamp(64, 16384);
        }
        if let Some(v) = parse_u32("window_height") {
            settings.window_height = v.clamp(64, 16384);
        }
        if let Some(v) = parse_bool("fullscreen") {
            settings.fullscreen = v;
        }
        if let Some(v) = get("aspect").and_then(|v| AspectMode::from_name(&v)) {
            settings.aspect = v;
        }
        if let Some(v) = parse_f32("volume") {
            settings.volume = v.clamp(0.0, 1.0);
        }
        if let Some(v) = parse_bool("muted") {
            settings.muted = v;
        }
        if let Some(v) = parse_f32("deadzone") {
            settings.deadzone = v.clamp(0.0, 0.95);
        }
        if let Some(v) = parse_bool("gamepad") {
            settings.gamepad = v;
        }

        for (index, binding) in settings.bindings.iter_mut().enumerate() {
            if let Some(value) = get(&format!("bind.{index}")) {
                if value.eq_ignore_ascii_case("none") || value.is_empty() {
                    *binding = None;
                } else if let Some(code) = key_from_name(&value) {
                    *binding = Some(code);
                }
            }
        }

        settings
    }

    pub fn save(&self) {
        let mut out = String::new();
        out.push_str("# ps1_emu settings\n");
        out.push_str(&format!("window_width={}\n", self.window_width));
        out.push_str(&format!("window_height={}\n", self.window_height));
        out.push_str(&format!("fullscreen={}\n", self.fullscreen));
        out.push_str(&format!("aspect={}\n", self.aspect.label()));
        out.push_str(&format!("volume={:.3}\n", self.volume));
        out.push_str(&format!("muted={}\n", self.muted));
        out.push_str(&format!("deadzone={:.3}\n", self.deadzone));
        out.push_str(&format!("gamepad={}\n", self.gamepad));
        for (index, binding) in self.bindings.iter().enumerate() {
            let value = binding.and_then(key_name).unwrap_or("none");
            out.push_str(&format!("bind.{index}={value}\n"));
        }

        if let Err(e) = fs::write(CONFIG_PATH, out) {
            eprintln!("config: failed to save {CONFIG_PATH}: {e}");
        }
    }
}

/// Keys that stay reserved for emulator controls, so rebinding can't break them.
pub fn is_reserved(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Escape
            | KeyCode::F1
            | KeyCode::F2
            | KeyCode::F3
            | KeyCode::F4
            | KeyCode::F5
            | KeyCode::F6
            | KeyCode::F7
            | KeyCode::F8
            | KeyCode::F9
            | KeyCode::F10
            | KeyCode::F11
            | KeyCode::F12
            | KeyCode::Tab
            | KeyCode::Space
            | KeyCode::KeyP
            | KeyCode::KeyM
            | KeyCode::Equal
            | KeyCode::Minus
    )
}

const KEY_NAMES: &[(&str, KeyCode)] = &[
    ("Backquote", KeyCode::Backquote),
    ("Backslash", KeyCode::Backslash),
    ("BracketLeft", KeyCode::BracketLeft),
    ("BracketRight", KeyCode::BracketRight),
    ("Comma", KeyCode::Comma),
    ("Digit0", KeyCode::Digit0),
    ("Digit1", KeyCode::Digit1),
    ("Digit2", KeyCode::Digit2),
    ("Digit3", KeyCode::Digit3),
    ("Digit4", KeyCode::Digit4),
    ("Digit5", KeyCode::Digit5),
    ("Digit6", KeyCode::Digit6),
    ("Digit7", KeyCode::Digit7),
    ("Digit8", KeyCode::Digit8),
    ("Digit9", KeyCode::Digit9),
    ("Equal", KeyCode::Equal),
    ("Minus", KeyCode::Minus),
    ("Period", KeyCode::Period),
    ("Quote", KeyCode::Quote),
    ("Semicolon", KeyCode::Semicolon),
    ("Slash", KeyCode::Slash),
    ("KeyA", KeyCode::KeyA),
    ("KeyB", KeyCode::KeyB),
    ("KeyC", KeyCode::KeyC),
    ("KeyD", KeyCode::KeyD),
    ("KeyE", KeyCode::KeyE),
    ("KeyF", KeyCode::KeyF),
    ("KeyG", KeyCode::KeyG),
    ("KeyH", KeyCode::KeyH),
    ("KeyI", KeyCode::KeyI),
    ("KeyJ", KeyCode::KeyJ),
    ("KeyK", KeyCode::KeyK),
    ("KeyL", KeyCode::KeyL),
    ("KeyM", KeyCode::KeyM),
    ("KeyN", KeyCode::KeyN),
    ("KeyO", KeyCode::KeyO),
    ("KeyP", KeyCode::KeyP),
    ("KeyQ", KeyCode::KeyQ),
    ("KeyR", KeyCode::KeyR),
    ("KeyS", KeyCode::KeyS),
    ("KeyT", KeyCode::KeyT),
    ("KeyU", KeyCode::KeyU),
    ("KeyV", KeyCode::KeyV),
    ("KeyW", KeyCode::KeyW),
    ("KeyX", KeyCode::KeyX),
    ("KeyY", KeyCode::KeyY),
    ("KeyZ", KeyCode::KeyZ),
    ("AltLeft", KeyCode::AltLeft),
    ("AltRight", KeyCode::AltRight),
    ("Backspace", KeyCode::Backspace),
    ("CapsLock", KeyCode::CapsLock),
    ("ControlLeft", KeyCode::ControlLeft),
    ("ControlRight", KeyCode::ControlRight),
    ("Delete", KeyCode::Delete),
    ("End", KeyCode::End),
    ("Enter", KeyCode::Enter),
    ("Home", KeyCode::Home),
    ("Insert", KeyCode::Insert),
    ("PageDown", KeyCode::PageDown),
    ("PageUp", KeyCode::PageUp),
    ("ShiftLeft", KeyCode::ShiftLeft),
    ("ShiftRight", KeyCode::ShiftRight),
    ("Space", KeyCode::Space),
    ("Tab", KeyCode::Tab),
    ("ArrowDown", KeyCode::ArrowDown),
    ("ArrowLeft", KeyCode::ArrowLeft),
    ("ArrowRight", KeyCode::ArrowRight),
    ("ArrowUp", KeyCode::ArrowUp),
    ("Numpad0", KeyCode::Numpad0),
    ("Numpad1", KeyCode::Numpad1),
    ("Numpad2", KeyCode::Numpad2),
    ("Numpad3", KeyCode::Numpad3),
    ("Numpad4", KeyCode::Numpad4),
    ("Numpad5", KeyCode::Numpad5),
    ("Numpad6", KeyCode::Numpad6),
    ("Numpad7", KeyCode::Numpad7),
    ("Numpad8", KeyCode::Numpad8),
    ("Numpad9", KeyCode::Numpad9),
    ("NumpadAdd", KeyCode::NumpadAdd),
    ("NumpadDecimal", KeyCode::NumpadDecimal),
    ("NumpadDivide", KeyCode::NumpadDivide),
    ("NumpadEnter", KeyCode::NumpadEnter),
    ("NumpadMultiply", KeyCode::NumpadMultiply),
    ("NumpadSubtract", KeyCode::NumpadSubtract),
    ("F1", KeyCode::F1),
    ("F2", KeyCode::F2),
    ("F3", KeyCode::F3),
    ("F4", KeyCode::F4),
    ("F5", KeyCode::F5),
    ("F6", KeyCode::F6),
    ("F7", KeyCode::F7),
    ("F8", KeyCode::F8),
    ("F9", KeyCode::F9),
    ("F10", KeyCode::F10),
    ("F11", KeyCode::F11),
    ("F12", KeyCode::F12),
];

pub fn key_name(code: KeyCode) -> Option<&'static str> {
    KEY_NAMES
        .iter()
        .find(|(_, c)| *c == code)
        .map(|(name, _)| *name)
}

pub fn key_from_name(name: &str) -> Option<KeyCode> {
    let name = name.trim();
    KEY_NAMES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, c)| *c)
}
