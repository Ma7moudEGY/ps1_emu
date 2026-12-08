use crate::{
    cdrom::CdRom,
    dma::{Direction, Dma, Port, Step, Sync},
    gpu::Gpu,
    interrupts::InterruptControl,
    joypad::Joypad,
    mdec::Mdec,
    memory::{Bios, Ram},
    spu::Spu,
    timers::{SyncInfo, Timers},
};

pub struct Interconnect {
    bios: Bios,
    ram: Ram,
    scratchpad: Ram,
    dma: Dma,
    gpu: Gpu,
    interrupt_control: InterruptControl,
    timers: Timers,
    cdrom: CdRom,
    joypad: Joypad,
    spu: Spu,
    mdec: Mdec,
    mem_ctrl: [u32; 9],
    prev_vblank: bool,
    prev_dma_irq: bool,
    prev_cdrom_irq: bool,
}

impl Interconnect {
    pub fn new(
        bios: Bios,
        ram: Ram,
        dma: Dma,
        gpu: Gpu,
        interrupt_control: InterruptControl,
        timers: Timers,
        cdrom: CdRom,
        joypad: Joypad,
        spu: Spu,
    ) -> Self {
        Interconnect {
            bios: bios,
            ram: ram,
            scratchpad: Ram::with_size(1024),
            dma: dma,
            gpu: gpu,
            interrupt_control: interrupt_control,
            timers: timers,
            cdrom: cdrom,
            joypad: joypad,
            spu: spu,
            mdec: Mdec::new(),
            mem_ctrl: [
                0x1f000000, 0x1f802000, 0x0013243f, 0x00003022, 0x0013243f, 0x200931e1, 0x00020843,
                0x00070777, 0x00031125,
            ],
            prev_vblank: false,
            prev_dma_irq: false,
            prev_cdrom_irq: false,
        }
    }

    /// Re-initialises all devices, keeping the loaded BIOS and disc.
    pub fn reset(&mut self) {
        self.ram = Ram::new();
        self.scratchpad = Ram::with_size(1024);
        self.dma = Dma::new();
        self.gpu = Gpu::new();
        self.interrupt_control = InterruptControl::new();
        self.timers = Timers::new();

        let disc = self.cdrom.take_disc();
        self.cdrom = CdRom::new(disc);

        self.joypad.reset_console();
        self.spu = Spu::new();
        self.mdec = Mdec::new();
        self.mem_ctrl = [
            0x1f000000, 0x1f802000, 0x0013243f, 0x00003022, 0x0013243f, 0x200931e1, 0x00020843,
            0x00070777, 0x00031125,
        ];
        self.prev_vblank = false;
        self.prev_dma_irq = false;
        self.prev_cdrom_irq = false;
    }

    pub fn load<T: Addressable>(&mut self, addr: u32) -> T {
        let abs_addr = map::mask_region(addr);

        if let Some(offset) = map::RAM.contains(abs_addr) {
            return self.ram.load(offset & map::RAM_MIRROR_MASK);
        }
        if let Some(offset) = map::BIOS.contains(abs_addr) {
            return self.bios.load(offset);
        }
        if let Some(offset) = map::SCRATCHPAD.contains(abs_addr) {
            return self.scratchpad.load(offset);
        }
        if let Some(offset) = map::IRQ_CONTROL.contains(abs_addr) {
            return self.interrupt_control.load(offset);
        }

        if let Some(offset) = map::DMA.contains(abs_addr) {
            return Addressable::from_u32(self.dma_reg(offset));
        }

        if let Some(offset) = map::GPU.contains(abs_addr) {
            return self.gpu.load(offset);
        }

        if let Some(offset) = map::TIMERS.contains(abs_addr) {
            return self.timers.load(offset);
        }

        if let Some(offset) = map::SPU.contains(abs_addr) {
            return self.spu.load(offset);
        }

        if let Some(_) = map::EXPANSION_1.contains(abs_addr) {
            return Addressable::from_u32(!0);
        }

        if let Some(offset) = map::CDROM.contains(abs_addr) {
            return self.cdrom.load(offset);
        }

        if let Some(offset) = map::JOYPAD.contains(abs_addr) {
            return self.joypad.load(offset);
        }

        if let Some(offset) = map::MDEC.contains(abs_addr) {
            return Addressable::from_u32(self.mdec.load(offset));
        }

        if let Some(offset) = map::SYS_CONTROL.contains(abs_addr) {
            let index = (offset / 4) as usize;
            let shift = (offset % 4) * 8;
            return Addressable::from_u32(self.mem_ctrl[index] >> shift);
        }

        todo!("unhandled_load_32_at_address_{:08x}", addr);
    }

    pub fn store<T: Addressable>(&mut self, addr: u32, val: T) {
        let abs_addr = map::mask_region(addr);

        if let Some(offset) = map::RAM.contains(abs_addr) {
            self.ram.store(offset & map::RAM_MIRROR_MASK, val);
            return;
        }

        if let Some(offset) = map::SCRATCHPAD.contains(abs_addr) {
            self.scratchpad.store(offset, val);
            return;
        }

        if let Some(offset) = map::IRQ_CONTROL.contains(abs_addr) {
            return self.interrupt_control.store(offset, val);
        }

        if let Some(offset) = map::DMA.contains(abs_addr) {
            return self.set_dma_reg(offset, val);
        }

        if let Some(offset) = map::GPU.contains(abs_addr) {
            return self.gpu.store(offset, val);
        }

        if let Some(offset) = map::TIMERS.contains(abs_addr) {
            return self.timers.store(offset, val);
        }

        if let Some(offset) = map::SPU.contains(abs_addr) {
            self.spu.store(offset, val);
            return;
        }

        if let Some(x) = map::CACHE_CONTROL.contains(abs_addr) {
            println!("writing_{:08x}_to_cache_control", x);
            return;
        }

        if let Some(offset) = map::SYS_CONTROL.contains(abs_addr) {
            if T::width() == AccessWidth::Word {
                let index = (offset / 4) as usize;
                match offset {
                    0 if val.as_u32() != 0x1f000000 => todo!("bad_expansion_1_base_address"),
                    4 if val.as_u32() != 0x1f802000 => todo!("bad_expansion_2_base_address"),
                    _ => {}
                }
                self.mem_ctrl[index] = val.as_u32();
            }
            return;
        }

        if let Some(offset) = map::RAM_SIZE.contains(abs_addr) {
            println!("ignoring_write_to_RAM_SIZE_register_{:x}", offset);
            return;
        }

        if let Some(offset) = map::EXPANSION_2.contains(abs_addr) {
            println!("unhandled_write_to_EXPANSION_2_register_{:x}", offset);
            return;
        }

        if let Some(offset) = map::CDROM.contains(abs_addr) {
            self.cdrom.store(offset, val);
            return;
        }

        if let Some(offset) = map::JOYPAD.contains(abs_addr) {
            self.joypad.store(offset, val);
            return;
        }

        if let Some(offset) = map::MDEC.contains(abs_addr) {
            self.mdec.store(offset, val.as_u32());
            return;
        }

        todo!(
            "unhandled_store_into_address_{:08x}:_{:08x}",
            addr,
            val.as_u32()
        );
    }

    fn dma_reg<T: Addressable>(&self, offset: u32) -> T {
        let word_offset = offset & !3;
        let shift = (offset & 3) * 8;
        let major = (word_offset & 0x70) >> 4;
        let minor = word_offset & 0xf;

        let res = match major {
            0..=6 => {
                let channel = self.dma.channel(Port::from_index(major));

                match minor {
                    0 => channel.base(),
                    4 => channel.block_control(),
                    8 => channel.control(),
                    _ => todo!("uhandled_DMA_read_at_{:x}", offset),
                }
            }

            7 => match minor {
                0 => self.dma.control(),
                4 => self.dma.interrupt(),
                _ => todo!("uhandled_DMA_read_at_{:x}", offset),
            },

            _ => todo!("uhandled_DMA_read_at_{:x}", offset),
        };

        Addressable::from_u32(res >> shift)
    }

    fn set_dma_reg<T: Addressable>(&mut self, offset: u32, val: T) {
        let word_offset = offset & !3;
        let shift = (offset & 3) * 8;
        let width_mask = match T::width() {
            AccessWidth::Byte => 0xFFu32,
            AccessWidth::HalfWord => 0xFFFF,
            AccessWidth::Word => 0xFFFF_FFFF,
        };
        let mask = width_mask << shift;
        let val = (val.as_u32() & width_mask) << shift;

        let major = (word_offset & 0x70) >> 4;
        let minor = word_offset & 0xf;

        let active_port = match major {
            0..=6 => {
                let port = Port::from_index(major);
                let channel = self.dma.channel_mut(port);

                match minor {
                    0 => {
                        let merged = (channel.base() & !mask) | (val & mask);
                        channel.set_base(merged);
                    }
                    4 => {
                        let merged = (channel.block_control() & !mask) | (val & mask);
                        channel.set_block_control(merged);
                    }
                    8 => {
                        let merged = (channel.control() & !mask) | (val & mask);
                        channel.set_control(merged);
                    }
                    _ => todo!("uhandled_DMA_write_at_{:x}:_{:08x}", offset, val),
                }

                if channel.active() { Some(port) } else { None }
            }

            7 => {
                match minor {
                    0 => {
                        let merged = (self.dma.control() & !mask) | (val & mask);
                        self.dma.set_control(merged);
                    }
                    4 => {
                        let merged = (self.dma.interrupt() & !mask) | (val & mask);
                        self.dma.set_interrupt(merged);
                    }
                    _ => todo!("uhandled_DMA_write_at_{:x}:_{:08x}", offset, val),
                }

                None
            }
            _ => todo!("uhandled_DMA_write_at_{:x}:_{:08x}", offset, val),
        };

        if let Some(port) = active_port {
            self.do_dma(port);
        }
    }

    fn do_dma(&mut self, port: Port) {
        match self.dma.channel(port).sync() {
            Sync::LinkedList => self.do_dma_linked_list(port),
            _ => self.do_dma_block(port),
        }
    }

    fn do_dma_block(&mut self, port: Port) {
        let channel = self.dma.channel_mut(port);

        let increment = match channel.step() {
            Step::Increment => 4,
            Step::Decrement => -4i32 as u32,
        };

        let mut addr = channel.base();

        // let mut remsz = if port == Port::CdRom {
        //     (self.cdrom.data_len() / 4) as u32
        // } else {
        //     match channel.transfer_size() {
        //         Some(n) => n,
        //         None => panic!("couldn't_figure_out_DMA_block_transfer_size"),
        //     }
        // };

        let mut remsz = match channel.transfer_size() {
            Some(n) => n,
            None => panic!("couldn't_figure_out_DMA_block_transfer_size"),
        };

        if port == Port::CdRom {
            // trace removed
        }

        while remsz > 0 {
            let cur_addr = addr & 0x1ffffc;

            match channel.dir() {
                Direction::FromRam => {
                    let src_word = self.ram.load(cur_addr);

                    match port {
                        Port::Gpu => self.gpu.gp0(src_word),
                        Port::MdecIn => self.mdec.write_word(src_word),
                        Port::Spu => self.spu.dma_write(src_word),
                        _ => todo!("unhandled_DMA_destination_port_{}", port as u8),
                    }
                }
                Direction::ToRam => {
                    let src_word = match port {
                        Port::Otc => match remsz {
                            1 => 0xffffff,
                            _ => addr.wrapping_sub(4) & 0x1fffff,
                        },
                        Port::Gpu => self.gpu.dma_read(),
                        Port::CdRom => {
                            let mut w = 0u32;
                            for i in 0..4 {
                                w |= (self.cdrom.pop_byte() as u32) << (8 * i);
                            }
                            w
                        }
                        Port::MdecOut => self.mdec.read_word(),
                        Port::Spu => self.spu.dma_read(),
                        _ => todo!("unhandled_DMA_source_port_{}", port as u8),
                    };

                    self.ram.store(cur_addr, src_word);
                }
            }

            addr = addr.wrapping_add(increment);
            remsz -= 1;
        }
        self.dma.complete(port);
    }

    fn do_dma_linked_list(&mut self, port: Port) {
        let channel = self.dma.channel_mut(port);
        let mut addr = channel.base() & 0x1ffffc;

        if channel.dir() == Direction::ToRam {
            panic!("Invalid_DMA_direction_for_LinkedList_mode");
        }

        if port != Port::Gpu {
            todo!("attemped_LinkedList_DMA_on_port_{}", port as u8);
        }

        loop {
            let header: u32 = self.ram.load(addr);
            let mut remsz = header >> 24;

            while remsz > 0 {
                addr = (addr + 4) & 0x1ffffc;

                let command = self.ram.load(addr);

                self.gpu.gp0(command);

                remsz -= 1;
            }

            if header & 0x800000 != 0 {
                break;
            }

            addr = header & 0x1ffffc;
        }

        self.dma.complete(port);
    }

    pub fn gpu_mut(&mut self) -> &mut Gpu {
        &mut self.gpu
    }

    pub fn gpu_draw_count(&self) -> u64 {
        self.gpu.draw_count()
    }

    pub fn joypad_mut(&mut self) -> &mut Joypad {
        &mut self.joypad
    }

    pub fn cdrom_mut(&mut self) -> &mut CdRom {
        &mut self.cdrom
    }

    pub fn spu_take_samples(&mut self) -> Vec<f32> {
        self.spu.take_output()
    }

    pub fn sync(&mut self, cycles: u32) {
        self.gpu.sync(cycles);
        self.cdrom.sync(cycles);

        let cd_audio = self.cdrom.take_audio();
        self.spu.push_cd_audio(&cd_audio);
        self.spu.sync(cycles);

        if self.gpu.in_vblank && !self.prev_vblank {
            self.interrupt_control.raise(0);
        }
        self.prev_vblank = self.gpu.in_vblank;

        if self.joypad.sync(cycles) {
            self.interrupt_control.raise(7);
        }

        let info = SyncInfo {
            cycles,
            hblanks: self.gpu.take_hblanks(),
            in_hblank: self.gpu.in_hblank(),
            in_vblank: self.gpu.in_vblank,
            dot_div: self.gpu.dot_divisor(),
        };
        let timer_irqs = self.timers.sync(&info);

        for n in 0..3 {
            if timer_irqs & (1 << n) != 0 {
                self.interrupt_control.raise(4 + n);
            }
        }

        let dma_irq = self.dma.irq();
        if dma_irq && !self.prev_dma_irq {
            self.interrupt_control.raise(3);
        }
        self.prev_dma_irq = dma_irq;

        let cdrom_irq = self.cdrom.irq();
        if cdrom_irq && !self.prev_cdrom_irq {
            self.interrupt_control.raise(2);
        }
        self.prev_cdrom_irq = cdrom_irq;
    }

    pub fn interrupt_pending(&self) -> bool {
        self.interrupt_control.pending()
    }

    pub fn irq_debug(&self) -> (u32, u32) {
        self.interrupt_control.debug()
    }
}

mod map {
    pub struct Range(u32, u32);
    pub const REGION_MASK: [u32; 8] = [
        0xffffffff, 0xffffffff, 0xffffffff, 0xffffffff, 0x7fffffff, 0x1fffffff, 0xffffffff,
        0xffffffff,
    ];

    pub fn mask_region(addr: u32) -> u32 {
        let index = (addr >> 29) as usize;

        addr & REGION_MASK[index]
    }

    impl Range {
        pub fn contains(self, addr: u32) -> Option<u32> {
            let Range(start, length) = self;

            if addr >= start && addr < start + length {
                Some(addr - start)
            } else {
                None
            }
        }
    }

    pub const RAM: Range = Range(0x00000000, 8 * 1024 * 1024);

    pub const BIOS: Range = Range(0x1fc00000, 512 * 1024);

    pub const SCRATCHPAD: Range = Range(0x1f800000, 1024);

    pub const SYS_CONTROL: Range = Range(0x1f801000, 36);

    pub const RAM_SIZE: Range = Range(0x1f801060, 4);

    pub const SPU: Range = Range(0x1f801c00, 640);

    pub const CACHE_CONTROL: Range = Range(0xfffe0130, 4);

    pub const EXPANSION_1: Range = Range(0x1f000000, 8 * 1024 * 1024);

    pub const EXPANSION_2: Range = Range(0x1f802000, 66);

    pub const IRQ_CONTROL: Range = Range(0x1f801070, 8);

    pub const TIMERS: Range = Range(0x1f801100, 0x30);

    pub const DMA: Range = Range(0x1f801080, 0x80);

    pub const GPU: Range = Range(0x1f801810, 0x8);

    pub const CDROM: Range = Range(0x1f801800, 4);

    pub const JOYPAD: Range = Range(0x1f801040, 16);

    pub const MDEC: Range = Range(0x1f801820, 8);

    pub const RAM_MIRROR_MASK: u32 = (2 * 1024 * 1024) - 1;
}


#[derive(PartialEq, Eq, Debug)]
pub enum AccessWidth {
    Byte = 1,
    HalfWord = 2,
    Word = 4,
}

pub trait Addressable {
    fn width() -> AccessWidth;
    fn from_u32(v: u32) -> Self;
    fn as_u32(&self) -> u32;
}

impl Addressable for u8 {
    fn width() -> AccessWidth {
        AccessWidth::Byte
    }

    fn from_u32(v: u32) -> Self {
        v as u8
    }

    fn as_u32(&self) -> u32 {
        *self as u32
    }
}

impl Addressable for u16 {
    fn width() -> AccessWidth {
        AccessWidth::HalfWord
    }

    fn from_u32(v: u32) -> Self {
        v as u16
    }

    fn as_u32(&self) -> u32 {
        *self as u32
    }
}

impl Addressable for u32 {
    fn width() -> AccessWidth {
        AccessWidth::Word
    }

    fn from_u32(v: u32) -> Self {
        v
    }

    fn as_u32(&self) -> u32 {
        *self
    }
}
