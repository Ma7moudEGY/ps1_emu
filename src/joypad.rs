use std::collections::VecDeque;

use crate::interconnect::Addressable;

pub struct Joypad {
    rx: VecDeque<u8>,
    mode: u16,
    ctrl: u16,
    baud: u16,
    buttons: u16,
    phase: u8,
}

impl Joypad {
    pub fn new() -> Self {
        Joypad {
            rx: VecDeque::new(),
            mode: 0,
            ctrl: 0,
            baud: 0,
            buttons: 0xffff,
            phase: 0,
        }
    }

    fn stat(&self) -> u32 {
        let mut s = 0b101;
        if !self.rx.is_empty() {
            s |= 1 << 1;
        }
        s
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let v = match offset {
            0 => self.rx.pop_front().unwrap_or(0xff) as u32,
            4 => self.stat(),
            8 => self.mode as u32,
            0xa => self.ctrl as u32,
            0xe => self.baud as u32,
            _ => 0,
        };
        Addressable::from_u32(v)
    }

    pub fn store<T: Addressable>(&mut self, offset: u32, val: T) {
        let v = val.as_u32();
        match offset {
            0 => {
                if self.ctrl & 1 != 0 {
                    let reply = self.transfer(v as u8);
                    self.rx.push_back(reply);
                }
            }
            8 => self.mode = v as u16,
            0xa => {
                if v & 0x40 != 0 {
                    // reset
                    self.rx.clear();
                    self.mode = 0;
                    self.ctrl = 0;
                    self.baud = 0;
                    self.phase = 0;
                } else {
                    // bit 4 (ack) is self-clearing
                    self.ctrl = (v as u16) & !0x10;
                }
            }
            0xe => self.baud = v as u16,
            _ => {}
        }
    }

    fn transfer(&mut self, out: u8) -> u8 {
        match (self.phase, out) {
            (_, 0x01) => {
                self.phase = 1;
                0x41
            }
            (1, 0x42) => {
                self.phase = 2;
                0x5a
            }
            (2, 0x00) => {
                self.phase = 3;
                (self.buttons & 0xff) as u8
            }
            (3, 0x00) => {
                self.phase = 4;
                (self.buttons >> 8) as u8
            }
            _ => 0xff,
        }
    }

    pub fn set_button(&mut self, bit: u16, pressed: bool) {
        if pressed {
            self.buttons &= !(1 << bit);
        } else {
            self.buttons |= 1 << bit;
        }
    }

    pub fn reset_buttons(&mut self) {
        self.buttons = 0xffff;
    }
}
