use std::collections::VecDeque;

const NUM_BLOCKS: usize = 6;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Decoding,
    Writing,
    SetIq,
    SetScale,
    NoCommand,
}

pub struct Mdec {
    enable_dma_in: bool,
    enable_dma_out: bool,
    state: State,
    remaining_halfwords: u32,
    fifo_in: VecDeque<u16>,
    fifo_out: VecDeque<u32>,
    iq_y: [u8; 64],
    iq_uv: [u8; 64],
    scale: [i16; 64],
    blocks: [[i32; 64]; NUM_BLOCKS],
    cur_block: usize,
    cur_coeff: usize,
    q_scale: u32,
    rgb: [u32; 256],
    depth: u32,
    signed: bool,
    bit15: bool,
}

impl Mdec {
    pub fn new() -> Self {
        Mdec {
            enable_dma_in: false,
            enable_dma_out: false,
            state: State::Idle,
            remaining_halfwords: 0,
            fifo_in: VecDeque::new(),
            fifo_out: VecDeque::new(),
            iq_y: [0; 64],
            iq_uv: [0; 64],
            scale: [0; 64],
            blocks: [[0; 64]; NUM_BLOCKS],
            cur_block: 0,
            cur_coeff: 64,
            q_scale: 0,
            rgb: [0; 256],
            depth: 0,
            signed: false,
            bit15: false,
        }
    }

    pub fn load(&mut self, offset: u32) -> u32 {
        match offset {
            0 => self.read_data_register(),
            4 => self.status(),
            _ => 0xFFFF_FFFF,
        }
    }

    pub fn store(&mut self, offset: u32, val: u32) {
        match offset {
            0 => self.write_command_register(val),
            4 => self.write_control(val),
            _ => {}
        }
    }

    pub fn write_word(&mut self, val: u32) {
        self.write_command_register(val);
    }

    pub fn read_word(&mut self) -> u32 {
        self.read_data_register()
    }

    fn soft_reset(&mut self) {
        self.enable_dma_in = false;
        self.enable_dma_out = false;
        self.state = State::Idle;
        self.remaining_halfwords = 0;
        self.fifo_in.clear();
        self.fifo_out.clear();
        self.cur_block = 0;
        self.cur_coeff = 64;
        self.q_scale = 0;
        self.depth = 0;
        self.signed = false;
        self.bit15 = false;
    }

    fn reset_decoder(&mut self) {
        self.cur_block = 0;
        self.cur_coeff = 64;
        self.q_scale = 0;
    }

    fn status(&self) -> u32 {
        let mut s = 0u32;
        s |= (self.fifo_out.is_empty() as u32) << 31;
        s |= ((self.state != State::Idle) as u32) << 29;
        let data_in_request = self.enable_dma_in
            && self.state != State::Idle
            && (self.fifo_in.len() as u32) < self.remaining_halfwords;
        s |= (data_in_request as u32) << 28;
        s |= ((self.enable_dma_out && !self.fifo_out.is_empty()) as u32) << 27;
        s |= (self.depth & 3) << 25;
        s |= (self.signed as u32) << 24;
        s |= (self.bit15 as u32) << 23;
        s |= (((self.cur_block + 4) % NUM_BLOCKS) as u32) << 16;
        s |= ((self.remaining_halfwords / 2).wrapping_sub(1) & 0xffff) as u32;
        s
    }

    fn write_control(&mut self, val: u32) {
        if val & 0x8000_0000 != 0 {
            self.soft_reset();
        }
        self.enable_dma_in = val & 0x4000_0000 != 0;
        self.enable_dma_out = val & 0x2000_0000 != 0;
        self.execute();
    }

    fn write_command_register(&mut self, val: u32) {
        self.fifo_in.push_back(val as u16);
        self.fifo_in.push_back((val >> 16) as u16);
        self.execute();
    }

    fn read_data_register(&mut self) -> u32 {
        if self.fifo_out.is_empty() {
            self.execute();
        }
        let value = self.fifo_out.pop_front().unwrap_or(0xFFFF_FFFF);
        if self.fifo_out.is_empty() {
            self.execute();
        }
        value
    }

    fn execute(&mut self) {
        loop {
            match self.state {
                State::Idle => {
                    if self.fifo_in.len() < 2 {
                        break;
                    }

                    let lo = self.fifo_in.pop_front().unwrap() as u32;
                    let hi = self.fifo_in.pop_front().unwrap() as u32;
                    let command_word = lo | (hi << 16);

                    self.depth = (command_word >> 27) & 3;
                    self.signed = (command_word >> 26) & 1 != 0;
                    self.bit15 = (command_word >> 25) & 1 != 0;

                    let command = (command_word >> 29) & 7;
                    let (remaining, state) = match command {
                        1 => ((command_word & 0xffff) * 2, State::Decoding),
                        2 => (
                            (16 + if command_word & 1 != 0 { 16 } else { 0 }) * 2,
                            State::SetIq,
                        ),
                        3 => (64, State::SetScale),
                        _ => ((command_word & 0xffff) * 2, State::NoCommand),
                    };

                    self.remaining_halfwords = remaining;
                    self.state = state;

                    use std::sync::atomic::{AtomicUsize, Ordering};
                    static CMDS: AtomicUsize = AtomicUsize::new(0);
                    let n = CMDS.fetch_add(1, Ordering::Relaxed);
                    if n < 24 {
                        println!(
                            "mdec cmd {:08x} op={} depth={} words={}",
                            command_word,
                            command,
                            self.depth,
                            command_word & 0xffff
                        );
                    }
                }

                State::Decoding => {
                    let done = if self.depth <= 1 {
                        self.decode_mono_macroblock()
                    } else {
                        self.decode_colored_macroblock()
                    };

                    if !done {
                        if self.remaining_halfwords == 0 {
                            self.reset_decoder();
                            self.state = State::Idle;
                            continue;
                        }
                        break;
                    }
                }

                State::Writing => {
                    self.pack_output();
                    self.state = if self.remaining_halfwords == 0 {
                        State::Idle
                    } else {
                        State::Decoding
                    };
                }

                State::SetIq => {
                    if (self.fifo_in.len() as u32) < self.remaining_halfwords {
                        break;
                    }
                    self.handle_set_quant();
                    self.state = State::Idle;
                }

                State::SetScale => {
                    if (self.fifo_in.len() as u32) < self.remaining_halfwords {
                        break;
                    }
                    self.handle_set_scale();
                    self.state = State::Idle;
                }

                State::NoCommand => {
                    let count = (self.remaining_halfwords as usize).min(self.fifo_in.len());
                    for _ in 0..count {
                        self.fifo_in.pop_front();
                    }
                    self.remaining_halfwords -= count as u32;
                    if self.remaining_halfwords > 0 {
                        break;
                    }
                    self.state = State::Idle;
                }
            }
        }
    }

    fn decode_mono_macroblock(&mut self) -> bool {
        let qt = self.iq_y;
        if !self.decode_rle(0, &qt) {
            return false;
        }

        let scale = self.scale;
        idct(&scale, &mut self.blocks[0]);

        self.reset_decoder();
        self.state = State::Writing;
        self.y_to_mono();
        true
    }

    fn decode_colored_macroblock(&mut self) -> bool {
        while self.cur_block < NUM_BLOCKS {
            let qt = if self.cur_block >= 2 {
                self.iq_y
            } else {
                self.iq_uv
            };

            if !self.decode_rle(self.cur_block, &qt) {
                return false;
            }

            let scale = self.scale;
            idct(&scale, &mut self.blocks[self.cur_block]);
            self.cur_block += 1;
        }

        self.reset_decoder();
        self.state = State::Writing;
        self.yuv_to_rgb();

        use std::sync::atomic::{AtomicUsize, Ordering};
        static BLOCKS: AtomicUsize = AtomicUsize::new(0);
        let n = BLOCKS.fetch_add(1, Ordering::Relaxed);
        if n < 4 {
            println!("mdec colored block {}", n);
        }

        true
    }

    fn decode_rle(&mut self, block: usize, qt: &[u8; 64]) -> bool {
        if self.cur_coeff == 64 {
            self.blocks[block] = [0; 64];

            let n = loop {
                if self.fifo_in.is_empty() || self.remaining_halfwords == 0 {
                    return false;
                }

                let n = self.fifo_in.pop_front().unwrap();
                self.remaining_halfwords -= 1;

                if n == 0xFE00 {
                    continue;
                }
                break n;
            };

            self.cur_coeff = 0;
            self.q_scale = (n >> 10) as u32;

            let dc = sign10(n);
            let mut val = dc * qt[0] as i32;
            if self.q_scale == 0 {
                val = dc * 2;
            }
            val = val.clamp(-0x400, 0x3FF);

            let index = if self.q_scale > 0 { ZAGZIG[0] } else { 0 };
            self.blocks[block][index] = val;
        }

        while !self.fifo_in.is_empty() && self.remaining_halfwords > 0 {
            let n = self.fifo_in.pop_front().unwrap();
            self.remaining_halfwords -= 1;

            self.cur_coeff += ((n >> 10) as usize) + 1;

            if self.cur_coeff < 64 {
                let ac = sign10(n);
                let mut val = (ac * qt[self.cur_coeff] as i32 * self.q_scale as i32 + 4) / 8;
                if self.q_scale == 0 {
                    val = ac * 2;
                }
                val = val.clamp(-0x400, 0x3FF);

                let index = if self.q_scale > 0 {
                    ZAGZIG[self.cur_coeff]
                } else {
                    self.cur_coeff
                };
                self.blocks[block][index] = val;
            }

            if self.cur_coeff >= 63 {
                self.cur_coeff = 64;
                return true;
            }
        }

        false
    }

    fn handle_set_quant(&mut self) {
        for i in 0..32 {
            let h = self.fifo_in.pop_front().unwrap();
            self.iq_y[i * 2] = h as u8;
            self.iq_y[i * 2 + 1] = (h >> 8) as u8;
        }
        self.remaining_halfwords -= 32;

        if self.remaining_halfwords > 0 {
            for i in 0..32 {
                let h = self.fifo_in.pop_front().unwrap();
                self.iq_uv[i * 2] = h as u8;
                self.iq_uv[i * 2 + 1] = (h >> 8) as u8;
            }
            self.remaining_halfwords -= 32;
        }
    }

    fn handle_set_scale(&mut self) {
        let mut values = [0i16; 64];
        for value in &mut values {
            *value = self.fifo_in.pop_front().unwrap() as i16;
        }
        self.remaining_halfwords -= 64;

        for y in 0..8 {
            for x in 0..8 {
                self.scale[y * 8 + x] = values[x * 8 + y];
            }
        }
    }

    fn yuv_to_rgb(&mut self) {
        let addval = if self.signed { 0 } else { 0x80 };

        let cr = self.blocks[0];
        let cb = self.blocks[1];
        let y_blocks = [
            self.blocks[2],
            self.blocks[3],
            self.blocks[4],
            self.blocks[5],
        ];

        for quadrant in 0..4 {
            let xx = (quadrant & 1) * 8;
            let yy = (quadrant >> 1) * 8;

            for y in 0..8 {
                for x in 0..8 {
                    let chroma = ((x + xx) / 2) + ((y + yy) / 2) * 8;
                    let crv = cr[chroma];
                    let cbv = cb[chroma];
                    let yv = y_blocks[quadrant][x + y * 8];

                    let r = sext9(yv + ((359 * crv + 0x80) >> 8)).clamp(-128, 127) + addval;
                    let g =
                        sext9(yv + ((((-88 * cbv) & !0x1F) + ((-183 * crv) & !0x07) + 0x80) >> 8))
                            .clamp(-128, 127)
                            + addval;
                    let b = sext9(yv + ((454 * cbv + 0x80) >> 8)).clamp(-128, 127) + addval;

                    self.rgb[(x + xx) + (y + yy) * 16] =
                        (r as u32 & 0xFF) | ((g as u32 & 0xFF) << 8) | ((b as u32 & 0xFF) << 16);
                }
            }
        }
    }

    fn y_to_mono(&mut self) {
        let addval = if self.signed { 0 } else { 0x80 };
        for i in 0..64 {
            let y = sext9(self.blocks[0][i]).clamp(-128, 127) + addval;
            self.rgb[i] = (y as u32) & 0xFF;
        }
    }

    fn pack_output(&mut self) {
        match self.depth {
            0 => {
                for i in (0..64).step_by(8) {
                    let mut word = 0u32;
                    for j in 0..8 {
                        word |= ((self.rgb[i + j] >> 4) & 0xF) << (j * 4);
                    }
                    self.fifo_out.push_back(word);
                }
            }

            1 => {
                for i in (0..64).step_by(4) {
                    let mut word = 0u32;
                    for j in 0..4 {
                        word |= (self.rgb[i + j] & 0xFF) << (j * 8);
                    }
                    self.fifo_out.push_back(word);
                }
            }

            2 => {
                let mut index = 0;
                let mut state = 0u32;
                let mut rgb = 0u32;

                while index < 256 {
                    match state {
                        0 => {
                            rgb = self.rgb[index];
                            index += 1;
                            state = 1;
                        }
                        1 => {
                            rgb |= (self.rgb[index] & 0xFF) << 24;
                            self.fifo_out.push_back(rgb);
                            rgb = self.rgb[index] >> 8;
                            index += 1;
                            state = 2;
                        }
                        2 => {
                            rgb |= self.rgb[index] << 16;
                            self.fifo_out.push_back(rgb);
                            rgb = self.rgb[index] >> 16;
                            index += 1;
                            state = 3;
                        }
                        _ => {
                            rgb |= self.rgb[index] << 8;
                            self.fifo_out.push_back(rgb);
                            index += 1;
                            state = 0;
                        }
                    }
                }
            }

            _ => {
                let alpha = if self.bit15 { 0x8000 } else { 0 };
                for i in (0..256).step_by(2) {
                    let a = to_555(self.rgb[i]) | alpha;
                    let b = to_555(self.rgb[i + 1]) | alpha;
                    self.fifo_out.push_back(a | (b << 16));
                }
            }
        }
    }
}

fn sign10(n: u16) -> i32 {
    let value = (n & 0x3FF) as i32;
    if value & 0x200 != 0 {
        value - 0x400
    } else {
        value
    }
}

fn sext9(value: i32) -> i32 {
    let value = value & 0x1FF;
    if value & 0x100 != 0 {
        value - 0x200
    } else {
        value
    }
}

fn sign_extend(value: i32, bits: u32) -> i32 {
    let mask = (1i32 << bits) - 1;
    let sign = 1i32 << (bits - 1);
    let value = value & mask;
    (value ^ sign) - sign
}

fn to_555(color: u32) -> u32 {
    let r = (((color & 0xFF) + 4) >> 3).min(0x1F);
    let g = ((((color >> 8) & 0xFF) + 4) >> 3).min(0x1F);
    let b = ((((color >> 16) & 0xFF) + 4) >> 3).min(0x1F);
    r | (g << 5) | (b << 10)
}

fn idct(scale: &[i16; 64], block: &mut [i32; 64]) {
    let mut temp = [0i64; 64];

    for x in 0..8 {
        for y in 0..8 {
            let mut sum = 0i64;
            for u in 0..8 {
                sum += block[u * 8 + x] as i64 * scale[y * 8 + u] as i64;
            }
            temp[x + y * 8] = sum;
        }
    }

    for x in 0..8 {
        for y in 0..8 {
            let mut sum = 0i64;
            for u in 0..8 {
                sum += temp[u + y * 8] * scale[x * 8 + u] as i64;
            }

            let value = (sum >> 32) as i32 + ((sum >> 31) & 1) as i32;
            block[x + y * 8] = sign_extend(value, 9).clamp(-128, 127);
        }
    }
}

const ZAGZIG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
