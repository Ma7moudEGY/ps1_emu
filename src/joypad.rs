
use std::collections::VecDeque;

use crate::interconnect::Addressable;
use crate::memcard::MemoryCard;

/// Cycles between writing a byte and its reply / ACK appearing.
const ACK_DELAY: u32 = 1100;
/// Cycles /ACK stays asserted (JOY_STAT bit 7).
const ACK_LENGTH: u32 = 100;

struct Pending {
    cycles: u32,
    reply: u8,
    ack: bool,
}

pub struct Joypad {
    rx: VecDeque<u8>,
    mode: u16,
    ctrl: u16,
    baud: u16,
    /// Button state, 0 = pressed.
    buttons: u16,
    /// Position inside the current pad conversation.
    phase: u8,
    /// Set after the memory-card address byte selects slot 1.
    card_active: bool,
    card: Option<MemoryCard>,
    pending: Option<Pending>,
    ack_timer: u32,
    /// JOY_STAT bit 9.
    irq_flag: bool,
    /// True once this flag has already raised IRQ7.
    irq_raised: bool,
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
            card_active: false,
            card: None,
            pending: None,
            ack_timer: 0,
            irq_flag: false,
            irq_raised: false,
        }
    }

    /// Attaches (or removes) the slot-1 memory card.
    pub fn set_card(&mut self, card: Option<MemoryCard>) {
        self.card = card;
        self.card_active = false;
    }

    pub fn card_mut(&mut self) -> Option<&mut MemoryCard> {
        self.card.as_mut()
    }

    /// Resets serial state for a console reset, keeping the card data.
    pub fn reset_console(&mut self) {
        self.reset_serial();
        self.buttons = 0xffff;
        if let Some(card) = &mut self.card {
            card.reset_console();
        }
    }

    fn reset_serial(&mut self) {
        self.rx.clear();
        self.mode = 0;
        self.ctrl = 0;
        self.baud = 0;
        self.phase = 0;
        self.card_active = false;
        self.pending = None;
        self.ack_timer = 0;
        self.irq_flag = false;
        self.irq_raised = false;
    }

    fn stat(&self) -> u32 {
        let mut s = 0u32;

        if self.pending.is_none() {
            s |= 1 << 0; // TX ready
            s |= 1 << 2; // TX finished
        }
        if !self.rx.is_empty() {
            s |= 1 << 1; // RX FIFO not empty
        }
        if self.ack_timer > 0 {
            s |= 1 << 7; // /ACK input level
        }
        if self.irq_flag {
            s |= 1 << 9;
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
                // TXEN must be set for anything to be sent
                if self.ctrl & 1 != 0 {
                    let select = self.ctrl & (1 << 1) != 0;
                    let port1 = self.ctrl & (1 << 13) == 0;

                    let (reply, ack) = if select && port1 {
                        self.transfer(v as u8)
                    } else {
                        (0xff, false) // nothing connected / not selected
                    };

                    self.pending = Some(Pending {
                        cycles: ACK_DELAY,
                        reply,
                        ack,
                    });
                }
            }
            8 => self.mode = v as u16,
            0xa => {
                if v & 0x40 != 0 {
                    // soft reset
                    self.reset_serial();
                    if let Some(card) = &mut self.card {
                        card.reset_transfer();
                    }
                } else {
                    // changing /SELECT restarts the pad conversation
                    let was_selected = self.ctrl & (1 << 1) != 0;
                    let now_selected = v & (1 << 1) != 0;
                    if was_selected != now_selected {
                        self.phase = 0;
                        self.card_active = false;
                        if let Some(card) = &mut self.card {
                            card.reset_transfer();
                        }
                    }

                    // bit 4 acknowledges the IRQ flag, it is not stored
                    if v & 0x10 != 0 {
                        self.irq_flag = false;
                        self.irq_raised = false;
                    }

                    self.ctrl = (v as u16) & !0x10;
                }
            }
            0xe => self.baud = v as u16,
            _ => {}
        }
    }

    /// Returns (reply byte, whether the device acknowledges this byte).
    fn transfer(&mut self, out: u8) -> (u8, bool) {
        if self.card_active {
            return match &mut self.card {
                Some(card) => card.transfer(out),
                None => (0xff, false),
            };
        }

        match (self.phase, out) {
            // address byte: the pad answers with high-Z (FF)
            (0, 0x01) => {
                self.phase = 1;
                (0xff, true)
            }
            // memory card address: hand the whole conversation to the card
            (0, 0x81) => {
                if let Some(card) = &mut self.card {
                    card.reset_transfer();
                    self.card_active = true;
                    card.transfer(out)
                } else {
                    self.phase = 5;
                    (0xff, false)
                }
            }
            // read command: ID low byte, 0x41 = digital pad
            (1, 0x42) => {
                self.phase = 2;
                (0x41, true)
            }
            // ID high byte
            (2, _) => {
                self.phase = 3;
                (0x5a, true)
            }
            // buttons, low byte
            (3, _) => {
                self.phase = 4;
                ((self.buttons & 0xff) as u8, true)
            }
            // buttons, high byte: last byte, no ACK
            (4, _) => {
                self.phase = 5;
                ((self.buttons >> 8) as u8, false)
            }
            _ => (0xff, false),
        }
    }

    /// Advances time. Returns true when IRQ7 should be raised.
    pub fn sync(&mut self, cycles: u32) -> bool {
        if self.ack_timer > 0 {
            self.ack_timer = self.ack_timer.saturating_sub(cycles);
        }

        if let Some(mut p) = self.pending.take() {
            if p.cycles > cycles {
                p.cycles -= cycles;
                self.pending = Some(p);
            } else {
                if self.rx.len() < 8 {
                    self.rx.push_back(p.reply);
                }
                if p.ack {
                    self.ack_timer = ACK_LENGTH;
                    self.irq_flag = true;
                }
            }
        }

        // IRQ7 fires once per flag, and only while enabled in JOY_CTRL bit 12
        if self.irq_flag && !self.irq_raised && self.ctrl & (1 << 12) != 0 {
            self.irq_raised = true;
            return true;
        }

        false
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