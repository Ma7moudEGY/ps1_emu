pub struct Gte {
    data: [u32; 32],
    control: [u32; 32],
}

const MAC_MAX: i64 = 0x7ff_ffff_ffff;
const MAC_MIN: i64 = -0x800_0000_0000;

impl Gte {
    pub fn new() -> Self {
        Gte {
            data: [0; 32],
            control: [0; 32],
        }
    }

    pub fn read_data(&self, reg: u32) -> u32 {
        match reg {
            1 | 3 | 5 | 8..=11 => Self::se16(self.data[reg as usize]),
            15 => self.data[14],
            28 | 29 => self.read_irgb(),
            31 => self.lzcr(),
            _ => self.data[reg as usize],
        }
    }

    pub fn write_data(&mut self, reg: u32, val: u32) {
        match reg {
            1 | 3 | 5 | 7 | 8..=11 | 16..=19 => self.data[reg as usize] = val & 0xffff,
            15 => {
                self.data[12] = self.data[13];
                self.data[13] = self.data[14];
                self.data[14] = val;
            }
            28 => {
                self.data[9] = (val & 0x1f) << 7;
                self.data[10] = ((val >> 5) & 0x1f) << 7;
                self.data[11] = ((val >> 10) & 0x1f) << 7;
            }
            29 | 31 => {}
            _ => self.data[reg as usize] = val,
        }
    }

    fn read_irgb(&self) -> u32 {
        let c = |r: usize| ((self.data[r] as u16 as i16 as i32) >> 7).clamp(0, 0x1f) as u32;
        c(9) | (c(10) << 5) | (c(11) << 10)
    }

    fn lzcr(&self) -> u32 {
        let v = self.data[30] as i32;
        if v >= 0 {
            v.leading_zeros()
        } else {
            (!v).leading_zeros()
        }
    }

    pub fn read_control(&self, reg: u32) -> u32 {
        match reg {
            4 | 12 | 20 | 27 | 29 | 30 => Self::se16(self.control[reg as usize]),
            31 => {
                let f = self.control[31] & 0x7fff_f000;
                let err = 0x7f80_0000 | 0x0007_e000;
                f | if f & err != 0 { 0x8000_0000 } else { 0 }
            }
            _ => self.control[reg as usize],
        }
    }

    pub fn write_control(&mut self, reg: u32, val: u32) {
        match reg {
            4 | 12 | 20 | 26 | 27 | 29 | 30 => self.control[reg as usize] = val & 0xffff,
            31 => self.control[reg as usize] = val & 0x7fff_f000,
            _ => self.control[reg as usize] = val,
        }
    }

    pub fn execute(&mut self, cmd: u32) {
        self.control[31] = 0;

        let cmd = cmd & 0x1ff_ffff;
        let op = cmd & 0x3f;
        let sf = cmd & (1 << 19) != 0;
        let lm = cmd & (1 << 10) != 0;

        match op {
            0x00 | 0x01 => self.rtps(sf, lm),
            0x06 => self.nclip(),
            0x0c => self.op(sf, lm),
            0x10 => self.dpcs(sf, lm),
            0x11 => self.intpl(sf, lm),
            0x12 => self.mvmva(cmd, sf, lm),
            0x13 => self.ncds(sf, lm),
            0x14 => self.cdp(sf, lm),
            0x16 => self.ncdt(sf, lm),
            0x1a | 0x29 => self.dcpl(sf, lm),
            0x1b => self.nccs(sf, lm),
            0x1c => self.cc(sf, lm),
            0x1e => self.ncs(sf, lm),
            0x20 => self.nct(sf, lm),
            0x28 => self.sqr(sf, lm),
            0x2a => self.dpct(sf, lm),
            0x2d => self.avsz3(),
            0x2e => self.avsz4(),
            0x30 => self.rtpt(sf, lm),
            0x3d => self.gpf(sf, lm),
            0x3e => self.gpl(sf, lm),
            0x3f => self.ncct(sf, lm),
            _ => todo!("unhandled_gte_command_{:02x}", op),
        }
    }

    fn vertex(&self, v: usize) -> (i64, i64, i64) {
        let vxy = self.data[v * 2];
        (
            Self::se16_i(vxy) as i64,
            Self::se16_hi_i(vxy) as i64,
            Self::se16_i(self.data[v * 2 + 1]) as i64,
        )
    }

    fn rgbc(&self) -> (i64, i64, i64) {
        let rgba = self.data[6];
        (
            (rgba & 0xff) as i64,
            ((rgba >> 8) & 0xff) as i64,
            ((rgba >> 16) & 0xff) as i64,
        )
    }

    fn bk(&self) -> (i64, i64, i64) {
        (
            self.ctrl_s32(13) as i64,
            self.ctrl_s32(14) as i64,
            self.ctrl_s32(15) as i64,
        )
    }

    fn mul_mat_vec(
        &mut self,
        m: [i64; 9],
        t: (i64, i64, i64),
        vx: i64,
        vy: i64,
        vz: i64,
        shr: u32,
        lm: bool,
    ) {
        let mac1 = t.0 * 0x1000 + m[0] * vx + m[1] * vy + m[2] * vz;
        let mac2 = t.1 * 0x1000 + m[3] * vx + m[4] * vy + m[5] * vz;
        let mac3 = t.2 * 0x1000 + m[6] * vx + m[7] * vy + m[8] * vz;
        self.set_mac_ir(mac1, mac2, mac3, shr, lm);
    }

    fn interpolate_color(&mut self, in1: i64, in2: i64, in3: i64, shr: u32, lm: bool) {
        let fc = (
            self.ctrl_s32(21) as i64,
            self.ctrl_s32(22) as i64,
            self.ctrl_s32(23) as i64,
        );
        self.set_mac_ir(
            (fc.0 << 12) - in1,
            (fc.1 << 12) - in2,
            (fc.2 << 12) - in3,
            shr,
            false,
        );

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let ir0 = self.ir(0);
        self.set_mac_ir(i1 * ir0 + in1, i2 * ir0 + in2, i3 * ir0 + in3, shr, lm);
    }

    fn push_rgb_from_mac(&mut self, code: u32) {
        let clamp = |v: i64| v.clamp(0, 0xff) as u32;
        let rgb = clamp((self.data[25] as i32 as i64) >> 4)
            | clamp((self.data[26] as i32 as i64) >> 4) << 8
            | clamp((self.data[27] as i32 as i64) >> 4) << 16
            | (code & 0xff00_0000);

        self.data[20] = self.data[21];
        self.data[21] = self.data[22];
        self.data[22] = rgb;
    }

    fn ncds_vertex(&mut self, v: usize, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };

        let vxy = self.data[v * 2];
        let (vx, vy, vz) = (
            Self::se16_i(vxy) as i64,
            Self::se16_hi_i(vxy) as i64,
            Self::se16_i(self.data[v * 2 + 1]) as i64,
        );

        let mac1 = self.ctrl_s16(8) as i64 * vx
            + self.ctrl_s16_hi(8) as i64 * vy
            + self.ctrl_s16(9) as i64 * vz;
        let mac2 = self.ctrl_s16_hi(9) as i64 * vx
            + self.ctrl_s16(10) as i64 * vy
            + self.ctrl_s16_hi(10) as i64 * vz;
        let mac3 = self.ctrl_s16(11) as i64 * vx
            + self.ctrl_s16_hi(11) as i64 * vy
            + self.ctrl_s16(12) as i64 * vz;
        self.set_mac_ir(mac1, mac2, mac3, shr, lm);

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let mac1 = self.ctrl_s32(13) as i64 * 0x1000
            + self.ctrl_s16(16) as i64 * i1
            + self.ctrl_s16_hi(16) as i64 * i2
            + self.ctrl_s16(17) as i64 * i3;
        let mac2 = self.ctrl_s32(14) as i64 * 0x1000
            + self.ctrl_s16_hi(17) as i64 * i1
            + self.ctrl_s16(18) as i64 * i2
            + self.ctrl_s16_hi(18) as i64 * i3;
        let mac3 = self.ctrl_s32(15) as i64 * 0x1000
            + self.ctrl_s16(19) as i64 * i1
            + self.ctrl_s16_hi(19) as i64 * i2
            + self.ctrl_s16(20) as i64 * i3;
        self.set_mac_ir(mac1, mac2, mac3, shr, lm);

        let rgba = self.data[6];
        let (r, g, b) = (
            (rgba & 0xff) as i64,
            ((rgba >> 8) & 0xff) as i64,
            ((rgba >> 16) & 0xff) as i64,
        );
        let m1 = (r * self.ir(1)) << 4;
        let m2 = (g * self.ir(2)) << 4;
        let m3 = (b * self.ir(3)) << 4;

        let ir0 = self.ir(0);
        self.set_mac_ir(
            (self.ctrl_s32(21) as i64 * 0x1000) - m1,
            (self.ctrl_s32(22) as i64 * 0x1000) - m2,
            (self.ctrl_s32(23) as i64 * 0x1000) - m3,
            shr,
            false,
        );
        let (d1, d2, d3) = (self.ir(1), self.ir(2), self.ir(3));

        self.set_mac_ir(d1 * ir0 + m1, d2 * ir0 + m2, d3 * ir0 + m3, shr, lm);

        let clamp = |v: i64| v.clamp(0, 0xff) as u32;
        let rgb = clamp(self.data[25] as i32 as i64 >> 4)
            | clamp(self.data[26] as i32 as i64 >> 4) << 8
            | clamp(self.data[27] as i32 as i64 >> 4) << 16
            | (rgba & 0xff00_0000);

        self.data[20] = self.data[21];
        self.data[21] = self.data[22];
        self.data[22] = rgb;
    }

    fn ncds(&mut self, sf: bool, lm: bool) {
        self.ncds_vertex(0, sf, lm);
    }

    fn ncdt(&mut self, sf: bool, lm: bool) {
        self.ncds_vertex(0, sf, lm);
        self.ncds_vertex(1, sf, lm);
        self.ncds_vertex(2, sf, lm);
    }

    fn ncs_vertex(&mut self, v: usize, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let (vx, vy, vz) = self.vertex(v);

        let m = self.matrix(1);
        self.mul_mat_vec(m, (0, 0, 0), vx, vy, vz, shr, lm);

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let m = self.matrix(2);
        let bk = self.bk();
        self.mul_mat_vec(m, bk, i1, i2, i3, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn ncs(&mut self, sf: bool, lm: bool) {
        self.ncs_vertex(0, sf, lm);
    }

    fn nct(&mut self, sf: bool, lm: bool) {
        self.ncs_vertex(0, sf, lm);
        self.ncs_vertex(1, sf, lm);
        self.ncs_vertex(2, sf, lm);
    }

    fn nccs_vertex(&mut self, v: usize, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let (vx, vy, vz) = self.vertex(v);

        let m = self.matrix(1);
        self.mul_mat_vec(m, (0, 0, 0), vx, vy, vz, shr, lm);

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let m = self.matrix(2);
        let bk = self.bk();
        self.mul_mat_vec(m, bk, i1, i2, i3, shr, lm);

        let (r, g, b) = self.rgbc();
        let in1 = (r * self.ir(1)) << 4;
        let in2 = (g * self.ir(2)) << 4;
        let in3 = (b * self.ir(3)) << 4;
        self.set_mac_ir(in1, in2, in3, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn nccs(&mut self, sf: bool, lm: bool) {
        self.nccs_vertex(0, sf, lm);
    }

    fn ncct(&mut self, sf: bool, lm: bool) {
        self.nccs_vertex(0, sf, lm);
        self.nccs_vertex(1, sf, lm);
        self.nccs_vertex(2, sf, lm);
    }

    fn cc(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let m = self.matrix(2);
        let bk = self.bk();
        self.mul_mat_vec(m, bk, i1, i2, i3, shr, lm);

        let (r, g, b) = self.rgbc();
        let in1 = (r * self.ir(1)) << 4;
        let in2 = (g * self.ir(2)) << 4;
        let in3 = (b * self.ir(3)) << 4;
        self.set_mac_ir(in1, in2, in3, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn cdp(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        let m = self.matrix(2);
        let bk = self.bk();
        self.mul_mat_vec(m, bk, i1, i2, i3, shr, lm);

        let (r, g, b) = self.rgbc();
        let in1 = (r * self.ir(1)) << 4;
        let in2 = (g * self.ir(2)) << 4;
        let in3 = (b * self.ir(3)) << 4;
        self.interpolate_color(in1, in2, in3, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn dcpl(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };

        let (r, g, b) = self.rgbc();
        let in1 = (r * self.ir(1)) << 4;
        let in2 = (g * self.ir(2)) << 4;
        let in3 = (b * self.ir(3)) << 4;
        self.interpolate_color(in1, in2, in3, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn dpcs_color(&mut self, color: (i64, i64, i64), shr: u32, lm: bool) {
        self.interpolate_color(color.0 << 16, color.1 << 16, color.2 << 16, shr, lm);

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn dpcs(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let color = self.rgbc();
        self.dpcs_color(color, shr, lm);
    }

    fn dpct(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        for _ in 0..3 {
            let rgb0 = self.data[20];
            let color = (
                (rgb0 & 0xff) as i64,
                ((rgb0 >> 8) & 0xff) as i64,
                ((rgb0 >> 16) & 0xff) as i64,
            );
            self.dpcs_color(color, shr, lm);
        }
    }

    fn intpl(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        self.interpolate_color(
            self.ir(1) << 12,
            self.ir(2) << 12,
            self.ir(3) << 12,
            shr,
            lm,
        );

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn gpf(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let ir0 = self.ir(0);
        self.set_mac_ir(
            self.ir(1) * ir0,
            self.ir(2) * ir0,
            self.ir(3) * ir0,
            shr,
            lm,
        );

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn gpl(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let ir0 = self.ir(0);
        let m1 = self.data[25] as i32 as i64;
        let m2 = self.data[26] as i32 as i64;
        let m3 = self.data[27] as i32 as i64;
        self.set_mac_ir(
            self.ir(1) * ir0 + (m1 << shr),
            self.ir(2) * ir0 + (m2 << shr),
            self.ir(3) * ir0 + (m3 << shr),
            shr,
            lm,
        );

        let code = self.data[6];
        self.push_rgb_from_mac(code);
    }

    fn op(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let d1 = self.ctrl_s16(0) as i64;
        let d2 = self.ctrl_s16(2) as i64;
        let d3 = self.ctrl_s16(4) as i64;

        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));
        self.set_mac_ir(
            i3 * d2 - i2 * d3,
            i1 * d3 - i3 * d1,
            i2 * d1 - i1 * d2,
            shr,
            lm,
        );
    }

    fn sqr(&mut self, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let (i1, i2, i3) = (self.ir(1), self.ir(2), self.ir(3));

        let mac1 = (i1 * i1) >> shr;
        let mac2 = (i2 * i2) >> shr;
        let mac3 = (i3 * i3) >> shr;

        self.data[25] = mac1 as u32;
        self.data[26] = mac2 as u32;
        self.data[27] = mac3 as u32;
        self.data[9] = self.saturate_ir(1, mac1, lm) as i16 as u16 as u32;
        self.data[10] = self.saturate_ir(2, mac2, lm) as i16 as u16 as u32;
        self.data[11] = self.saturate_ir(3, mac3, lm) as i16 as u16 as u32;
    }

    fn rtpt(&mut self, sf: bool, lm: bool) {
        self.rtps_vertex(0, sf, lm);
        self.rtps_vertex(1, sf, lm);
        self.rtps_vertex(2, sf, lm);
    }

    fn rtps(&mut self, sf: bool, lm: bool) {
        self.rtps_vertex(0, sf, lm);
    }

    fn rtps_vertex(&mut self, v: usize, sf: bool, lm: bool) {
        let vxy = self.data[v * 2];
        let vz_reg = self.data[v * 2 + 1];

        let vx = Self::se16_i(vxy) as i64;
        let vy = Self::se16_hi_i(vxy) as i64;
        let vz = Self::se16_i(vz_reg) as i64;

        let mac1 = (self.control[5] as i32 as i64) * 0x1000
            + self.ctrl_s16(0) as i64 * vx
            + self.ctrl_s16_hi(0) as i64 * vy
            + self.ctrl_s16(1) as i64 * vz;
        let mac2 = (self.control[6] as i32 as i64) * 0x1000
            + self.ctrl_s16_hi(1) as i64 * vx
            + self.ctrl_s16(2) as i64 * vy
            + self.ctrl_s16_hi(2) as i64 * vz;
        let mac3 = (self.control[7] as i32 as i64) * 0x1000
            + self.ctrl_s16(3) as i64 * vx
            + self.ctrl_s16_hi(3) as i64 * vy
            + self.ctrl_s16(4) as i64 * vz;

        self.set_mac_flag(1, mac1);
        self.set_mac_flag(2, mac2);
        self.set_mac_flag(3, mac3);

        let shift = if sf { 12 } else { 0 };
        let mac1 = mac1 >> shift;
        let mac2 = mac2 >> shift;
        let mac3 = mac3 >> shift;

        self.data[25] = mac1 as u32;
        self.data[26] = mac2 as u32;
        self.data[27] = mac3 as u32;

        let ir1 = self.saturate_ir(1, mac1, lm);
        let ir2 = self.saturate_ir(2, mac2, lm);

        let ir3_check = if sf { mac3 } else { mac3 >> 12 };
        if ir3_check > 0x7fff || ir3_check < -0x8000 {
            self.control[31] |= 1 << 22;
        }
        let ir3 = mac3.clamp(if lm { 0 } else { -0x8000 }, 0x7fff) as i32;

        self.data[9] = ir1 as i16 as u16 as u32;
        self.data[10] = ir2 as i16 as u16 as u32;
        self.data[11] = ir3 as i16 as u16 as u32;

        let sz3 = self.saturate_sz(if sf { mac3 } else { mac3 >> 12 });
        self.push_sz(sz3);

        let h = (self.control[26] & 0xffff) as u64;
        let n = if sz3 == 0 {
            self.control[31] |= 1 << 17;
            0x1ffffu64
        } else {
            let n = (h * 0x20000 / sz3 as u64 + 1) / 2;
            if n > 0x1ffff {
                self.control[31] |= 1 << 17;
                0x1ffff
            } else {
                n
            }
        };

        let mac0 = n as i64 * ir1 as i64 + self.ctrl_s32(24) as i64;
        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
        let sx = self.saturate_sx(mac0 >> 16);

        let mac0 = n as i64 * ir2 as i64 + self.ctrl_s32(25) as i64;
        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
        let sy = self.saturate_sy(mac0 >> 16);

        self.push_sxy(sx, sy);

        let mac0 = n as i64 * self.ctrl_s16(27) as i64 + self.ctrl_s32(28) as i64;
        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
        let ir0 = self.saturate_ir0(mac0 >> 12);
        self.data[8] = ir0 as u32;
    }

    fn nclip(&mut self) {
        let sx0 = Self::se16_i(self.data[12]) as i64;
        let sy0 = Self::se16_hi_i(self.data[12]) as i64;
        let sx1 = Self::se16_i(self.data[13]) as i64;
        let sy1 = Self::se16_hi_i(self.data[13]) as i64;
        let sx2 = Self::se16_i(self.data[14]) as i64;
        let sy2 = Self::se16_hi_i(self.data[14]) as i64;

        let mac0 = sx0 * sy1 + sx1 * sy2 + sx2 * sy0 - sx0 * sy2 - sx1 * sy0 - sx2 * sy1;

        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
    }

    fn avsz3(&mut self) {
        let mac0 = self.ctrl_s16(29) as i64
            * (self.data[17] as i64 + self.data[18] as i64 + self.data[19] as i64);

        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
        self.data[7] = self.saturate_sz(mac0 >> 12) as u32;
    }

    fn avsz4(&mut self) {
        let mac0 = self.ctrl_s16(30) as i64
            * (self.data[16] as i64
                + self.data[17] as i64
                + self.data[18] as i64
                + self.data[19] as i64);

        self.data[24] = mac0 as u32;
        self.set_mac0_flag(mac0);
        self.data[7] = self.saturate_sz(mac0 >> 12) as u32;
    }

    fn mvmva(&mut self, cmd: u32, sf: bool, lm: bool) {
        let shr = if sf { 12 } else { 0 };
        let mx = ((cmd >> 17) & 3) as usize;
        let vsel = ((cmd >> 15) & 3) as usize;
        let cv = ((cmd >> 13) & 3) as usize;

        let (vx, vy, vz) = match vsel {
            3 => (self.ir(1), self.ir(2), self.ir(3)),
            v => {
                let vxy = self.data[v * 2];
                (
                    Self::se16_i(vxy) as i64,
                    Self::se16_hi_i(vxy) as i64,
                    Self::se16_i(self.data[v * 2 + 1]) as i64,
                )
            }
        };

        let m = self.matrix(mx);

        let t = match cv {
            0 => (
                self.ctrl_s32(5) as i64,
                self.ctrl_s32(6) as i64,
                self.ctrl_s32(7) as i64,
            ),
            1 => (
                self.ctrl_s32(13) as i64,
                self.ctrl_s32(14) as i64,
                self.ctrl_s32(15) as i64,
            ),
            2 => (
                self.ctrl_s32(21) as i64,
                self.ctrl_s32(22) as i64,
                self.ctrl_s32(23) as i64,
            ),
            _ => (0, 0, 0),
        };

        if cv == 2 {
            // Hardware bug: T and the M(i,0)*Vx term never reach MAC. They still
            // drive the IR saturation flags, then get overwritten.
            let _ = self.saturate_ir(1, (t.0 * 0x1000 + m[0] * vx) >> shr, false);
            let _ = self.saturate_ir(2, (t.1 * 0x1000 + m[3] * vx) >> shr, false);
            let _ = self.saturate_ir(3, (t.2 * 0x1000 + m[6] * vx) >> shr, false);

            self.set_mac_ir(
                m[1] * vy + m[2] * vz,
                m[4] * vy + m[5] * vz,
                m[7] * vy + m[8] * vz,
                shr,
                lm,
            );
        } else {
            self.set_mac_ir(
                t.0 * 0x1000 + m[0] * vx + m[1] * vy + m[2] * vz,
                t.1 * 0x1000 + m[3] * vx + m[4] * vy + m[5] * vz,
                t.2 * 0x1000 + m[6] * vx + m[7] * vy + m[8] * vz,
                shr,
                lm,
            );
        }
    }

    fn set_mac_flag(&mut self, n: u32, value: i64) {
        if value > MAC_MAX {
            self.control[31] |= 1 << (30 - (n - 1));
        } else if value < MAC_MIN {
            self.control[31] |= 1 << (27 - (n - 1));
        }
    }

    fn set_mac0_flag(&mut self, value: i64) {
        if value > 0x7fff_ffff {
            self.control[31] |= 1 << 16;
        } else if value < -0x8000_0000 {
            self.control[31] |= 1 << 15;
        }
    }

    fn saturate_ir(&mut self, n: u32, value: i64, lm: bool) -> i32 {
        let min = if lm { 0 } else { -0x8000 };
        if value > 0x7fff || value < min {
            self.control[31] |= 1 << (24 - (n - 1));
        }
        value.clamp(min, 0x7fff) as i32
    }

    fn saturate_sz(&mut self, value: i64) -> u16 {
        if value > 0xffff || value < 0 {
            self.control[31] |= 1 << 18;
        }
        value.clamp(0, 0xffff) as u16
    }

    fn saturate_sx(&mut self, value: i64) -> i32 {
        if value > 0x3ff || value < -0x400 {
            self.control[31] |= 1 << 14;
        }
        value.clamp(-0x400, 0x3ff) as i32
    }

    fn saturate_sy(&mut self, value: i64) -> i32 {
        if value > 0x3ff || value < -0x400 {
            self.control[31] |= 1 << 13;
        }
        value.clamp(-0x400, 0x3ff) as i32
    }

    fn saturate_ir0(&mut self, value: i64) -> i32 {
        if value > 0x1000 || value < 0 {
            self.control[31] |= 1 << 12;
        }
        value.clamp(0, 0x1000) as i32
    }

    fn push_sz(&mut self, sz: u16) {
        self.data[16] = self.data[17];
        self.data[17] = self.data[18];
        self.data[18] = self.data[19];
        self.data[19] = sz as u32;
    }

    fn push_sxy(&mut self, sx: i32, sy: i32) {
        self.data[12] = self.data[13];
        self.data[13] = self.data[14];
        self.data[14] = sx as u16 as u32 | ((sy as u16 as u32) << 16);
    }

    fn ctrl_s16(&self, i: u32) -> i32 {
        Self::se16_i(self.control[i as usize])
    }

    fn ctrl_s16_hi(&self, i: u32) -> i32 {
        Self::se16_hi_i(self.control[i as usize])
    }

    fn ctrl_s32(&self, i: u32) -> i32 {
        self.control[i as usize] as i32
    }

    fn se16(v: u32) -> u32 {
        (v as u16 as i16 as i32) as u32
    }

    fn se16_i(v: u32) -> i32 {
        v as u16 as i16 as i32
    }

    fn se16_hi_i(v: u32) -> i32 {
        (v >> 16) as u16 as i16 as i32
    }

    fn ir(&self, n: u32) -> i64 {
        self.data[8 + n as usize] as u16 as i16 as i64
    }

    fn set_mac_ir(&mut self, mac1: i64, mac2: i64, mac3: i64, shr: u32, lm: bool) {
        self.set_mac_flag(1, mac1);
        self.set_mac_flag(2, mac2);
        self.set_mac_flag(3, mac3);

        self.data[25] = (mac1 >> shr) as u32;
        self.data[26] = (mac2 >> shr) as u32;
        self.data[27] = (mac3 >> shr) as u32;

        let ir1 = self.saturate_ir(1, mac1 >> shr, lm);
        let ir2 = self.saturate_ir(2, mac2 >> shr, lm);
        let ir3 = self.saturate_ir(3, mac3 >> shr, lm);

        self.data[9] = ir1 as i16 as u16 as u32;
        self.data[10] = ir2 as i16 as u16 as u32;
        self.data[11] = ir3 as i16 as u16 as u32;
    }

    fn matrix(&self, mx: usize) -> [i64; 9] {
        let m = match mx {
            0 => 0,  // RT
            1 => 8,  // LLM
            2 => 16, // LCM
            _ => {
                // hardware bug: garbage matrix built from RGBC and RT
                let r = (((self.data[6] & 0xff) << 4) as u16 as i16) as i64;
                let rt13 = self.ctrl_s16(1) as i64;
                let rt22 = self.ctrl_s16(2) as i64;
                return [-r, r, self.ir(0), rt13, rt13, rt13, rt22, rt22, rt22];
            }
        };

        [
            self.ctrl_s16(m) as i64,
            self.ctrl_s16_hi(m) as i64,
            self.ctrl_s16(m + 1) as i64,
            self.ctrl_s16_hi(m + 1) as i64,
            self.ctrl_s16(m + 2) as i64,
            self.ctrl_s16_hi(m + 2) as i64,
            self.ctrl_s16(m + 3) as i64,
            self.ctrl_s16_hi(m + 3) as i64,
            self.ctrl_s16(m + 4) as i64,
        ]
    }
}
