use std::collections::VecDeque;

use crate::interconnect::Addressable;

pub struct Joypad {
    rx: VecDeque<u8>,
    mode: u16,
    ctrl: u16,
    baud: u16,
}

impl Joypad {
    pub fn new() -> Self {
        Joypad { rx: VecDeque::new(), mode: 0, ctrl: 0, baud: 0 }
    }

    fn stat(&self) -> u32 {
        let mut s = 0b101; // bit0 TX ready, bit2 TX finished
        if !self.rx.is_empty() {
            s |= 1 << 1; // RX FIFO not empty
        }
        s // bit7 (DSR/ACK) stays 0: no device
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
                // transfer only happens when TXEN (ctrl bit 0) is set
                if self.ctrl & 1 != 0 {
                    self.rx.push_back(0xff); // no controller: line idles high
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
                } else {
                    // bit 4 (ack) is self-clearing
                    self.ctrl = (v as u16) & !0x10;
                }
            }
            0xe => self.baud = v as u16,
            _ => {}
        }
    }
}