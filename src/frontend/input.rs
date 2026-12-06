use gilrs::{Axis, Button, Gilrs};
use winit::keyboard::KeyCode;

use crate::joypad::Joypad;

use super::config::{is_reserved, Settings};

/// Keyboard/gamepad state for the 16 buttons the joypad protocol reports.
pub const BUTTONS: usize = 16;

pub struct Input {
    keyboard: [bool; BUTTONS],
    gamepad: [bool; BUTTONS],
    /// Index of the pad button waiting for a new key, while rebinding.
    pub awaiting: Option<usize>,
    gilrs: Option<Gilrs>,
    deadzone: f32,
}

impl Input {
    pub fn new(settings: &Settings) -> Input {
        let gilrs = if settings.gamepad {
            match Gilrs::new() {
                Ok(gilrs) => Some(gilrs),
                Err(e) => {
                    eprintln!("gamepad: {e}");
                    None
                }
            }
        } else {
            None
        };

        Input {
            keyboard: [false; BUTTONS],
            gamepad: [false; BUTTONS],
            awaiting: None,
            gilrs,
            deadzone: settings.deadzone,
        }
    }

    /// Pumps the gamepad backend and snapshots its current button state.
    pub fn poll(&mut self) {
        let dz = self.deadzone;
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };

        while gilrs.next_event().is_some() {}

        let mut state = [false; BUTTONS];
        for (_, pad) in gilrs.gamepads() {
            if !pad.is_connected() {
                continue;
            }

            let x = pad.value(Axis::LeftStickX);
            let y = pad.value(Axis::LeftStickY);
            let (lz, rz) = (pad.value(Axis::LeftZ), pad.value(Axis::RightZ));

            state[4] |= pad.is_pressed(Button::DPadUp) || y > dz;
            state[5] |= pad.is_pressed(Button::DPadRight) || x > dz;
            state[6] |= pad.is_pressed(Button::DPadDown) || y < -dz;
            state[7] |= pad.is_pressed(Button::DPadLeft) || x < -dz;

            state[0] |= pad.is_pressed(Button::Select);
            state[3] |= pad.is_pressed(Button::Start);
            state[8] |= pad.is_pressed(Button::LeftTrigger2) || lz > dz;
            state[9] |= pad.is_pressed(Button::RightTrigger2) || rz > dz;
            state[10] |= pad.is_pressed(Button::LeftTrigger);
            state[11] |= pad.is_pressed(Button::RightTrigger);
            state[12] |= pad.is_pressed(Button::North);
            state[13] |= pad.is_pressed(Button::East);
            state[14] |= pad.is_pressed(Button::South);
            state[15] |= pad.is_pressed(Button::West);
        }

        self.gamepad = state;
    }

    /// Applies the combined keyboard/gamepad state to the emulated pad.
    pub fn apply(&self, joypad: &mut Joypad) {
        for bit in 0..BUTTONS {
            joypad.set_button(bit as u16, self.keyboard[bit] || self.gamepad[bit]);
        }
    }

    pub fn set_deadzone(&mut self, deadzone: f32) {
        self.deadzone = deadzone;
    }

    pub fn begin_rebind(&mut self) {
        self.keyboard = [false; BUTTONS];
        self.gamepad = [false; BUTTONS];
        self.awaiting = Some(0);
    }

    /// Releases every source; used when focus is lost or the machine resets.
    pub fn clear(&mut self) {
        self.keyboard = [false; BUTTONS];
        self.gamepad = [false; BUTTONS];
    }

    /// Handles a keyboard event. Returns true while a rebind prompt is active.
    pub fn key_event(&mut self, code: KeyCode, pressed: bool, settings: &mut Settings) -> bool {
        if let Some(index) = self.awaiting {
            if pressed {
                match code {
                    KeyCode::Escape => self.awaiting = None,
                    KeyCode::Enter => self.advance_rebind(),
                    _ if is_reserved(code) => {}
                    _ => {
                        // Keep bindings unique by clearing any previous owner.
                        for binding in settings.bindings.iter_mut() {
                            if *binding == Some(code) {
                                *binding = None;
                            }
                        }
                        settings.bindings[index] = Some(code);
                        self.advance_rebind();
                    }
                }
            }
            return true;
        }

        for (index, binding) in settings.bindings.iter().enumerate() {
            if *binding == Some(code) {
                self.keyboard[index] = pressed;
                break;
            }
        }

        false
    }

    fn advance_rebind(&mut self) {
        self.awaiting = match self.awaiting {
            Some(index) if index + 1 < BUTTONS => Some(index + 1),
            _ => None,
        };
    }
}
