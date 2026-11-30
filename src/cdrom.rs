use std::collections::VecDeque;

use crate::interconnect::Addressable;

pub struct CdRom {
    index: u8,
    params: Vec<u8>,
    result: VecDeque<u8>,
    int_flags: u8,
    int_mask: u8,
    pending: VecDeque<(u8, Vec<u8>)>,
    delay: u32,
    busy: bool,
}

impl CdRom {
    pub fn new() -> Self {
        CdRom {
            index: 0,
            params: Vec::new(),
            result: VecDeque::new(),
            int_flags: 0,
            int_mask: 0x1f,
            pending: VecDeque::new(),
            delay: 0,
            busy: false,
        }
    }

    pub fn irq(&self) -> bool {
        self.int_mask & self.int_flags & 0x1f != 0
    }

    fn status(&self) -> u8 {
        let mut r = self.index;

        if self.params.is_empty() {
            r |= 1 << 3;
        }

        if self.params.len() < 16 {
            r |= 1 << 4;
        }

        if !self.result.is_empty() {
            r |= 1 << 5;
        }

        if self.busy {
            r |= 1 << 7;
        }

        r
    }

    fn load_byte(&mut self, offset: u32) -> u8 {
        match offset {
            0 => self.status(),
            1 => {
                let b = self.result.pop_front().unwrap_or(0);
                println!("rd {:02x} left {}", b, self.result.len());
                b
            }
            2 => 0,
            3 => {
                if self.index & 1 == 1 {
                    self.int_flags | 0xe0
                } else {
                    self.int_mask | 0xe0
                }
            }
            _ => 0,
        }
    }

    fn store_byte(&mut self, offset: u32, val: u8) {
        match offset {
            0 => self.index = val & 3,
            1 => {
                if self.index == 0 {
                    println!("cmd {:02x} params {:02x?}", val, self.params);
                    self.command(val);
                }
            }
            2 => match self.index {
                0 => {
                    if self.params.len() < 16 {
                        self.params.push(val);
                    }
                }
                1 => self.int_mask = val & 0x1f,
                _ => {}
            },
            3 => {
                if self.index == 1 {
                    // println!("hclrctl <- {:02x} flags {:02x}", val, self.int_flags);
                    self.int_flags &= !(val & 0x1f);
                }
            }
            _ => {}
        }
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let mut v = 0u32;
        for i in 0..T::width() as u32 {
            v |= (self.load_byte(offset + i) as u32) << (8 * i);
        }
        Addressable::from_u32(v)
    }

    pub fn store<T: Addressable>(&mut self, offset: u32, val: T) {
        let val = val.as_u32();
        for i in 0..T::width() as u32 {
            self.store_byte(offset + i, (val >> (8 * i)) as u8);
        }
    }

    fn command(&mut self, cmd: u8) {
        let params: Vec<u8> = self.params.drain(..).collect();

        match cmd {
            0x19 => match params.first() {
                Some(0x20) => {
                    self.respond(3, vec![0x97, 0x01, 0x10, 0xc2]);
                }
                _ => todo!("unhandled_cdrom_subcommand_params_{:02x?}", params),
            },
            _ => todo!("unhandled_cdrom_command_{:02x}_params_{:02x?}", cmd, params),
        }
    }

    fn respond(&mut self, irq: u8, bytes: Vec<u8>) {
        self.pending.push_back((irq, bytes));
        self.delay = 15_000;
        self.busy = true;
    }

    pub fn sync(&mut self, cycles: u32) {
        if !self.busy {
            return;
        }
        if self.delay > cycles {
            self.delay -= cycles;
            return;
        }
        self.delay = 0;
        self.busy = false;

        if self.int_flags == 0 {
            if let Some((irq, bytes)) = self.pending.pop_front() {
                println!("irq {} result {:02x?}", irq, bytes);
                self.int_flags = irq;
                self.result = bytes.into_iter().collect();
            }
        }
    }
}
