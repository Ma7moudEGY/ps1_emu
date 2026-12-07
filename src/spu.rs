use std::collections::VecDeque;

use crate::interconnect::Addressable;

const SPU_RAM_SIZE: usize = 512 * 1024;

const REG_SIZE: usize = 640;

const TRANSFER_ADDR: usize = 0x1a6;
const TRANSFER_FIFO: usize = 0x1a8;
const SPUCNT: usize = 0x1aa;

const NUM_VOICES: usize = 24;
/// 33868800 / 44100
const CYCLES_PER_SAMPLE: u32 = 768;
const SAMPLES_PER_BLOCK: u32 = 28;

/// `(f0, f1)` for each of the five SPU-ADPCM filters.
const FILTER: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];

/// 4-point Gaussian interpolation table from psx-spx.
const GAUSS: [i32; 512] = [
    -1, -1, -1, -1, -1, -1, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1,
    0, 0, 0, 0, 0, 0, 0, 1,
    1, 1, 1, 2, 2, 2, 3, 3,
    3, 4, 4, 5, 5, 6, 7, 7,
    8, 9, 9, 10, 11, 12, 13, 14,
    15, 16, 17, 18, 19, 21, 22, 24,
    25, 27, 28, 30, 32, 33, 35, 37,
    39, 41, 44, 46, 48, 51, 53, 56,
    58, 61, 64, 67, 70, 73, 77, 80,
    84, 87, 91, 95, 99, 103, 107, 111,
    116, 120, 125, 130, 135, 140, 145, 150,
    156, 161, 167, 173, 179, 186, 192, 199,
    205, 212, 219, 227, 234, 242, 250, 257,
    266, 274, 283, 291, 300, 309, 319, 328,
    338, 348, 358, 369, 379, 390, 401, 412,
    424, 436, 448, 460, 473, 485, 498, 512,
    525, 539, 553, 567, 582, 597, 612, 627,
    643, 659, 675, 692, 708, 726, 743, 761,
    779, 797, 816, 835, 854, 874, 894, 914,
    935, 956, 977, 999, 1020, 1043, 1066, 1089,
    1112, 1136, 1160, 1184, 1209, 1234, 1260, 1286,
    1312, 1339, 1366, 1394, 1422, 1450, 1479, 1508,
    1537, 1567, 1598, 1628, 1660, 1691, 1723, 1756,
    1789, 1822, 1856, 1890, 1924, 1959, 1995, 2031,
    2067, 2104, 2141, 2179, 2217, 2256, 2295, 2334,
    2374, 2415, 2456, 2497, 2539, 2582, 2624, 2668,
    2712, 2756, 2801, 2846, 2892, 2938, 2985, 3032,
    3079, 3128, 3176, 3225, 3275, 3325, 3376, 3427,
    3479, 3531, 3584, 3637, 3691, 3745, 3799, 3855,
    3910, 3967, 4023, 4081, 4138, 4197, 4255, 4315,
    4374, 4435, 4495, 4557, 4619, 4681, 4744, 4807,
    4871, 4935, 5000, 5065, 5131, 5197, 5264, 5332,
    5399, 5468, 5536, 5606, 5676, 5746, 5817, 5888,
    5959, 6032, 6104, 6177, 6251, 6325, 6400, 6475,
    6550, 6626, 6702, 6779, 6856, 6934, 7012, 7091,
    7170, 7249, 7329, 7409, 7490, 7571, 7653, 7735,
    7817, 7900, 7983, 8066, 8150, 8234, 8319, 8404,
    8489, 8575, 8661, 8748, 8834, 8922, 9009, 9097,
    9185, 9273, 9362, 9451, 9541, 9630, 9720, 9811,
    9901, 9992, 10083, 10174, 10266, 10358, 10450, 10542,
    10635, 10727, 10820, 10913, 11007, 11100, 11194, 11288,
    11382, 11476, 11571, 11665, 11760, 11855, 11950, 12045,
    12140, 12236, 12331, 12427, 12522, 12618, 12714, 12809,
    12905, 13001, 13097, 13193, 13289, 13385, 13481, 13577,
    13673, 13769, 13865, 13961, 14056, 14152, 14248, 14343,
    14439, 14534, 14630, 14725, 14820, 14915, 15010, 15104,
    15199, 15293, 15387, 15481, 15575, 15669, 15762, 15855,
    15948, 16041, 16133, 16226, 16317, 16409, 16500, 16592,
    16682, 16773, 16863, 16953, 17042, 17131, 17220, 17308,
    17396, 17484, 17571, 17658, 17744, 17830, 17916, 18001,
    18086, 18170, 18254, 18337, 18420, 18502, 18584, 18665,
    18746, 18826, 18905, 18985, 19063, 19141, 19219, 19295,
    19372, 19447, 19522, 19597, 19671, 19744, 19816, 19888,
    19959, 20030, 20100, 20169, 20238, 20306, 20373, 20439,
    20505, 20570, 20634, 20698, 20760, 20822, 20884, 20944,
    21004, 21063, 21121, 21178, 21235, 21290, 21345, 21399,
    21452, 21505, 21556, 21607, 21657, 21706, 21754, 21801,
    21848, 21893, 21938, 21982, 22025, 22066, 22107, 22148,
    22187, 22225, 22262, 22299, 22334, 22369, 22402, 22435,
    22467, 22498, 22527, 22556, 22584, 22611, 22637, 22662,
    22686, 22709, 22731, 22752, 22772, 22791, 22809, 22826,
    22842, 22857, 22872, 22885, 22897, 22908, 22918, 22927,
    22935, 22942, 22948, 22953, 22957, 22960, 22962, 22963,
];

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

struct Voice {
    /// Byte address of the block currently being decoded.
    current_addr: u32,
    /// Loop-start address (in bytes).
    repeat_addr: u32,
    block_flags: u8,
    /// Three samples of the previous block followed by the 28 samples of the
    /// current block, so the interpolator can always read four samples.
    samples: [i32; 31],
    /// Bits 4-11: interpolation index, bits 12+: sample index.
    counter: u32,
    phase: Phase,
    env_level: i32,
    env_counter: u32,
    /// Last two decoded samples (filter history).
    prev1: i32,
    prev2: i32,
    vol_l: i32,
    vol_r: i32,
    sweep_counter_l: u32,
    sweep_counter_r: u32,
}

impl Voice {
    fn new() -> Self {
        Voice {
            current_addr: 0,
            repeat_addr: 0,
            block_flags: 0,
            samples: [0; 31],
            counter: 0,
            phase: Phase::Off,
            env_level: 0,
            env_counter: 0,
            prev1: 0,
            prev2: 0,
            vol_l: 0,
            vol_r: 0,
            sweep_counter_l: 0,
            sweep_counter_r: 0,
        }
    }
}

pub struct Spu {
    regs: [u8; REG_SIZE],
    ram: Vec<u8>,
    addr: u32,
    voices: [Voice; NUM_VOICES],
    endx: u32,
    sample_cycles: u32,
    out: Vec<f32>,
    main_vol_l: i32,
    main_vol_r: i32,
    main_sweep_l: u32,
    main_sweep_r: u32,
    trace: bool,
    dma_bytes: u64,
    /// Byte offset of the reverb write cursor inside the reverb work area.
    rev_pos: u32,
    /// Reverb computes the left and right channels on alternate ticks.
    rev_right: bool,
    rev_out_l: i32,
    rev_out_r: i32,
    /// CD audio (XA-ADPCM / CD-DA) frames waiting to be mixed, at 44.1 kHz.
    cd_audio: VecDeque<f32>,
}

impl Spu {
    pub fn new() -> Self {
        Spu {
            regs: [0; REG_SIZE],
            ram: vec![0; SPU_RAM_SIZE],
            addr: 0,
            voices: std::array::from_fn(|_| Voice::new()),
            endx: 0,
            sample_cycles: 0,
            out: Vec::new(),
            main_vol_l: 0,
            main_vol_r: 0,
            main_sweep_l: 0,
            main_sweep_r: 0,
            trace: std::env::var_os("SPU_TRACE").is_some(),
            dma_bytes: 0,
            rev_pos: 0,
            rev_right: false,
            rev_out_l: 0,
            rev_out_r: 0,
            cd_audio: VecDeque::new(),
        }
    }

    fn reg16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.regs[offset], self.regs[offset + 1]])
    }

    pub fn load<T: Addressable>(&mut self, offset: u32) -> T {
        let mut v = 0u32;
        for i in 0..T::width() as u32 {
            let o = (offset + i) as usize;
            let byte = match o {
                // STATX mirrors the applied ATTR mode bits.
                0x1ae => (self.reg16(SPUCNT) & 0x3f) as u8,
                0x1af => 0,
                0x19c..=0x19f => (self.endx >> (8 * (o - 0x19c))) as u8,
                // ENVX reports the current envelope level of each voice.
                _ if o < 0x180 && (o & 0x0f) == 0x0c => {
                    self.voices[o >> 4].env_level.clamp(0, 0x7fff) as u8
                }
                _ if o < 0x180 && (o & 0x0f) == 0x0d => {
                    (self.voices[o >> 4].env_level.clamp(0, 0x7fff) >> 8) as u8
                }
                _ if o < REG_SIZE => self.regs[o],
                _ => 0,
            };
            v |= (byte as u32) << (8 * i);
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
            let reg = self.reg16(TRANSFER_ADDR) as u32;
            self.addr = reg * 8;
            if self.trace {
                println!("spu transfer_addr {:05x}", self.addr);
            }
        }

        // Writing the reverb work-area base resets the reverb cursor.
        if start <= 0x1a2 && 0x1a2 < end {
            self.rev_pos = 0;
        }

        if start <= SPUCNT && SPUCNT < end && self.trace {
            println!("spu cnt {:04x}", self.reg16(SPUCNT));
        }

        // Every byte written to the FIFO is pushed to sound RAM, so byte,
        // halfword and word stores all transfer the expected amount of data.
        if start < TRANSFER_FIFO + 2 && TRANSFER_FIFO < end {
            for o in start..end {
                if (TRANSFER_FIFO..TRANSFER_FIFO + 2).contains(&o) {
                    let byte = self.regs[o];
                    self.write_ram(byte);
                }
            }
        }

        for (reg, base, key_on) in [
            (0x188usize, 0usize, true),
            (0x18a, 16, true),
            (0x18c, 0, false),
            (0x18e, 16, false),
        ] {
            if start < reg + 2 && reg < end {
                let mut mask = 0u16;
                for i in 0..width as usize {
                    let o = start + i;
                    if o >= reg && o < reg + 2 {
                        mask |= 0xff << (8 * (o - reg));
                    }
                }

                let bits = self.reg16(reg) & mask;
                for bit in 0..16 {
                    if bits & (1 << bit) != 0 {
                        let voice = base + bit;
                        if voice < NUM_VOICES {
                            if key_on {
                                self.key_on(voice);
                            } else {
                                self.key_off(voice);
                            }
                        }
                    }
                }
            }
        }
    }

    fn key_on(&mut self, index: usize) {
        let base = index * 0x10;
        let start = self.reg16(base + 6) as u32 * 8;
        let repeat = self.reg16(base + 0x0e) as u32 * 8;

        let voice = &mut self.voices[index];
        voice.current_addr = start;
        voice.repeat_addr = repeat;
        voice.block_flags = 0;
        voice.samples = [0; 31];
        voice.counter = 0;
        voice.phase = Phase::Attack;
        voice.env_level = 0;
        voice.env_counter = 0;
        voice.prev1 = 0;
        voice.prev2 = 0;

        self.endx &= !(1 << index);

        self.decode_block(index);

        if self.trace {
            let base = index * 0x10;
            let addr = (self.voices[index].current_addr as usize) & (SPU_RAM_SIZE - 1);
            println!(
                "spu keyon v{:02} start={:05x} repeat={:05x} pitch={:04x} a1={:04x} a2={:04x} vl={:04x} vr={:04x} hdr={:02x} fl={:02x}",
                index,
                self.voices[index].current_addr,
                self.voices[index].repeat_addr,
                self.reg16(base + 4),
                self.reg16(base + 8),
                self.reg16(base + 0x0a),
                self.reg16(base),
                self.reg16(base + 2),
                self.ram[addr],
                self.ram[addr + 1],
            );
        }
    }

    fn key_off(&mut self, index: usize) {
        let voice = &mut self.voices[index];
        if voice.phase != Phase::Off {
            voice.phase = Phase::Release;
            voice.env_counter = 0;
            if self.trace {
                println!("spu koff v{:02}", index);
            }
        }
    }

    fn decode_block(&mut self, index: usize) {
        let addr = (self.voices[index].current_addr as usize) & (SPU_RAM_SIZE - 1);
        let hdr = self.ram[addr];
        let flags = self.ram[(addr + 1) & (SPU_RAM_SIZE - 1)];

        let shift = {
            let shift = (hdr & 0x0f) as u32;
            // Reserved shifts behave like 9.
            if shift > 12 {
                9
            } else {
                shift
            }
        };
        let (f0, f1) = FILTER[(((hdr >> 4) & 0x07) as usize).min(4)];

        let mut samples = self.voices[index].samples;
        samples[0] = samples[28];
        samples[1] = samples[29];
        samples[2] = samples[30];

        let mut prev1 = self.voices[index].prev1;
        let mut prev2 = self.voices[index].prev2;

        let mut out = 3;
        for i in 0..14 {
            let byte = self.ram[(addr + 2 + i) & (SPU_RAM_SIZE - 1)];
            for nibble in [byte & 0x0f, byte >> 4] {
                let signed = ((nibble as i32) ^ 8) - 8;
                let mut sample = (signed << 12) >> shift;
                sample += (prev1 * f0 + prev2 * f1 + 32) >> 6;
                sample = sample.clamp(-32768, 32767);

                prev2 = prev1;
                prev1 = sample;

                samples[out] = sample;
                out += 1;
            }
        }

        let voice = &mut self.voices[index];
        voice.samples = samples;
        voice.prev1 = prev1;
        voice.prev2 = prev2;
        voice.block_flags = flags;

        if flags & 0x04 != 0 {
            voice.repeat_addr = voice.current_addr;
        }
    }

    fn advance_block(&mut self, index: usize) {
        let flags = self.voices[index].block_flags;

        if flags & 0x01 != 0 {
            self.endx |= 1 << index;
            self.voices[index].current_addr = self.voices[index].repeat_addr & !0x8;

            if flags & 0x02 == 0 {
                self.voices[index].env_level = 0;
                self.voices[index].phase = Phase::Off;
            }
        } else {
            self.voices[index].current_addr = self.voices[index].current_addr.wrapping_add(16);
        }

        self.decode_block(index);
    }

    fn interpolate(&self, index: usize) -> i32 {
        let counter = self.voices[index].counter;
        let phase = ((counter >> 4) & 0xff) as usize;
        let sample_index = ((counter >> 12) as usize).min(SAMPLES_PER_BLOCK as usize - 1);
        let samples = &self.voices[index].samples;

        let out = ((GAUSS[0x0ff - phase] * samples[sample_index]) >> 15)
            + ((GAUSS[0x1ff - phase] * samples[sample_index + 1]) >> 15)
            + ((GAUSS[0x100 + phase] * samples[sample_index + 2]) >> 15)
            + ((GAUSS[phase] * samples[sample_index + 3]) >> 15);

        out.clamp(-32768, 32767)
    }

    fn advance(&mut self, index: usize) {
        let pitch = (self.reg16(index * 0x10 + 4) as u32).min(0x4000);

        self.voices[index].counter = self.voices[index].counter.wrapping_add(pitch);

        while (self.voices[index].counter >> 12) >= SAMPLES_PER_BLOCK {
            self.voices[index].counter -= SAMPLES_PER_BLOCK << 12;
            self.advance_block(index);
        }
    }

    fn tick_envelope(&mut self, index: usize) {
        let phase = self.voices[index].phase;
        if phase == Phase::Off {
            return;
        }

        let adsr1 = self.reg16(index * 0x10 + 8);
        let adsr2 = self.reg16(index * 0x10 + 0x0a);

        let (shift, step_value, exponential, decreasing) = match phase {
            Phase::Attack => (
                ((adsr1 >> 10) & 0x1f) as u32,
                ((adsr1 >> 8) & 0x03) as i32,
                adsr1 & 0x8000 != 0,
                false,
            ),
            Phase::Decay => (((adsr1 >> 4) & 0x0f) as u32, 0, true, true),
            Phase::Sustain => (
                ((adsr2 >> 8) & 0x1f) as u32,
                ((adsr2 >> 6) & 0x03) as i32,
                adsr2 & 0x8000 != 0,
                adsr2 & 0x4000 != 0,
            ),
            Phase::Release => ((adsr2 & 0x1f) as u32, 0, adsr2 & 0x20 != 0, true),
            Phase::Off => return,
        };

        let level = self.voices[index].env_level;

        let mut step = 7 - step_value;
        if decreasing {
            step = !step;
        }
        step <<= 11u32.saturating_sub(shift);

        let mut incr = 0x8000u32 >> shift.saturating_sub(11).min(31);

        if exponential && !decreasing && level > 0x6000 {
            if shift < 10 {
                step /= 4;
            } else if shift >= 11 {
                incr /= 4;
            } else {
                step /= 2;
                incr /= 2;
            }
        } else if exponential && decreasing {
            step = (step * level) >> 15;
        }

        // A rate with all bits set never ticks.
        let all_ones = match phase {
            Phase::Attack | Phase::Sustain => ((step_value as u32) | (shift << 2)) == 0x7f,
            _ => shift == 0x1f,
        };
        if !all_ones {
            incr = incr.max(1);
        }

        let voice = &mut self.voices[index];
        voice.env_counter = voice.env_counter.wrapping_add(incr);
        if voice.env_counter & 0x8000 == 0 {
            return;
        }
        voice.env_counter = 0;

        voice.env_level = if decreasing {
            (voice.env_level + step).clamp(0, 0x7fff)
        } else {
            (voice.env_level + step).clamp(-0x8000, 0x7fff)
        };

        let sustain_level = ((((adsr1 & 0x0f) as i32) + 1) * 0x800).min(0x7fff);

        match voice.phase {
            Phase::Attack if voice.env_level >= 0x7fff => {
                voice.env_level = 0x7fff;
                voice.phase = Phase::Decay;
                voice.env_counter = 0;
            }
            Phase::Decay if voice.env_level <= sustain_level => {
                voice.env_level = sustain_level;
                voice.phase = Phase::Sustain;
                voice.env_counter = 0;
            }
            Phase::Release if voice.env_level <= 0 => {
                voice.env_level = 0;
                voice.phase = Phase::Off;
            }
            _ => {}
        }
    }

    fn update_volume(&mut self, index: usize) {
        let raw_l = self.reg16(index * 0x10);
        let raw_r = self.reg16(index * 0x10 + 2);
        let voice = &mut self.voices[index];
        sweep(raw_l, &mut voice.vol_l, &mut voice.sweep_counter_l);
        sweep(raw_r, &mut voice.vol_r, &mut voice.sweep_counter_r);
    }

    fn rv(&self, off: usize) -> i32 {
        self.reg16(off) as i16 as i32
    }

    /// Byte address inside the reverb work area for a `reg * 8` offset plus
    /// `extra` bytes, relative to the moving cursor and wrapped to the area.
    fn rev_addr(&self, reg: usize, extra: i32) -> usize {
        let base = self.reg16(0x1a2) as i32 * 8;
        let size = (SPU_RAM_SIZE as i32 - base).max(2);
        let off = self.reg16(reg) as i32 * 8 + extra + self.rev_pos as i32;
        (base + off.rem_euclid(size)) as usize & !1
    }

    fn r16(&self, a: usize) -> i32 {
        i16::from_le_bytes([self.ram[a], self.ram[a + 1]]) as i32
    }

    fn w16(&mut self, a: usize, v: i32) {
        let b = (v.clamp(-32768, 32767) as i16).to_le_bytes();
        self.ram[a] = b[0];
        self.ram[a + 1] = b[1];
    }

    /// One reverb tick (44.1 kHz): computes the left channel on even ticks and
    /// the right channel on odd ticks, as the hardware does.
    fn run_reverb(&mut self, in_l: i32, in_r: i32) {
        let enabled = self.reg16(SPUCNT) & 0x80 != 0;
        let right = self.rev_right;

        let (vin, vout, same, dsame, diff_d, diff, comb, apf1, apf2) = if !right {
            (in_l, 0x184usize, 0x1d4usize, 0x1e0usize, 0x1f2usize, 0x1e4usize,
             [0x1d8usize, 0x1dc, 0x1e8, 0x1ec], 0x1f4usize, 0x1f8usize)
        } else {
            (in_r, 0x186, 0x1d6, 0x1e2, 0x1f0, 0x1e6,
             [0x1da, 0x1de, 0x1ea, 0x1ee], 0x1f6, 0x1fa)
        };

        let vwall = self.rv(0x1ce);
        let viir = self.rv(0x1c4);
        let vapf1 = self.rv(0x1d0);
        let vapf2 = self.rv(0x1d2);
        let lin = (self.rv(if right { 0x1fe } else { 0x1fc }) * vin) >> 15;

        // Same-side reflection.
        let a = self.rev_addr(same, 0);
        let a1 = self.rev_addr(same, -2);
        let t = (lin + ((self.r16(self.rev_addr(dsame, 0)) * vwall) >> 15) - self.r16(a1))
            .clamp(-32768, 32767);
        let v = ((t * viir) >> 15) + self.r16(a1);
        if enabled {
            self.w16(a, v);
        }

        // Different-side reflection.
        let a = self.rev_addr(diff, 0);
        let a1 = self.rev_addr(diff, -2);
        let t = (lin + ((self.r16(self.rev_addr(diff_d, 0)) * vwall) >> 15) - self.r16(a1))
            .clamp(-32768, 32767);
        let v = ((t * viir) >> 15) + self.r16(a1);
        if enabled {
            self.w16(a, v);
        }

        // Early echo: four comb taps.
        let mut out = 0i32;
        for (i, c) in comb.iter().enumerate() {
            out += (self.rv(0x1c6 + i * 2) * self.r16(self.rev_addr(*c, 0))) >> 15;
        }

        let mut out = out.clamp(-32768, 32767);

        // Two all-pass filters.
        for (m, d, vol) in [(apf1, 0x1c0usize, vapf1), (apf2, 0x1c2usize, vapf2)] {
            let dly = self.reg16(d) as i32 * 8;
            let rd = self.rev_addr(m, -dly);
            let x = (out - ((vol * self.r16(rd)) >> 15)).clamp(-32768, 32767);
            if enabled {
                let wa = self.rev_addr(m, 0);
                self.w16(wa, x);
            }
            out = (((x * vol) >> 15) + self.r16(rd)).clamp(-32768, 32767);
        }

        let res = (out.clamp(-32768, 32767) * self.rv(vout)) >> 15;

        if right {
            self.rev_out_r = res;
            // The cursor advances once per left+right pair.
            let base = self.reg16(0x1a2) as u32 * 8;
            let size = (SPU_RAM_SIZE as u32 - base).max(2);
            self.rev_pos = (self.rev_pos + 2) % size;
        } else {
            self.rev_out_l = res;
        }
        self.rev_right = !right;
    }

    fn render_sample(&mut self) {
        let spucnt = self.reg16(SPUCNT);
        let cd_l = self.cd_audio.pop_front().unwrap_or(0.0);
        let cd_r = self.cd_audio.pop_front().unwrap_or(0.0);

        if spucnt & 0x8000 == 0 || spucnt & 0x4000 == 0 {
            self.out.push(0.0);
            self.out.push(0.0);
            return;
        }

        let mut mix_l = 0i32;
        let mut mix_r = 0i32;
        let mut rev_in_l = 0i32;
        let mut rev_in_r = 0i32;
        let eon = self.reg16(0x198) as u32 | ((self.reg16(0x19a) as u32) << 16);

        for index in 0..NUM_VOICES {
            if self.voices[index].phase == Phase::Off {
                continue;
            }

            let sample = self.interpolate(index);
            let scaled = (sample * self.voices[index].env_level) >> 15;
            let vl = (scaled * self.voices[index].vol_l) >> 15;
            let vr = (scaled * self.voices[index].vol_r) >> 15;
            mix_l += vl;
            mix_r += vr;
            if eon & (1 << index) != 0 {
                rev_in_l += vl;
                rev_in_r += vr;
            }

            self.tick_envelope(index);
            self.update_volume(index);
            self.advance(index);
        }

        // Reverb runs every tick (even with all voices off) so its tail rings out.
        self.run_reverb(rev_in_l.clamp(-32768, 32767), rev_in_r.clamp(-32768, 32767));

        // CD audio bypasses the voice mixer but goes through its own volume
        // registers before the main volume.
        if spucnt & 0x0001 != 0 {
            let cd_l = (cd_l * 32768.0).clamp(-32768.0, 32767.0) as i32;
            let cd_r = (cd_r * 32768.0).clamp(-32768.0, 32767.0) as i32;
            let vol_l = cd_volume(self.reg16(0x1b0));
            let vol_r = cd_volume(self.reg16(0x1b2));
            mix_l += (cd_l * vol_l) >> 15;
            mix_r += (cd_r * vol_r) >> 15;
        }

        // The mixer saturates before the main volume is applied.
        let mix_l = (mix_l + self.rev_out_l).clamp(-32768, 32767);
        let mix_r = (mix_r + self.rev_out_r).clamp(-32768, 32767);

        let raw_l = self.reg16(0x180);
        let raw_r = self.reg16(0x182);
        sweep(raw_l, &mut self.main_vol_l, &mut self.main_sweep_l);
        sweep(raw_r, &mut self.main_vol_r, &mut self.main_sweep_r);

        let out_l = ((mix_l * self.main_vol_l) >> 15).clamp(-32768, 32767);
        let out_r = ((mix_r * self.main_vol_r) >> 15).clamp(-32768, 32767);

        self.out.push(out_l as f32 / 32768.0);
        self.out.push(out_r as f32 / 32768.0);
    }

    pub fn sync(&mut self, cycles: u32) {
        self.sample_cycles += cycles;

        while self.sample_cycles >= CYCLES_PER_SAMPLE {
            self.sample_cycles -= CYCLES_PER_SAMPLE;
            self.render_sample();
        }
    }

    pub fn take_output(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    /// Queues decoded CD audio (interleaved stereo at 44.1 kHz) for the mixer.
    pub fn push_cd_audio(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }

        self.cd_audio.extend(samples.iter().copied());

        // Keep latency bounded if the drive briefly outruns the mixer.
        const MAX: usize = 8192 * 2;
        if self.cd_audio.len() > MAX {
            let excess = self.cd_audio.len() - MAX;
            self.cd_audio.drain(..excess);
        }
    }

    pub fn dma_write(&mut self, word: u32) {
        self.dma_bytes += 4;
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

/// Converts a CD audio volume register (signed 16-bit, 0x7FFF = unity).
fn cd_volume(raw: u16) -> i32 {
    raw as i16 as i32
}

/// Updates a volume (fixed or sweep mode) by one 44.1 kHz tick.
fn sweep(raw: u16, current: &mut i32, counter: &mut u32) {
    if raw & 0x8000 == 0 {
        let value = (raw & 0x7fff) as i32;
        let value = if value & 0x4000 != 0 {
            value - 0x8000
        } else {
            value
        };
        *current = value * 2;
        *counter = 0;
        return;
    }

    let exponential = raw & 0x4000 != 0;
    let decreasing = raw & 0x2000 != 0;
    let shift = ((raw >> 2) & 0x1f) as u32;
    let step_value = (raw & 0x03) as i32;

    let mut step = 7 - step_value;
    if decreasing {
        step = !step;
    }
    step <<= 11u32.saturating_sub(shift);

    let mut incr = 0x8000u32 >> shift.saturating_sub(11).min(31);

    if exponential && !decreasing && *current > 0x6000 {
        if shift < 10 {
            step /= 4;
        } else if shift >= 11 {
            incr /= 4;
        } else {
            step /= 2;
            incr /= 2;
        }
    } else if exponential && decreasing {
        step = (step * *current) >> 15;
    }

    if ((step_value as u32) | (shift << 2)) != 0x7f {
        incr = incr.max(1);
    }

    *counter = counter.wrapping_add(incr);
    if *counter >= 0x8000 {
        *counter = 0;
        *current = (*current + step).clamp(-0x8000, 0x7fff);
    }
}