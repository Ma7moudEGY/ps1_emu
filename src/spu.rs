use crate::interconnect::Addressable;

const SPU_RAM_SIZE: usize = 512 * 1024;

const REG_SIZE: usize = 640;

const TRANSFER_ADDR: usize = 0x1a6;
const TRANSFER_FIFO: usize = 0x1a8;
const SPUCNT: usize = 0x1aa;
const SPUSTAT: usize = 0x1ae;

pub struct Spu {
    regs: [u8; REG_SIZE],
    ram: Vec<u8>,
    addr: u32,
}

impl Spu {
    pub fn new() -> Self {
        Spu {
            regs: [0; REG_SIZE],
            ram: vec![0; SPU_RAM_SIZE],
            addr: 0,
        }
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        self.regs[SPUSTAT] = self.regs[SPUCNT] & 0x3f;
        self.regs[SPUSTAT + 1] = 0;

        let mut v = 0u32;
        for i in 0..T::width() as u32 {
            let o = (offset + i) as usize;
            if o < REG_SIZE {
                v |= (self.regs[o] as u32) << (8 * i);
            }
        }

        Addressable::from_u32(v)
    }

    pub fn store<T: Addressable>(&mut self, offset: u32, val: T) {
        let v = val.as_u32();
        let width = T::width() as u32;

        for i in 0..width {
            let o = (offset + i) as usize;
            if o < REG_SIZE {
                self.regs[o] = (v >> (8 * i)) as u8;
            }
        }

        let start = offset as usize;
        let end = start + width as usize;

        if start <= TRANSFER_ADDR && TRANSFER_ADDR < end {
            let reg = self.regs[TRANSFER_ADDR] as u32 | ((self.regs[TRANSFER_ADDR + 1] as u32) << 8);
            self.addr = reg * 8;
        }

        if start <= TRANSFER_FIFO && TRANSFER_FIFO < end {
            let lo = self.regs[TRANSFER_FIFO];
            let hi = self.regs[TRANSFER_FIFO + 1];
            self.write_ram(lo);
            self.write_ram(hi);
        }
    }

    pub fn dma_write(&mut self, word: u32) {
        for i in 0..4 {
            self.write_ram((word >> (8 * i)) as u8);
        }
    }

    pub fn dma_read(&mut self) -> u32 {
        let mut w = 0u32;
        for i in 0..4 {
            w |= (self.read_ram() as u32) << (8 * i);
        }
        w
    }

    fn write_ram(&mut self, byte: u8) {
        let a = self.addr as usize & (SPU_RAM_SIZE - 1);
        self.ram[a] = byte;
        self.addr = self.addr.wrapping_add(1);
    }

    fn read_ram(&mut self) -> u8 {
        let a = self.addr as usize & (SPU_RAM_SIZE - 1);
        let b = self.ram[a];
        self.addr = self.addr.wrapping_add(1);
        b
    }
}