use std::fs;
use std::io;
use std::path::PathBuf;

/// Raw 128 KiB memory card image: 16 blocks of 8 KiB, 128-byte frames.
pub const CARD_SIZE: usize = 0x20000;
pub const FRAME_SIZE: usize = 0x80;
const ADDRESS_MASK: u16 = 0x3ff;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Command,

    ReadCardId1,
    ReadCardId2,
    ReadAddressMsb,
    ReadAddressLsb,
    ReadAck1,
    ReadAck2,
    ReadConfirmMsb,
    ReadConfirmLsb,
    ReadData,
    ReadChecksum,
    ReadEnd,

    WriteCardId1,
    WriteCardId2,
    WriteAddressMsb,
    WriteAddressLsb,
    WriteData,
    WriteChecksum,
    WriteAck1,
    WriteAck2,
    WriteEnd,

    GetIdCardId1,
    GetIdCardId2,
    GetIdAck1,
    GetIdAck2,
    GetId1,
    GetId2,
    GetId3,
    GetId4,
}

pub struct MemoryCard {
    data: Vec<u8>,
    path: PathBuf,
    dirty: bool,
    /// FLAG bit 3: set until the first sector write after insertion/reset.
    no_write_yet: bool,
    state: State,
    address: u16,
    offset: usize,
    checksum: u8,
    last_byte: u8,
}

impl MemoryCard {
    /// Opens a raw `.mcr` image, creating and formatting one when missing or
    /// the wrong size.
    pub fn open<P: Into<PathBuf>>(path: P) -> Self {
        let path = path.into();

        match fs::read(&path) {
            Ok(image) if image.len() == CARD_SIZE => {
                let mut card = Self::with_path(path);
                card.data.copy_from_slice(&image);
                card
            }
            Ok(image) => {
                eprintln!(
                    "memcard: {} is {} bytes, expected {}; formatting",
                    path.display(),
                    image.len(),
                    CARD_SIZE
                );
                let mut card = Self::with_path(path);
                card.format();
                card.save_or_warn();
                card
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let mut card = Self::with_path(path);
                card.format();
                card.save_or_warn();
                card
            }
            Err(e) => {
                eprintln!(
                    "memcard: could not read {}: {e}; saves will not persist",
                    path.display()
                );
                let mut card = Self::with_path(PathBuf::new());
                card.format();
                card.dirty = false;
                card
            }
        }
    }

    fn with_path(path: PathBuf) -> Self {
        MemoryCard {
            data: vec![0; CARD_SIZE],
            path,
            dirty: false,
            no_write_yet: true,
            state: State::Idle,
            address: 0,
            offset: 0,
            checksum: 0,
            last_byte: 0,
        }
    }

    #[cfg(test)]
    fn blank() -> Self {
        let mut card = Self::with_path(PathBuf::new());
        card.format();
        card.dirty = false;
        card
    }

    /// Builds the same blank layout the BIOS uses when formatting a card.
    fn format(&mut self) {
        self.data.fill(0xff);

        // Header frame.
        {
            let frame = &mut self.data[0..FRAME_SIZE];
            frame.fill(0);
            frame[0] = b'M';
            frame[1] = b'C';
            frame[FRAME_SIZE - 1] = checksum(frame);
        }

        // Directory frames: free with no next block.
        for index in 1..16 {
            let frame = &mut self.data[index * FRAME_SIZE..(index + 1) * FRAME_SIZE];
            frame.fill(0);
            frame[0] = 0xa0; // free
            frame[8] = 0xff;
            frame[9] = 0xff;
            frame[FRAME_SIZE - 1] = checksum(frame);
        }

        // Broken-sector list: no broken sector.
        for index in 16..36 {
            let frame = &mut self.data[index * FRAME_SIZE..(index + 1) * FRAME_SIZE];
            frame.fill(0);
            frame[0..4].fill(0xff);
            frame[8] = 0xff;
            frame[9] = 0xff;
            frame[FRAME_SIZE - 1] = checksum(frame);
        }

        // Broken-sector replacement data, unused frames.
        self.data[36 * FRAME_SIZE..63 * FRAME_SIZE].fill(0);

        // Write-test frame is a copy of the header.
        self.data.copy_within(0..FRAME_SIZE, 63 * FRAME_SIZE);

        self.dirty = true;
        self.no_write_yet = true;
        self.reset_transfer();
    }

    /// Serial transfer: returns (reply byte, whether the card asserts /ACK).
    pub fn transfer(&mut self, data_in: u8) -> (u8, bool) {
        let mut data_out = 0u8;
        let mut ack = false;

        match self.state {
            State::Idle => {
                if data_in == 0x81 {
                    data_out = 0xff;
                    ack = true;
                    self.state = State::Command;
                }
            }
            State::Command => match data_in {
                0x52 => {
                    data_out = self.flag();
                    ack = true;
                    self.state = State::ReadCardId1;
                }
                0x57 => {
                    data_out = self.flag();
                    ack = true;
                    self.state = State::WriteCardId1;
                }
                0x53 => {
                    data_out = self.flag();
                    ack = true;
                    self.state = State::GetIdCardId1;
                }
                _ => {
                    data_out = self.flag();
                    ack = false;
                    self.state = State::Idle;
                }
            },

            State::ReadCardId1 => {
                data_out = 0x5a;
                ack = true;
                self.state = State::ReadCardId2;
            }
            State::ReadCardId2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::ReadAddressMsb;
            }
            State::ReadAddressMsb => {
                data_out = 0x00;
                ack = true;
                self.address = (self.address & 0x00ff) | ((data_in as u16) << 8);
                self.state = State::ReadAddressLsb;
            }
            State::ReadAddressLsb => {
                data_out = self.last_byte;
                ack = true;
                self.address = (self.address & 0xff00) | data_in as u16;
                self.offset = 0;
                self.state = State::ReadAck1;
            }
            State::ReadAck1 => {
                data_out = 0x5c;
                ack = true;
                self.state = State::ReadAck2;
            }
            State::ReadAck2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::ReadConfirmMsb;
            }
            State::ReadConfirmMsb => {
                data_out = if self.address > ADDRESS_MASK {
                    0xff
                } else {
                    (self.address >> 8) as u8
                };
                ack = true;
                self.state = State::ReadConfirmLsb;
            }
            State::ReadConfirmLsb => {
                let valid = self.address <= ADDRESS_MASK;
                data_out = if valid { self.address as u8 } else { 0xff };
                ack = valid;
                self.state = if valid {
                    State::ReadData
                } else {
                    State::Idle
                };
            }
            State::ReadData => {
                let bits = if self.address <= ADDRESS_MASK {
                    self.data[self.address as usize * FRAME_SIZE + self.offset]
                } else {
                    0xff
                };

                if self.offset == 0 {
                    self.checksum =
                        (self.address >> 8) as u8 ^ self.address as u8 ^ bits;
                } else {
                    self.checksum ^= bits;
                }

                data_out = bits;
                ack = true;
                self.offset += 1;
                if self.offset == FRAME_SIZE {
                    self.offset = 0;
                    self.state = State::ReadChecksum;
                }
            }
            State::ReadChecksum => {
                data_out = self.checksum;
                ack = true;
                self.state = State::ReadEnd;
            }
            State::ReadEnd => {
                data_out = 0x47;
                ack = false;
                self.state = State::Idle;
            }

            State::WriteCardId1 => {
                data_out = 0x5a;
                ack = true;
                self.state = State::WriteCardId2;
            }
            State::WriteCardId2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::WriteAddressMsb;
            }
            State::WriteAddressMsb => {
                data_out = 0x00;
                ack = true;
                self.address = (self.address & 0x00ff) | ((data_in as u16) << 8);
                self.state = State::WriteAddressLsb;
            }
            State::WriteAddressLsb => {
                data_out = self.last_byte;
                ack = true;
                self.address = (self.address & 0xff00) | data_in as u16;
                self.offset = 0;
                self.state = State::WriteData;
            }
            State::WriteData => {
                if self.offset == 0 {
                    self.checksum =
                        (self.address >> 8) as u8 ^ self.address as u8 ^ data_in;
                    self.no_write_yet = false;
                } else {
                    self.checksum ^= data_in;
                }

                if self.address <= ADDRESS_MASK {
                    let index = self.address as usize * FRAME_SIZE + self.offset;
                    if self.data[index] != data_in {
                        self.data[index] = data_in;
                        self.dirty = true;
                    }
                }

                data_out = self.last_byte;
                ack = true;
                self.offset += 1;
                if self.offset == FRAME_SIZE {
                    self.offset = 0;
                    self.state = State::WriteChecksum;
                }
            }
            State::WriteChecksum => {
                // Reuse checksum for the end byte: 47=good, 4E=bad checksum, FF=bad sector.
                self.checksum = if self.address > ADDRESS_MASK {
                    0xff
                } else if data_in == self.checksum {
                    0x47
                } else {
                    0x4e
                };
                data_out = self.last_byte;
                ack = true;
                self.state = State::WriteAck1;
            }
            State::WriteAck1 => {
                data_out = 0x5c;
                ack = true;
                self.state = State::WriteAck2;
            }
            State::WriteAck2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::WriteEnd;
            }
            State::WriteEnd => {
                data_out = self.checksum;
                ack = false;
                self.state = State::Idle;
            }

            State::GetIdCardId1 => {
                data_out = 0x5a;
                ack = true;
                self.state = State::GetIdCardId2;
            }
            State::GetIdCardId2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::GetIdAck1;
            }
            State::GetIdAck1 => {
                data_out = 0x5c;
                ack = true;
                self.state = State::GetIdAck2;
            }
            State::GetIdAck2 => {
                data_out = 0x5d;
                ack = true;
                self.state = State::GetId1;
            }
            State::GetId1 => {
                data_out = 0x04;
                ack = true;
                self.state = State::GetId2;
            }
            State::GetId2 => {
                data_out = 0x00;
                ack = true;
                self.state = State::GetId3;
            }
            State::GetId3 => {
                data_out = 0x00;
                ack = true;
                self.state = State::GetId4;
            }
            State::GetId4 => {
                data_out = 0x80;
                ack = false;
                self.state = State::Idle;
            }
        }

        self.last_byte = data_in;
        (data_out, ack)
    }

    fn flag(&self) -> u8 {
        if self.no_write_yet { 0x08 } else { 0x00 }
    }

    /// Aborts any in-progress conversation (e.g. /SELECT toggled).
    pub fn reset_transfer(&mut self) {
        self.state = State::Idle;
        self.address = 0;
        self.offset = 0;
        self.checksum = 0;
        self.last_byte = 0;
    }

    /// Console reset: the card stays inserted and its data survives, but the
    /// FLAG byte returns to its power-up value.
    pub fn reset_console(&mut self) {
        self.reset_transfer();
        self.no_write_yet = true;
    }

    /// Writes the card to disk if a transfer changed it.
    pub fn save_if_dirty(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }

        if self.path.as_os_str().is_empty() {
            return Ok(());
        }

        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let tmp = self.path.with_extension("mcr.tmp");
        fs::write(&tmp, &self.data)?;
        fs::rename(&tmp, &self.path)?;
        self.dirty = false;
        Ok(())
    }

    fn save_or_warn(&mut self) {
        if let Err(e) = self.save_if_dirty() {
            eprintln!("memcard: could not save {}: {e}", self.path.display());
        }
    }
}

fn checksum(frame: &[u8]) -> u8 {
    frame[..FRAME_SIZE - 1].iter().fold(0, |acc, &byte| acc ^ byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(card: &mut MemoryCard, bytes: &[u8]) -> Vec<(u8, bool)> {
        bytes.iter().map(|&byte| card.transfer(byte)).collect()
    }

    fn checksum(address: u16, data: &[u8]) -> u8 {
        data.iter()
            .fold((address >> 8) as u8 ^ address as u8, |acc, &byte| {
                acc ^ byte
            })
    }

    #[test]
    fn formats_a_valid_blank_card() {
        let card = MemoryCard::blank();

        assert_eq!(&card.data[0..2], b"MC");
        assert_eq!(card.data[0x7f], 0x0e);

        for frame in 1..16 {
            let start = frame * FRAME_SIZE;
            assert_eq!(card.data[start], 0xa0);
            assert_eq!(card.data[start + 8], 0xff);
            assert_eq!(card.data[start + 9], 0xff);
            assert_eq!(card.data[start + 0x7f], 0xa0);
        }

        assert_eq!(&card.data[63 * FRAME_SIZE..64 * FRAME_SIZE], &card.data[..FRAME_SIZE]);
    }

    #[test]
    fn reads_a_sector() {
        let mut card = MemoryCard::blank();
        let sector = 0x0123usize;
        for i in 0..FRAME_SIZE {
            card.data[sector * FRAME_SIZE + i] = (i as u8).wrapping_mul(7).wrapping_add(3);
        }

        let expected: Vec<u8> = card.data[sector * FRAME_SIZE..(sector + 1) * FRAME_SIZE].to_vec();
        let expected_checksum = checksum(sector as u16, &expected);

        let mut bytes = vec![0x81, 0x52, 0x00, 0x00, 0x01, 0x23];
        bytes.extend(std::iter::repeat_n(0x00, 2 + 2 + FRAME_SIZE + 1 + 1));
        let replies = feed(&mut card, &bytes);

        assert_eq!(replies.len(), 140);
        assert_eq!(replies[0], (0xff, true));
        assert_eq!(replies[1], (0x08, true));
        assert_eq!(replies[2].0, 0x5a);
        assert_eq!(replies[3].0, 0x5d);
        assert_eq!(replies[4].0, 0x00);
        assert_eq!(replies[5].0, 0x01);
        assert_eq!(replies[6].0, 0x5c);
        assert_eq!(replies[7].0, 0x5d);
        assert_eq!(replies[8].0, 0x01);
        assert_eq!(replies[9].0, 0x23);

        for (i, &byte) in expected.iter().enumerate() {
            assert_eq!(replies[10 + i].0, byte);
        }
        assert_eq!(replies[138].0, expected_checksum);
        assert_eq!(replies[139], (0x47, false));
    }

    #[test]
    fn writes_a_sector_and_clears_flag() {
        let mut card = MemoryCard::blank();
        let sector = 0x0042u16;
        let data: Vec<u8> = (0..FRAME_SIZE).map(|i| (i as u8) ^ 0x3c).collect();
        let chk = checksum(sector, &data);

        let mut bytes = vec![0x81, 0x57, 0x00, 0x00, (sector >> 8) as u8, sector as u8];
        bytes.extend_from_slice(&data);
        bytes.push(chk);
        bytes.extend_from_slice(&[0x00, 0x00, 0x00]);
        let replies = feed(&mut card, &bytes);

        assert_eq!(replies.len(), 138);
        assert_eq!(replies[1], (0x08, true));
        assert_eq!(replies[135].0, 0x5c);
        assert_eq!(replies[136].0, 0x5d);
        assert_eq!(replies[137], (0x47, false));
        assert_eq!(
            &card.data[sector as usize * FRAME_SIZE..(sector as usize + 1) * FRAME_SIZE],
            &data[..]
        );
        assert!(card.dirty);

        card.reset_transfer();
        let replies = feed(&mut card, &[0x81, 0x53, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(replies[1], (0x00, true));
    }

    #[test]
    fn reports_bad_checksum() {
        let mut card = MemoryCard::blank();
        let sector = 0x0001u16;
        let data = [0x55u8; FRAME_SIZE];

        let mut bytes = vec![0x81, 0x57, 0x00, 0x00, 0x00, 0x01];
        bytes.extend_from_slice(&data);
        bytes.push(0xff); // wrong checksum
        bytes.extend_from_slice(&[0x00, 0x00, 0x00]);
        let replies = feed(&mut card, &bytes);

        assert_eq!(replies[137], (0x4e, false));
    }

    #[test]
    fn rejects_invalid_sector() {
        let mut card = MemoryCard::blank();
        let bytes = [0x81, 0x52, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00];
        let replies = feed(&mut card, &bytes);

        assert_eq!(replies[8].0, 0xff);
        assert_eq!(replies[9].0, 0xff);
        assert!(!replies[9].1);
    }

    #[test]
    fn responds_to_get_id() {
        let mut card = MemoryCard::blank();
        let bytes = [0x81, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        let replies = feed(&mut card, &bytes);

        let reply_bytes: Vec<u8> = replies.iter().map(|&(byte, _)| byte).collect();
        assert_eq!(
            reply_bytes,
            vec![0xff, 0x08, 0x5a, 0x5d, 0x5c, 0x5d, 0x04, 0x00, 0x00, 0x80]
        );
        assert_eq!(replies[9], (0x80, false));
    }
}
