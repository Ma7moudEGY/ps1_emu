use std::{
    collections::VecDeque,
    fs::{self},
    io::{Error, ErrorKind::InvalidData},
    path::{Path, PathBuf},
};

use crate::interconnect::Addressable;

pub struct CdRom {
    index: u8,
    params: Vec<u8>,
    result: VecDeque<u8>,
    int_flags: u8,
    int_mask: u8,
    pending: VecDeque<(u32, u8, Vec<u8>)>,
    busy: bool,
    stat: u8,
    disc: Option<Disc>,
    lba: u32,
    mode: u8,
    filter_file: u8,
    filter_channel: u8,
    reading: bool,
    data: VecDeque<u8>,
    sector_timer: u32,
    /// LBA of the newest sector read from the disc (GetlocL).
    last_sector_lba: Option<u32>,
    total_cycles: u64,
}

impl CdRom {
    pub fn new(disc: Option<Disc>) -> Self {
        CdRom {
            index: 0,
            params: Vec::new(),
            result: VecDeque::new(),
            int_flags: 0,
            int_mask: 0x1f,
            pending: VecDeque::new(),
            busy: false,
            stat: 0x02,
            disc: disc,
            lba: 0,
            mode: 0,
            filter_file: 0,
            filter_channel: 0,
            reading: false,
            data: VecDeque::new(),
            sector_timer: 0,
            last_sector_lba: None,
            total_cycles: 0,
        }
    }

    pub fn irq(&self) -> bool {
        self.int_mask & self.int_flags & 0x1f != 0
    }

    /// Removes the loaded disc so it can be handed to a fresh `CdRom` on reset.
    pub fn take_disc(&mut self) -> Option<Disc> {
        self.disc.take()
    }

    /// Swaps the disc; the caller is expected to power-cycle the console.
    pub fn set_disc(&mut self, disc: Option<Disc>) {
        self.disc = disc;
    }

    fn status(&self) -> u8 {
        let mut r = self.index;

        if self.params.is_empty() {
            r |= 1 << 3;
        }

        if self.params.len() < 16 {
            r |= 1 << 4;
        }

        if !self.data.is_empty() {
            r |= 1 << 6;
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
            1 => self.result.pop_front().unwrap_or(0),
            2 => self.data.pop_front().unwrap_or(0),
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
        let s = self.stat;
        // cd cmd debug (disabled)

        match cmd {
            0x01 => self.respond(15_000, 3, vec![s]),
            0x02 => {
                let m = bcd(params.first().copied().unwrap_or(0)) as u32;
                let sec = bcd(params.get(1).copied().unwrap_or(0)) as u32;
                let f = bcd(params.get(2).copied().unwrap_or(0)) as u32;
                self.lba = (m * 60 * 75 + sec * 75 + f).saturating_sub(150);
                self.respond(15_000, 3, vec![s]);
            }
            0x03 | 0x04 | 0x05 => {
                // Play / Forward / Backward
                self.last_sector_lba = None;
                self.reading = false;
                self.stat = 0x82;
                self.respond(15_000, 3, vec![s]);
            }
            0x07 => {
                // Standby / MotorOn
                self.stat = 0x02;
                self.respond(15_000, 3, vec![s]);
                self.respond(1_000_000, 2, vec![0x02]);
            }
            0x08 => {
                // Stop
                self.last_sector_lba = None;
                self.reading = false;
                self.stat = 0x02;
                self.respond(15_000, 3, vec![s]);
                self.respond(1_000_000, 2, vec![0x02]);
            }
            // 0x06 => {
            //     self.reading = true;
            //     self.stat = 0x22;
            //     self.respond(15_000, 3, vec![s]);
            // }
            // 0x09 => {
            //     self.reading = false;
            //     self.stat = 0x02;
            //     self.respond(15_000, 3, vec![s]);
            //     self.respond(1_000_000, 2, vec![0x02]);
            // }
            0x06 | 0x1B => {
                // ReadN / ReadS
                self.data.clear();
                self.sector_timer = 0;
                self.last_sector_lba = None;
                self.reading = true;
                self.stat = 0x22;
                self.respond(15_000, 3, vec![s]);
            }
            0x09 => {
                // Pause
                self.data.clear();
                self.reading = false;
                self.stat = 0x02;
                self.respond(15_000, 3, vec![s]);
                self.respond(1_000_000, 2, vec![0x02]);
            }
            0x0A => {
                self.stat = 0x02;
                self.respond(15_000, 3, vec![s]);
                self.respond(900_000, 2, vec![0x02]);
            }
            0x0B => self.respond(15_000, 3, vec![s]),
            0x0C => self.respond(15_000, 3, vec![s]),
            0x0D => {
                // Setfilter file, channel
                self.filter_file = params.first().copied().unwrap_or(0);
                self.filter_channel = params.get(1).copied().unwrap_or(0);
                self.respond(15_000, 3, vec![s]);
            }
            0x0E => {
                self.mode = params.first().copied().unwrap_or(0);
                self.respond(15_000, 3, vec![s]);
            }
            0x0F => {
                // Getparam: stat, mode, 0, file, channel
                self.respond(
                    15_000,
                    3,
                    vec![s, self.mode, 0x00, self.filter_file, self.filter_channel],
                );
            }
            0x10 => {
                // GetlocL: header + subheader of the newest buffered sector
                let header = self
                    .last_sector_lba
                    .and_then(|lba| self.disc.as_ref().and_then(|d| d.sector_header(lba)));
                match header {
                    Some(header) => {
                        let sub = self
                            .last_sector_lba
                            .and_then(|lba| self.disc.as_ref().and_then(|d| d.subheader(lba)))
                            .unwrap_or([0; 4]);
                        self.respond(
                            15_000,
                            3,
                            vec![
                                header[0], header[1], header[2], header[3], sub[0], sub[1], sub[2],
                                sub[3],
                            ],
                        );
                    }
                    None => self.respond(15_000, 5, vec![0x01, 0x80]),
                }
            }
            0x11 => {
                // GetlocP: track, index, relative MSF, absolute MSF (all BCD)
                match self.disc.as_ref().and_then(|d| d.track_at(self.lba)) {
                    Some((track, track_start)) => {
                        let rel = self.lba.saturating_sub(track_start);
                        let (rm, rs, rf) = msf(rel);
                        let (am, asec, af) = msf(self.lba + 150);
                        self.respond(
                            15_000,
                            3,
                            vec![
                                to_bcd(track),
                                0x01,
                                to_bcd(rm),
                                to_bcd(rs),
                                to_bcd(rf),
                                to_bcd(am),
                                to_bcd(asec),
                                to_bcd(af),
                            ],
                        );
                    }
                    None => self.respond(15_000, 5, vec![0x01, 0x80]),
                }
            }
            0x13 => {
                let last = self.disc.as_ref().map_or(1, |d| d.last_track());
                self.respond(15_000, 3, vec![s, 0x01, to_bcd(last)]);
            }
            0x14 => {
                let track = bcd(params.first().copied().unwrap_or(0));
                let start = if track == 0 {
                    150
                } else {
                    self.disc
                        .as_ref()
                        .and_then(|d| d.track_start(track))
                        .map_or(150, |n| n + 150)
                };
                let (m, sec, f) = msf(start);
                self.respond(15_000, 3, vec![s, to_bcd(m), to_bcd(sec), to_bcd(f)]);
            }
            0x15 => {
                self.last_sector_lba = None;
                self.respond(15_000, 3, vec![s]);
                self.respond(50_000, 2, vec![s]);
            }
            0x19 => match params.first() {
                Some(0x20) => self.respond(15_000, 3, vec![0x97, 0x01, 0x10, 0xc2]),
                _ => todo!("cdrom_test_{:02x?}", params),
            },
            0x1A => {
                self.respond(15_000, 3, vec![s]);
                if self.disc.is_some() {
                    self.respond(
                        50_000,
                        2,
                        vec![0x02, 0x00, 0x20, 0x00, b'S', b'C', b'E', b'A'],
                    );
                } else {
                    self.respond(50_000, 5, vec![0x08, 0x40, 0, 0, 0, 0, 0, 0]);
                }
            }
            0x1E => {
                self.respond(15_000, 3, vec![s]);
                self.respond(33_868_800, 2, vec![s]);
            }
            0x1C => {
                // Reset
                self.last_sector_lba = None;
                self.reading = false;
                self.stat = 0x02;
                self.respond(15_000, 3, vec![s]);
            }
            _ => todo!("unhandled_cdrom_command_{:02x}_params_{:02x?}", cmd, params),
        }
    }

    fn respond(&mut self, delay: u32, irq: u8, bytes: Vec<u8>) {
        self.pending.push_back((delay, irq, bytes));
        self.busy = true;
    }

    pub fn sync(&mut self, cycles: u32) {
        self.total_cycles += cycles as u64;
        // A new sector replaces the buffer even if the host left unread bytes
        // (e.g. EDC/ECC when reading 12-byte header + 2048-byte data out of a
        // 2340-byte "whole sector" read). Only the previous INT1 must be acked.
        if self.reading && self.int_flags == 0 {
            self.sector_timer += cycles;

            // mode bit 7: double speed (2x) vs single speed (1x)
            let sector_cycles = if self.mode & 0x80 != 0 {
                SECTOR_CYCLES
            } else {
                SECTOR_CYCLES * 2
            };

            if self.sector_timer >= sector_cycles {
                self.sector_timer = 0;

                // mode bit 5: whole sector (0x924 bytes) instead of 2048 data bytes
                let whole = self.mode & 0x20 != 0;

                let sub = self.disc.as_ref().and_then(|d| d.subheader(self.lba));
                let filtered = self.mode & 0x08 != 0
                    && sub.map_or(false, |sh| sh[2] & 0x04 != 0)
                    && sub.map_or(false, |sh| {
                        sh[0] != self.filter_file || sh[1] != self.filter_channel
                    });

                if filtered {
                    // ADPCM sector for a different file/channel: consume it, no INT1.
                    self.last_sector_lba = Some(self.lba);
                    self.lba += 1;
                } else if let Some(sec) = self.disc.as_ref().and_then(|d| d.sector(self.lba, whole))
                {
                    self.last_sector_lba = Some(self.lba);
                    self.data = sec.into_iter().collect();
                    self.int_flags = 1; // INT1
                    self.result = VecDeque::from([self.stat]); // INT1 returns stat
                    self.lba += 1;
                }
            }
        }

        let Some(front) = self.pending.front_mut() else {
            return;
        };
        if front.0 > cycles {
            front.0 -= cycles;
            return;
        }
        front.0 = 0;
        if self.int_flags != 0 {
            return;
        }
        let (_, irq, bytes) = self.pending.pop_front().unwrap();
        self.busy = !self.pending.is_empty();
        self.int_flags = irq;
        self.result = bytes.into_iter().collect();
    }

    pub fn data_len(&self) -> usize {
        self.data.len()
    }

    pub fn pop_byte(&mut self) -> u8 {
        self.data.pop_front().unwrap_or(0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum TrackMode {
    Mode1,
    Mode2,
    Audio,
}

pub struct Track {
    pub number: u8,
    pub start_lba: u32,
    pub file_offset: u64,
    pub mode: TrackMode,
}

pub struct Disc {
    data: Vec<u8>,
    tracks: Vec<Track>,
    sector_size: usize,
}

impl Disc {
    /// Loads a `.cue` sheet, or a raw `.bin`/`.iso`/`.img` image.
    pub fn open(path: &Path) -> std::io::Result<Disc> {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        match extension.as_str() {
            "cue" => Disc::from_cue(path),
            _ => Disc::from_bin(path),
        }
    }

    pub fn from_bin(path: &Path) -> std::io::Result<Disc> {
        let data = fs::read(path)?;
        let sector_size = if data.len() % 2352 == 0 {
            2352
        } else if data.len() % 2048 == 0 {
            2048
        } else {
            return Err(Error::new(InvalidData, "bad_bin_size"));
        };

        Ok(Disc {
            data,
            tracks: vec![Track {
                number: 1,
                start_lba: 0,
                file_offset: 0,
                mode: TrackMode::Mode2,
            }],
            sector_size,
        })
    }

    fn offset_of(&self, lba: u32) -> Option<usize> {
        let track = self.tracks.iter().rev().find(|t| lba >= t.start_lba)?;

        if track.mode == TrackMode::Audio {
            return None;
        }

        let rel = (lba - track.start_lba) as usize;
        let sec = track.file_offset as usize + rel * self.sector_size;
        let skip = if self.sector_size == 2352 {
            match self.data.get(sec + 15)? {
                1 => 16,
                _ => 24,
            }
        } else {
            0
        };

        Some(track.file_offset as usize + rel * self.sector_size + skip)
    }

    // pub fn user_data(&self, lba: u32) -> Option<[u8; 2048]> {
    //     let off = self.offset_of(lba)?;
    //     let bytes = self.data.get(off..off + 2048)?;

    //     bytes.try_into().ok()
    // }

    pub fn from_cue(path: &Path) -> std::io::Result<Disc> {
        let text = fs::read_to_string(path)?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));

        let mut bin_path: Option<PathBuf> = None;
        let mut tracks: Vec<Track> = Vec::new();
        let mut pending: Option<(u8, TrackMode)> = None;
        let mut sector_size: Option<usize> = None;

        for line in text.lines() {
            let line = line.trim();

            if line.is_empty() {
                continue;
            }

            let (kw, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let kw = kw.to_ascii_uppercase();
            let rest = rest.trim();

            match kw.as_str() {
                "FILE" => {
                    if bin_path.is_some() {
                        return Err(Error::new(
                            InvalidData,
                            "cue_with_multiple_files_unsupported",
                        ));
                    }

                    let name = if let Some(s) = rest.strip_prefix('"') {
                        s.split('"').next().unwrap_or("")
                    } else {
                        rest.split_whitespace().next().unwrap_or("")
                    };

                    if name.is_empty() {
                        return Err(Error::new(InvalidData, "cue_file_has_no_name"));
                    }

                    bin_path = Some(dir.join(name));
                }
                "TRACK" => {
                    let mut it = rest.split_whitespace();

                    let number = it
                        .next()
                        .and_then(|s| s.parse::<u8>().ok())
                        .ok_or_else(|| Error::new(InvalidData, "bad_cue_track_number"))?;

                    let (mode, size) = match it.next() {
                        Some(m) if m.eq_ignore_ascii_case("AUDIO") => (TrackMode::Audio, 2352),
                        Some(m) if m.eq_ignore_ascii_case("MODE1/2352") => (TrackMode::Mode1, 2352),
                        Some(m) if m.eq_ignore_ascii_case("MODE2/2352") => (TrackMode::Mode2, 2352),
                        Some(m) if m.eq_ignore_ascii_case("MODE1/2048") => (TrackMode::Mode1, 2048),
                        Some(m) => {
                            return Err(Error::new(
                                InvalidData,
                                format!("unsupported_cue_track_mode_{}", m),
                            ));
                        }
                        None => return Err(Error::new(InvalidData, "cue_track_has_no_mode")),
                    };

                    if let Some(existing) = sector_size {
                        if existing != size {
                            return Err(Error::new(InvalidData, "cue_mixed_sector_sizes"));
                        }
                    }
                    sector_size = Some(size);

                    pending = Some((number, mode));
                }
                "INDEX" => {
                    let Some((number, mode)) = pending else {
                        continue;
                    };

                    let mut it = rest.split_whitespace();
                    let index = it.next();

                    if index != Some("01") {
                        continue;
                    }

                    let msf = it
                        .next()
                        .and_then(parse_msf)
                        .ok_or_else(|| Error::new(InvalidData, "bad_cue_index_msf"))?;

                    tracks.push(Track {
                        number: number,
                        start_lba: msf.saturating_sub(150),
                        file_offset: 0,
                        mode: mode,
                    });

                    pending = None;
                }
                _ => {}
            }
        }

        let bin_path = bin_path.ok_or_else(|| Error::new(InvalidData, "cue_has_no_file"))?;
        let sector_size =
            sector_size.ok_or_else(|| Error::new(InvalidData, "cue_has_no_tracks"))?;

        let data = fs::read(bin_path)?;

        if data.len() % sector_size != 0 {
            return Err(Error::new(
                InvalidData,
                "bin_size_not_multiple_of_sector_size",
            ));
        }

        tracks.sort_by_key(|t| t.start_lba);

        Ok(Disc {
            data,
            tracks,
            sector_size,
        })
    }

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn last_track(&self) -> u8 {
        self.tracks.iter().map(|t| t.number).max().unwrap_or(1)
    }

    pub fn track_start(&self, number: u8) -> Option<u32> {
        self.tracks
            .iter()
            .find(|t| t.number == number)
            .map(|t| t.start_lba)
    }

    /// Track number and its first LBA for the track containing `lba`.
    pub fn track_at(&self, lba: u32) -> Option<(u8, u32)> {
        self.tracks
            .iter()
            .rev()
            .find(|t| lba >= t.start_lba)
            .map(|t| (t.number, t.start_lba))
    }

    /// Raw Mode2 header: minute, second, frame, sector mode (BCD).
    pub fn sector_header(&self, lba: u32) -> Option<[u8; 4]> {
        let track = self.tracks.iter().rev().find(|t| lba >= t.start_lba)?;
        if track.mode == TrackMode::Audio {
            return None;
        }
        if self.sector_size == 2352 {
            let rel = (lba - track.start_lba) as usize;
            let sec = track.file_offset as usize + rel * self.sector_size;
            self.data.get(sec + 12..sec + 16)?.try_into().ok()
        } else {
            let (m, s, f) = msf(lba + 150);
            Some([to_bcd(m), to_bcd(s), to_bcd(f), 2])
        }
    }

    pub fn subheader(&self, lba: u32) -> Option<[u8; 4]> {
        let track = self.tracks.iter().rev().find(|t| lba >= t.start_lba)?;
        if track.mode == TrackMode::Audio || self.sector_size != 2352 {
            return None;
        }
        let rel = (lba - track.start_lba) as usize;
        let sec = track.file_offset as usize + rel * self.sector_size;
        // Mode1 sectors have no subheader.
        if self.data.get(sec + 15)? != &2 {
            return None;
        }
        self.data.get(sec + 16..sec + 20)?.try_into().ok()
    }

    pub fn sector(&self, lba: u32, raw_2340: bool) -> Option<Vec<u8>> {
        let track = self.tracks.iter().rev().find(|t| lba >= t.start_lba)?;
        if track.mode == TrackMode::Audio {
            return None;
        }
        let rel = (lba - track.start_lba) as usize;
        let sec = track.file_offset as usize + rel * self.sector_size;
        if raw_2340 && self.sector_size == 2352 {
            self.data.get(sec + 12..sec + 2352).map(|b| b.to_vec())
        } else {
            let skip = if self.sector_size == 2352 {
                match self.data.get(sec + 15)? {
                    1 => 16,
                    _ => 24,
                }
            } else {
                0
            };
            self.data
                .get(sec + skip..sec + skip + 2048)
                .map(|b| b.to_vec())
        }
    }

    pub fn user_data(&self, lba: u32) -> Option<[u8; 2048]> {
        self.sector(lba, false)?.try_into().ok()
    }
}

fn parse_msf(s: &str) -> Option<u32> {
    let mut p = s.split(':');
    let m: u32 = p.next()?.parse().ok()?;
    let s: u32 = p.next()?.parse().ok()?;
    let f: u32 = p.next()?.parse().ok()?;
    Some((m * 60 + s) * 75 + f)
}

fn bcd(v: u8) -> u8 {
    (v >> 4) * 10 + (v & 0xf)
}

fn to_bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

fn msf(lba: u32) -> (u8, u8, u8) {
    (
        ((lba / (60 * 75)) % 100) as u8,
        ((lba / 75) % 60) as u8,
        (lba % 75) as u8,
    )
}

const SECTOR_CYCLES: u32 = 225_792; // 2x speed: 33868800 * 2352 / 4 / 44100 / 2
