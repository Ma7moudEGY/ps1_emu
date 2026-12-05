use crate::interconnect::Addressable;

pub struct SyncInfo {
    pub cycles: u32,
    pub hblanks: u32,
    pub in_hblank: bool,
    pub in_vblank: bool,
    pub dot_div: u32,
}

pub struct Timers {
    channels: [TimerChannel; 3],
    prev_hblank: bool,
    prev_vblank: bool,
}

impl Timers {
    pub fn new() -> Self {
        Timers {
            channels: [TimerChannel::new(), TimerChannel::new(), TimerChannel::new()],
            prev_hblank: false,
            prev_vblank: false,
        }
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let index = (offset / 0x10) as usize;
        let reg = offset % 0x10;

        if index > 2 {
            return Addressable::from_u32(0);
        }

        let ch = &mut self.channels[index];

        let val = match reg & !3 {
            0 => ch.counter as u32,
            4 => {
                let m = ch.mode & 0x1fff;
                if reg & 3 == 0 {
                    ch.mode &= !((1 << 11) | (1 << 12));
                }
                m
            }
            8 => ch.target as u32,
            _ => 0,
        };

        Addressable::from_u32(val >> ((reg & 3) * 8))
    }

    pub fn store<T: Addressable>(&mut self, offset: u32, val: T) {
        let index = (offset / 0x10) as usize;
        let reg = offset % 0x10;

        if index > 2 || reg & 3 != 0 {
            return;
        }

        let v = val.as_u32() & 0xffff;
        let ch = &mut self.channels[index];

        match reg {
            0 => ch.counter = v as u16,
            4 => {
                ch.counter = 0;
                ch.mode = (v & 0x3ff) | (1 << 10);
                ch.irq_fired = false;
                ch.free_run = false;
                ch.frac = 0;
            }
            8 => ch.target = v as u16,
            _ => {}
        }
    }

    pub fn sync(&mut self, info: &SyncInfo) -> u32 {
        let hblank_start = info.in_hblank && !self.prev_hblank;
        let vblank_start = info.in_vblank && !self.prev_vblank;
        self.prev_hblank = info.in_hblank;
        self.prev_vblank = info.in_vblank;

        let mut irqs = 0;

        for n in 0..3 {
            if self.channels[n].advance(n, info, hblank_start, vblank_start) {
                irqs |= 1 << n;
            }
        }

        irqs
    }
}

struct TimerChannel {
    counter: u16,
    mode: u32,
    target: u16,
    frac: u32,
    irq_fired: bool,
    free_run: bool,
}

impl TimerChannel {
    fn new() -> Self {
        TimerChannel {
            counter: 0,
            mode: 1 << 10,
            target: 0,
            frac: 0,
            irq_fired: false,
            free_run: false,
        }
    }

    fn advance(
        &mut self,
        index: usize,
        info: &SyncInfo,
        hblank_start: bool,
        vblank_start: bool,
    ) -> bool {
        let sync_en = self.mode & 1 != 0 && !self.free_run;
        let sync_mode = (self.mode >> 1) & 3;

        let (edge, in_blank) = match index {
            0 => (hblank_start, info.in_hblank),
            1 => (vblank_start, info.in_vblank),
            _ => (false, false),
        };

        if sync_en && index < 2 {
            match sync_mode {
                1 | 2 => {
                    if edge {
                        self.counter = 0;
                    }
                }
                3 => {
                    if edge {
                        self.free_run = true;
                    }
                }
                _ => {}
            }
        }

        let sync_en = self.mode & 1 != 0 && !self.free_run;

        let paused = if sync_en {
            if index < 2 {
                match sync_mode {
                    0 => in_blank,
                    1 => false,
                    2 => !in_blank,
                    _ => true,
                }
            } else {
                sync_mode == 0 || sync_mode == 3
            }
        } else {
            false
        };

        let clk = (self.mode >> 8) & 3;

        let ticks = match index {
            0 => {
                if clk & 1 == 1 {
                    let div = info.dot_div.max(1);
                    self.frac += info.cycles;
                    let t = self.frac / div;
                    self.frac %= div;
                    t
                } else {
                    info.cycles
                }
            }
            1 => {
                if clk & 1 == 1 {
                    info.hblanks
                } else {
                    info.cycles
                }
            }
            _ => {
                if clk & 2 != 0 {
                    self.frac += info.cycles;
                    let t = self.frac / 8;
                    self.frac %= 8;
                    t
                } else {
                    info.cycles
                }
            }
        };

        if paused {
            return false;
        }

        let irq_target = self.mode & (1 << 4) != 0;
        let irq_ovf = self.mode & (1 << 5) != 0;
        let reset_at_target = self.mode & (1 << 3) != 0;

        let mut raised = false;

        for _ in 0..ticks {
            self.counter = self.counter.wrapping_add(1);

            let hit_target = self.counter == self.target;
            let hit_ovf = self.counter == 0xffff;

            if hit_target {
                self.mode |= 1 << 11;
                if irq_target && self.fire_irq() {
                    raised = true;
                }
            }

            if hit_ovf {
                self.mode |= 1 << 12;
                if irq_ovf && self.fire_irq() {
                    raised = true;
                }
            }

            if hit_target && reset_at_target {
                self.counter = 0;
            }
        }

        raised
    }

    fn fire_irq(&mut self) -> bool {
        let repeat = self.mode & (1 << 6) != 0;
        let toggle = self.mode & (1 << 7) != 0;

        if !repeat && self.irq_fired {
            return false;
        }
        self.irq_fired = true;

        if toggle {
            self.mode ^= 1 << 10;
            self.mode & (1 << 10) == 0
        } else {

            true
        }
    }
}