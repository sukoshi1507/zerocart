// SPDX-License-Identifier: GPL-3.0-or-later
//! X-death's "MD Dumper" (STM32, sold on Tindie): a Mega Drive cartridge dumper and flasher.
//!
//! Ported from the host software and the open-hardware firmware of https://github.com/X-death25/MD_Dumper (GPL-3.0).
//! It is a vendor-class USB device (0483:5740), not a serial port: commands are 64-byte packets on bulk endpoint 0x01,
//! answers come back on 0x82. The cartridge is addressed in 16-bit words. Unlike the Krikzz programmer, the firmware
//! does the flash erase (whole chip) and programming itself, with an algorithm number chosen from the chip's ids.
//! The behaviour relied on was also checked with the author against the firmware of the board that is sold.
//!
//! NOT YET TRIED ON HARDWARE: everything here is checked against a simulation of the firmware only.
use crate::krikzz::MdDump;
use crate::megadrive::{self, Checksum16, MdHeader, MdProgrammer};
use crate::{Error, Result};
use std::path::Path;
use std::time::{Duration, Instant};

pub const USB_VID: u16 = 0x0483;
/// STMicroelectronics' generic id, shared by many STM32 boards: see [`find_ports_in`] and [`MdDumper::connect`].
pub const USB_PID: u16 = 0x5740;
const EP_OUT: u8 = 0x01;
const EP_IN: u8 = 0x82;

/// One USB packet, both ways.
pub type Packet = [u8; 64];

const WAKEUP: u8 = 0x10;
const READ_MD: u8 = 0x11;
const READ_MD_SAVE: u8 = 0x12;
const WRITE_MD_SAVE: u8 = 0x13;
const WRITE_MD_FLASH: u8 = 0x14;
const ERASE_MD_FLASH: u8 = 0x15;
const INFOS_ID: u8 = 0x18;
/// "MAPPER_SSF2" in the reference: one byte written to a cartridge register (/TIME area). No answer.
const WRITE_REGISTER: u8 = 0x20;
const SEND_FLASH_ALGO: u8 = 0x65;
/// Write algorithm 5: the host fills a page buffer of the board, then asks for it to be programmed.
const CREATE_PAGE_BUFFER: u8 = 0x60;
const WRITE_PAGE_BUFFER: u8 = 0x61;
const FLASH_PAGE_BUFFER: u8 = 0x62;

/// Sega's register that maps the save RAM over the ROM at 0x200000.
const SRAM_REGISTER: u32 = 0xA130F1;
/// The SSF2 mapper registers of the 512 KiB windows at 0x200000 and 0x280000.
const BANK4_REGISTER: u32 = 0xA130F9;
const BANK_SIZE: usize = 0x80000;
const SAVE_WINDOW: u32 = 0x200000;
/// What the cartridge connector addresses without a mapper.
pub const FLAT_BYTES: usize = 0x400000;
/// Data bytes of one programming packet (27 words).
const PROGRAM_CHUNK: usize = 54;
/// The page of the chips of write algorithm 5.
const PAGE: usize = 256;
const PAGE_ALGO: u8 = 5;
/// A page takes a few milliseconds to program.
const PAGE_TIMEOUT: Duration = Duration::from_secs(1);
/// Bytes per USB transfer of the fast read (progress granularity).
const STREAM_BLOCK: usize = 8192;
/// Save bytes written by one packet: the firmware always writes exactly this many.
const SAVE_CHUNK: usize = 32;

const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// A chip erase takes about a minute on the biggest chips.
const ERASE_TIMEOUT: Duration = Duration::from_secs(240);
const DRAIN_TIMEOUT: Duration = Duration::from_millis(30);

/// The bulk pipe to the board: USB in real life, a simulation of the firmware in the tests.
pub trait UsbLink: Send {
    fn send(&mut self, packet: &Packet) -> Result<()>;
    /// The next answer, `None` when nothing came within `timeout`.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Packet>>;
    /// Fills `out` (a multiple of 64 bytes) from a stream of packets.
    fn recv_bulk(&mut self, out: &mut [u8], timeout: Duration) -> Result<()> {
        for chunk in out.chunks_mut(64) {
            let p = self.recv(timeout)?.ok_or(Error::NoAnswer)?;
            chunk.copy_from_slice(&p[..chunk.len()]);
        }
        Ok(())
    }
}

/// The flash chips the reference's `flashlist.csv` knows, with the firmware's algorithm numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    /// Manufacturer byte then device byte, as [`MdDumper::flash_id`] returns them.
    pub id: u16,
    pub mib: usize,
    pub erase_algo: u8,
    pub write_algo: u8,
    pub name: &'static str,
}

const fn chip(id: u16, mib: usize, erase_algo: u8, write_algo: u8, name: &'static str) -> Chip {
    Chip { id, mib, erase_algo, write_algo, name }
}

pub const CHIPS: &[Chip] = &[
    chip(0xBFB7, 1, 1, 1, "SST39SF040"),
    chip(0xBF53, 4, 2, 1, "SST36VF3204"),
    chip(0xBF5A, 4, 2, 1, "SST39VF3202"),
    chip(0xBF5B, 4, 2, 1, "SST39VF3201"),
    chip(0xBF6B, 8, 2, 1, "SST38VF6401"),
    chip(0x2056, 4, 2, 2, "M29W320ET"),
    chip(0x2057, 4, 2, 2, "M29W320EB"),
    chip(0x20ED, 8, 2, 2, "M29W640D"),
    chip(0xC2CB, 8, 2, 3, "MX29LV640EB"),
    chip(0xC2C9, 8, 2, 3, "MX29LV640"),
    chip(0xC2A7, 4, 2, 3, "MX29LV320"),
    chip(0xC2A8, 4, 2, 3, "MX29LV320"),
    chip(0xC2F9, 4, 2, 5, "MX29L3211"),
    chip(0xC2FC, 8, 2, 2, "MX26L6420"),
    chip(0x017E, 8, 3, 4, "S29GL064N90"),
    chip(0x98C2, 2, 2, 2, "TC58FVT160F"),
    chip(0xB0E3, 4, 2, 2, "LH28F320BJE"),
];

impl Chip {
    pub fn lookup(id: u16) -> Option<Chip> {
        CHIPS.iter().copied().find(|c| c.id == id)
    }

    /// The largest image that can be written: the chip, or what is reachable without a mapper.
    pub fn flat_bytes(&self) -> usize {
        (self.mib << 20).min(FLAT_BYTES)
    }
}

/// The MD Dumpers of the USB bus (their sysfs names, such as `1-1.2`).
pub fn find_ports() -> Vec<String> {
    find_ports_in(Path::new("/sys/bus/usb/devices"))
}

/// Other STM32 boards share the USB ids, mostly as serial ports: only the vendor class, or a product string that says
/// "MD Dumper", is taken.
pub fn find_ports_in(sys_usb: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(sys_usb) else { return Vec::new() };
    let mut out: Vec<String> = rd
        .flatten()
        .filter(|e| {
            let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default().trim().to_string();
            let hex = |f: &str| u16::from_str_radix(&read(f), 16).ok();
            hex("idVendor") == Some(USB_VID)
                && hex("idProduct") == Some(USB_PID)
                && (read("bDeviceClass") == "ff" || read("product").contains("MD Dumper"))
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn other(msg: impl Into<String>) -> Error {
    Error::Io(std::io::Error::other(msg.into()))
}

/// The real USB pipe, through usbfs (no libusb, so the binary stays static).
pub struct UsbFs {
    out: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::Out>,
    input: nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::In>,
}

impl UsbFs {
    /// Opens the first MD Dumper. Needs the udev rule shipped with the package (`60-zerocart-mddumper.rules`).
    pub fn open() -> Result<Self> {
        use nusb::MaybeFuture;
        let info = nusb::list_devices()
            .wait()
            .map_err(|e| other(format!("USB: {e}")))?
            .find(|d| {
                d.vendor_id() == USB_VID
                    && d.product_id() == USB_PID
                    && (d.class() == 0xFF || d.product_string().is_some_and(|p| p.contains("MD Dumper")))
            })
            .ok_or(Error::NoAnswer)?;
        let device = info.open().wait().map_err(|e| other(format!("USB open (udev rule installed? replug the board): {e}")))?;
        let config = device.active_configuration().map_err(|e| other(format!("USB: {e}")))?;
        let number = config
            .interface_alt_settings()
            .find(|i| {
                let has = |a: u8| i.endpoints().any(|e| e.address() == a);
                has(EP_OUT) && has(EP_IN)
            })
            .map(|i| i.interface_number())
            .ok_or(Error::NotSupported("no bulk endpoints 0x01/0x82"))?;
        let interface = device.detach_and_claim_interface(number).wait().map_err(|e| other(format!("USB claim: {e}")))?;
        let out = interface.endpoint::<nusb::transfer::Bulk, nusb::transfer::Out>(EP_OUT).map_err(|e| other(format!("USB: {e}")))?;
        let input = interface.endpoint::<nusb::transfer::Bulk, nusb::transfer::In>(EP_IN).map_err(|e| other(format!("USB: {e}")))?;
        Ok(Self { out, input })
    }
}

impl UsbLink for UsbFs {
    fn send(&mut self, packet: &Packet) -> Result<()> {
        // Long: the firmware holds the next packet off while it programs the previous one.
        let done = self.out.transfer_blocking(packet.to_vec().into(), Duration::from_secs(10));
        done.status.map_err(|e| other(format!("USB write: {e}")))
    }

    fn recv(&mut self, timeout: Duration) -> Result<Option<Packet>> {
        use nusb::transfer::TransferError;
        let done = self.input.transfer_blocking(nusb::transfer::Buffer::new(64), timeout);
        if done.actual_len > 0 {
            let mut p = [0u8; 64];
            let n = done.actual_len.min(64);
            p[..n].copy_from_slice(&done.buffer[..n]);
            return Ok(Some(p));
        }
        match done.status {
            Ok(()) | Err(TransferError::Cancelled) => Ok(None),
            Err(e) => Err(other(format!("USB read: {e}"))),
        }
    }

    /// One large transfer: the host takes the packets as fast as the board sends them.
    fn recv_bulk(&mut self, out: &mut [u8], timeout: Duration) -> Result<()> {
        let done = self.input.transfer_blocking(nusb::transfer::Buffer::new(out.len()), timeout);
        if done.actual_len != out.len() {
            return Err(other(format!("USB read: {} of {} bytes", done.actual_len, out.len())));
        }
        out.copy_from_slice(&done.buffer[..out.len()]);
        Ok(())
    }
}

/// `command` with a word address in bytes 1..4.
fn packet(command: u8, byte_addr: u32) -> Packet {
    let mut p = [0u8; 64];
    p[0] = command;
    p[1..4].copy_from_slice(&(byte_addr / 2).to_le_bytes()[..3]);
    p
}

pub struct MdDumper<L: UsbLink> {
    link: L,
    /// Firmware version `(major, minor)` from the wake-up answer.
    pub version: (u8, u8),
}

impl<L: UsbLink> MdDumper<L> {
    /// Wakes the board up and checks that it is an MD Dumper in 16-bit (Mega Drive) mode.
    pub fn connect(link: L) -> Result<Self> {
        let mut d = Self { link, version: (0, 0) };
        d.drain()?;
        let reply = d.ask(&packet(WAKEUP, 0))?;
        if !reply.starts_with(b"READY") {
            return Err(Error::NotSupported("not an MD Dumper (unexpected wake-up answer)"));
        }
        if reply[25] == 1 {
            return Err(Error::NotSupported("the MD Dumper is in 8-bit (Master System) mode"));
        }
        d.version = (reply[20], reply[21]);
        Ok(d)
    }

    fn drain(&mut self) -> Result<()> {
        for _ in 0..64 {
            if self.link.recv(DRAIN_TIMEOUT)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    fn reply(&mut self, timeout: Duration) -> Result<Packet> {
        self.link.recv(timeout)?.ok_or(Error::NoAnswer)
    }

    fn ask(&mut self, p: &Packet) -> Result<Packet> {
        self.link.send(p)?;
        self.reply(REPLY_TIMEOUT)
    }

    /// Sends `p` and waits for the answer whose byte `at` is `flag`, skipping stale ones.
    fn ask_flag(&mut self, p: &Packet, at: usize, flag: u8, timeout: Duration) -> Result<()> {
        self.link.send(p)?;
        for _ in 0..8 {
            if self.reply(timeout)?[at] == flag {
                return Ok(());
            }
        }
        Err(other("the MD Dumper did not acknowledge"))
    }

    fn write_register(&mut self, register: u32, value: u8) -> Result<()> {
        let mut p = packet(WRITE_REGISTER, register);
        p[5] = value;
        self.link.send(&p)
    }

    /// Reads `len` bytes of the bus from an even address: big-endian words.
    pub fn read(&mut self, byte_addr: u32, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len + 64);
        while out.len() < len {
            let reply = self.ask(&packet(READ_MD, byte_addr + out.len() as u32))?;
            out.extend_from_slice(&reply);
        }
        out.truncate(len);
        Ok(out)
    }

    /// The fast read: the board sends the bus from `byte_addr` without end, until another command. `take` gets `len`
    /// bytes in blocks; the stream is stopped whatever happens.
    fn stream(&mut self, byte_addr: u32, len: usize, take: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        self.drain()?; // a packet left in the endpoint would make the first one of the stream get lost
        let mut start = packet(READ_MD, byte_addr);
        start[4] = 1;
        self.link.send(&start)?;
        let mut buf = vec![0u8; STREAM_BLOCK];
        let mut done = 0;
        let mut result = Ok(());
        while done < len && result.is_ok() {
            let n = STREAM_BLOCK.min(len - done);
            result = self.link.recv_bulk(&mut buf[..n.next_multiple_of(64)], REPLY_TIMEOUT).and_then(|()| take(&buf[..n]));
            done += n;
        }
        // any command but the fast read stops it; its own answer is lost or thrown away
        let stopped = self.link.send(&packet(READ_MD, 0)).and_then(|()| self.drain());
        result.and(stopped)
    }

    /// Makes the chip leave the identification mode, where reads give ids instead of the ROM: `INFOS_ID` does not.
    /// The firmware has no reset command, but its write algorithm 2 sends one before the data, here none.
    fn reset_chip(&mut self) -> Result<()> {
        let mut algo = packet(SEND_FLASH_ALGO, 0);
        algo[4] = 2;
        self.ask_flag(&algo, 6, 0xDD, REPLY_TIMEOUT)?;
        self.ask(&packet(WRITE_MD_FLASH, 0))?;
        Ok(())
    }

    /// The flash chip's manufacturer and device bytes.
    pub fn flash_id(&mut self) -> Result<u16> {
        self.drain()?;
        self.read(0, 64)?;
        let reply = self.ask(&packet(INFOS_ID, 0))?;
        self.reset_chip()?;
        Ok(u16::from_be_bytes([reply[1], reply[3]]))
    }

    /// DESTRUCTIVE. Erases the whole chip, checks that the start and the end of the image's area
    /// read blank, then programs the image. The caller reads it back.
    pub fn flash(&mut self, chip: Chip, image: &[u8], progress: &mut dyn FnMut(FlashStep)) -> Result<()> {
        if image.is_empty() || !image.len().is_multiple_of(2) || image.len() > chip.flat_bytes() {
            return Err(Error::NotSupported("the image does not fit the chip"));
        }
        progress(FlashStep::Erasing);
        self.drain()?;
        let mut erase = packet(ERASE_MD_FLASH, 0);
        erase[1] = chip.erase_algo;
        self.ask_flag(&erase, 0, 0xFF, ERASE_TIMEOUT)?;
        let last = (image.len() - 1) as u32 & !63;
        for at in [0, last] {
            if self.read(at, 64)?.iter().any(|&b| b != 0xFF) {
                return Err(other("the chip is not blank after the erase"));
            }
        }

        if chip.write_algo == PAGE_ALGO {
            return self.program_pages(image, progress);
        }
        let mut algo = packet(SEND_FLASH_ALGO, 0);
        algo[4] = chip.write_algo;
        self.drain()?;
        self.ask_flag(&algo, 6, 0xDD, REPLY_TIMEOUT)?;
        for (i, data) in image.chunks(PROGRAM_CHUNK).enumerate() {
            let at = i * PROGRAM_CHUNK;
            let mut p = packet(WRITE_MD_FLASH, at as u32);
            p[4] = data.len() as u8;
            p[5..5 + data.len()].copy_from_slice(data);
            self.link.send(&p)?;
            let done = at + data.len();
            if i % 256 == 255 || done == image.len() {
                progress(FlashStep::Writing(done));
            }
        }
        self.drain()
    }

    /// Write algorithm 5: one page at a time through the board's buffer. A page of 0xFF is what the erase left.
    fn program_pages(&mut self, image: &[u8], progress: &mut dyn FnMut(FlashStep)) -> Result<()> {
        self.drain()?;
        for (i, data) in image.chunks(PAGE).enumerate() {
            if data.iter().any(|&b| b != 0xFF) {
                let mut page = [0xFF; PAGE];
                page[..data.len()].copy_from_slice(data);
                self.program_page(i * PAGE, &page)?;
            }
            let done = i * PAGE + data.len();
            if i % 64 == 63 || done == image.len() {
                progress(FlashStep::Writing(done));
            }
        }
        Ok(())
    }

    fn program_page(&mut self, at: usize, page: &[u8; PAGE]) -> Result<()> {
        self.ask_flag(&packet(CREATE_PAGE_BUFFER, 0), 6, 0xAA, REPLY_TIMEOUT)?;
        for (n, part) in page.chunks(32).enumerate() {
            let mut p = packet(WRITE_PAGE_BUFFER, 0);
            p[6] = n as u8;
            p[32..].copy_from_slice(part);
            self.ask_flag(&p, 6, 0xBB, REPLY_TIMEOUT)?;
        }
        self.ask_flag(&packet(FLASH_PAGE_BUFFER, at as u32), 6, 0xCC, REPLY_TIMEOUT)?;
        // The board waits a fixed time and then sends one reset, which a chip still programming ignores: it would
        // swallow the next page. Its last bytes are read back until they are there, with a reset after each miss.
        let last = at + PAGE - 64;
        let started = Instant::now();
        while self.read(last as u32, 64)? != page[PAGE - 64..] {
            if started.elapsed() > PAGE_TIMEOUT {
                return Err(other("a page of the chip did not program"));
            }
            self.reset_chip()?;
        }
        Ok(())
    }

    /// `len` save bytes: one per word of the save window.
    fn read_save_data(&mut self, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len + 64);
        while out.len() < len {
            // one answer is 64 data bytes, so 64 words
            let reply = self.ask(&packet(READ_MD_SAVE, SAVE_WINDOW + 2 * out.len() as u32))?;
            out.extend_from_slice(&reply);
        }
        out.truncate(len);
        Ok(out)
    }

    /// Writes save bytes from the start of the window, 32 at a time (`data.len()` is a multiple of 32).
    fn write_save_data(&mut self, data: &[u8]) -> Result<()> {
        for (i, chunk) in data.chunks(SAVE_CHUNK).enumerate() {
            let mut p = packet(WRITE_MD_SAVE, SAVE_WINDOW + 2 * (i * SAVE_CHUNK) as u32);
            p[7] = 0xCC;
            p[32..32 + chunk.len()].copy_from_slice(chunk);
            self.ask_flag(&p, 6, 0xAA, REPLY_TIMEOUT)?;
        }
        Ok(())
    }

    /// Runs `f` with the save RAM mapped in, and maps the ROM back whatever happens.
    fn with_save<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R>) -> Result<R> {
        self.drain()?;
        self.write_register(SRAM_REGISTER, 1)?;
        let result = f(self);
        let _ = self.write_register(SRAM_REGISTER, 0);
        result
    }
}

/// Where [`MdDumper::flash`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashStep {
    Erasing,
    /// Bytes sent to the chip so far.
    Writing(usize),
}

impl<L: UsbLink> MdProgrammer for MdDumper<L> {
    fn read_header(&mut self) -> Result<Option<MdHeader>> {
        self.drain()?;
        Ok(megadrive::parse_header(&self.read(0, megadrive::HEADER_LEN)?))
    }

    /// Above 4 MiB the SSF2 mapper's 512 KiB banks are read through the window at 0x200000.
    fn dump_rom(&mut self, size: usize, out: &mut dyn std::io::Write, progress: &mut dyn FnMut(usize) -> bool) -> Result<MdDump> {
        if size == 0 || !size.is_multiple_of(2) || size > megadrive::MAX_CART_BYTES {
            return Err(other("invalid ROM size"));
        }
        let (mut crc, mut sum) = (crc32fast::Hasher::new(), Checksum16::default());
        let mut pos = 0;
        let result = (|| -> Result<()> {
            while pos < size {
                // one stream for the flat 4 MiB, then one per bank
                let (at, len) = if pos < FLAT_BYTES {
                    (pos, size.min(FLAT_BYTES) - pos)
                } else {
                    self.write_register(BANK4_REGISTER, (pos / BANK_SIZE) as u8)?;
                    (SAVE_WINDOW as usize, BANK_SIZE.min(size - pos))
                };
                self.stream(at as u32, len, &mut |block| {
                    crc.update(block);
                    sum.update(block);
                    out.write_all(block)?;
                    pos += block.len();
                    if progress(pos) { Ok(()) } else { Err(Error::Cancelled) }
                })?;
            }
            Ok(())
        })();
        if size > FLAT_BYTES {
            let _ = self.write_register(BANK4_REGISTER, (SAVE_WINDOW as usize / BANK_SIZE) as u8);
        }
        result?;
        Ok(MdDump { crc32: crc.finalize(), checksum16: sum.finalize() })
    }

    fn read_save_stream(&mut self, save_bytes: usize) -> Result<Vec<u8>> {
        if save_bytes == 0 {
            return Err(other("no save RAM"));
        }
        let data = self.with_save(|d| d.read_save_data(save_bytes))?;
        Ok(data.iter().flat_map(|&b| [0xFF, b]).collect())
    }

    fn write_save_stream(&mut self, stream: &[u8]) -> Result<()> {
        if stream.is_empty() || !stream.len().is_multiple_of(2) {
            return Err(other("a save stream is made of 16-bit words"));
        }
        let data = megadrive::stream_to_data(stream);
        self.with_save(|d| {
            let mut full = data.clone();
            if !full.len().is_multiple_of(SAVE_CHUNK) {
                // the last packet is padded with what the RAM already holds
                let current = d.read_save_data(full.len().next_multiple_of(SAVE_CHUNK))?;
                full.extend_from_slice(&current[data.len()..]);
            }
            d.write_save_data(&full)?;
            if d.read_save_data(data.len())? != data {
                return Err(other("the save RAM did not keep what was written"));
            }
            Ok(())
        })
    }

    /// Inverts the first 32 bytes, reads them back, puts them back.
    fn ram_present(&mut self) -> Result<bool> {
        self.with_save(|d| {
            let first = d.read_save_data(SAVE_CHUNK)?;
            let flipped: Vec<u8> = first.iter().map(|b| !b).collect();
            let seen = d.write_save_data(&flipped).and_then(|()| d.read_save_data(SAVE_CHUNK));
            d.write_save_data(&first)?;
            Ok(seen? == flipped)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// The firmware as its GPL sources and disassembly behave: one answer per command except register writes, and
    /// answers to programming packets that the host does not read (only one can wait in the endpoint).
    struct Sim {
        rom: Vec<u8>,
        sram: Option<Vec<u8>>,
        id: [u8; 2],
        regs: std::collections::HashMap<u32, u8>,
        algo: u8,
        pending: VecDeque<Packet>,
        /// `INFOS_ID` leaves the chip answering with its ids until a reset command.
        autoselect: bool,
        /// The page buffer of write algorithm 5, and how many reads of the array still find the chip busy.
        buffer: [u8; PAGE],
        busy: u32,
        /// After a page program the chip answers with its status until a reset command that reaches it idle.
        status: bool,
        /// Byte address of the next packet of a fast read, which goes on until another command.
        stream: Option<usize>,
    }

    impl Sim {
        fn new(rom: Vec<u8>) -> Self {
            Sim { rom, sram: Some(vec![0x5A; 8192]), id: [0x01, 0x7E], regs: Default::default(), algo: 0, pending: VecDeque::new(), autoselect: false, buffer: [0; PAGE], busy: 0, status: false, stream: None }
        }

        fn rom_byte(&self, at: usize) -> u8 {
            if self.status {
                return if at % 2 == 1 { 0x80 } else { 0 };
            }
            if self.autoselect {
                return self.id[at % 2];
            }
            let bank4 = *self.regs.get(&(BANK4_REGISTER / 2)).unwrap_or(&4) as usize;
            let at = if (0x200000..0x280000).contains(&at) { bank4 * BANK_SIZE + (at - 0x200000) } else { at };
            self.rom.get(at).copied().unwrap_or(0xFF)
        }

        fn stream_packet(&mut self, at: usize) -> Packet {
            let mut r = [0u8; 64];
            r.iter_mut().enumerate().for_each(|(i, b)| *b = self.rom_byte(at + i));
            self.stream = Some(at + 64);
            r
        }

        fn sram_mapped(&self) -> bool {
            self.regs.get(&(SRAM_REGISTER / 2)) == Some(&1)
        }
    }

    impl UsbLink for Sim {
        fn send(&mut self, p: &Packet) -> Result<()> {
            let word = u32::from_le_bytes([p[1], p[2], p[3], 0]) as usize;
            let mut r = [0u8; 64];
            if p[0] == READ_MD && p[4] == 1 {
                // a packet still waiting in the endpoint makes the first one of the stream get lost
                let first = self.stream_packet(word * 2);
                if self.pending.is_empty() {
                    self.pending.push_back(first);
                }
                return Ok(());
            }
            if let Some(at) = self.stream {
                if matches!(p[0], READ_MD) {
                    // the stream stops; one of its packets is waiting, so the answer to this command is lost
                    let stale = self.stream_packet(at);
                    self.stream = None;
                    self.pending.push_back(stale);
                    return Ok(());
                }
                panic!("command {:#x} while streaming", p[0]);
            }
            match p[0] {
                WAKEUP => r[..6].copy_from_slice(b"READY!"),
                READ_MD => r.iter_mut().enumerate().for_each(|(i, b)| *b = self.rom_byte(word * 2 + i)),
                READ_MD_SAVE => {
                    assert!(self.sram_mapped());
                    for (i, b) in r.iter_mut().enumerate() {
                        let n = word - 0x100000 + i;
                        *b = self.sram.as_ref().map_or(0xFF, |s| s[n % s.len()]);
                    }
                }
                WRITE_MD_SAVE => {
                    assert!(self.sram_mapped() && p[7] == 0xCC);
                    if let Some(s) = self.sram.as_mut() {
                        let n = s.len();
                        for i in 0..32 {
                            s[(word - 0x100000 + i) % n] = p[32 + i];
                        }
                    }
                    r[6] = 0xAA;
                }
                ERASE_MD_FLASH => {
                    assert!(matches!(p[1], 2 | 3));
                    self.rom.fill(0xFF);
                    self.autoselect = false;
                    r[0] = 0xFF;
                }
                INFOS_ID => {
                    (r[1], r[3]) = (self.id[0], self.id[1]);
                    self.autoselect = true;
                }
                WRITE_REGISTER => {
                    self.regs.insert(word as u32, p[5]);
                    return Ok(());
                }
                CREATE_PAGE_BUFFER => {
                    self.buffer = [0xFF; PAGE];
                    r[6] = 0xAA;
                }
                WRITE_PAGE_BUFFER => {
                    let at = 32 * p[6] as usize;
                    self.buffer[at..at + 32].copy_from_slice(&p[32..]);
                    r[6] = 0xBB;
                }
                FLASH_PAGE_BUFFER => {
                    // a chip that was not reset takes no command: the page is lost
                    if !self.status {
                        self.rom[word * 2..word * 2 + PAGE].copy_from_slice(&self.buffer);
                        (self.status, self.busy) = (true, 1);
                    }
                    r[6] = 0xCC;
                }
                SEND_FLASH_ALGO => {
                    self.algo = p[4];
                    r[6] = 0xDD;
                }
                WRITE_MD_FLASH => {
                    if self.algo == 2 {
                        // algorithm 2 sends the chip a reset command before anything else
                        assert_eq!(p[4], 0);
                        self.autoselect = false;
                        if self.busy == 0 {
                            self.status = false;
                        } else {
                            self.busy -= 1;
                        }
                    } else {
                        assert_eq!(self.algo, 4);
                    }
                    let n = p[4] as usize;
                    self.rom[word * 2..word * 2 + n].copy_from_slice(&p[5..5 + n]);
                    if !self.pending.is_empty() {
                        return Ok(());
                    }
                }
                c => panic!("unknown command {c:#x}"),
            }
            self.pending.push_back(r);
            Ok(())
        }

        fn recv(&mut self, _: Duration) -> Result<Option<Packet>> {
            let next = self.pending.pop_front();
            if next.is_none() {
                if let Some(at) = self.stream {
                    return Ok(Some(self.stream_packet(at)));
                }
            }
            Ok(next)
        }
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    fn dumper(sim: Sim) -> MdDumper<Sim> {
        MdDumper::connect(sim).unwrap()
    }

    /// A board that answers anything at all after a good wake-up: errors, never a panic (the fuzz target `md_packet`
    /// does the same, longer).
    #[test]
    fn made_up_answers_give_errors_without_a_panic() {
        struct Noise(u64, usize);
        impl UsbLink for Noise {
            fn send(&mut self, _: &Packet) -> Result<()> {
                Ok(())
            }
            fn recv(&mut self, timeout: Duration) -> Result<Option<Packet>> {
                if timeout == DRAIN_TIMEOUT || self.1 == 0 {
                    return Ok(None);
                }
                self.1 -= 1;
                let mut p = [0; 64];
                for b in &mut p {
                    self.0 ^= self.0 << 13;
                    self.0 ^= self.0 >> 7;
                    self.0 ^= self.0 << 17;
                    // mostly the flags the driver waits for, so that it goes further than the first answer
                    *b = [0, 0xFF, 0xAA, 0xBB, 0xCC, 0xDD, self.0 as u8, (self.0 >> 8) as u8][(self.0 >> 61) as usize];
                }
                Ok(Some(p))
            }
        }
        for seed in 1..300u64 {
            let mut d = MdDumper { link: Noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15), 64), version: (0, 0) };
            let _ = d.read_header();
            let _ = d.flash_id();
            let _ = d.dump_rom(0x400, &mut std::io::sink(), &mut |_| true);
            let _ = d.read_save_stream(64);
            let _ = d.ram_present();
            let _ = d.flash(CHIPS[0], &[0u8; 512], &mut |_| {});
        }
    }

    #[test]
    fn a_dump_is_the_rom_byte_for_byte() {
        let rom = pattern(0x10000 + 100);
        let mut d = dumper(Sim::new(rom.clone()));
        let mut out = Vec::new();
        let sums = d.dump_rom(rom.len(), &mut out, &mut |_| true).unwrap();
        assert_eq!(out, rom);
        assert_eq!(sums.crc32, crate::db::crc32(&rom));
        assert_eq!(sums.checksum16, megadrive::checksum16(&rom));
    }

    #[test]
    fn reading_the_chip_id_leaves_the_rom_readable() {
        let rom = pattern(0x1000);
        let mut d = dumper(Sim::new(rom.clone()));
        assert_eq!(d.flash_id().unwrap(), 0x017E);
        assert_eq!(d.read(0, 64).unwrap(), rom[..64]);
        let mut out = Vec::new();
        d.dump_rom(rom.len(), &mut out, &mut |_| true).unwrap();
        assert_eq!(out, rom);
    }

    #[test]
    fn a_cancelled_dump_stops_the_stream() {
        let rom = pattern(0x10000);
        let mut d = dumper(Sim::new(rom.clone()));
        assert!(matches!(d.dump_rom(rom.len(), &mut Vec::new(), &mut |_| false), Err(Error::Cancelled)));
        assert!(d.link.stream.is_none());
        assert_eq!(d.read(64, 64).unwrap(), rom[64..128]);
    }

    #[test]
    fn a_rom_above_4_mib_goes_through_the_mapper_and_maps_it_back() {
        let rom = pattern(5 << 20);
        let mut d = dumper(Sim::new(rom.clone()));
        let mut out = Vec::new();
        d.dump_rom(rom.len(), &mut out, &mut |_| true).unwrap();
        assert!(out == rom);
        assert_eq!(d.link.regs[&(BANK4_REGISTER / 2)], 4);
    }

    #[test]
    fn flashing_erases_the_chip_and_writes_the_image() {
        let mut d = dumper(Sim::new(vec![0x11; 0x20000]));
        let chip = Chip::lookup(d.flash_id().unwrap()).unwrap();
        assert_eq!(chip.name, "S29GL064N90");
        let image = pattern(0x8000 + 2);
        let mut last = 0;
        d.flash(chip, &image, &mut |s| {
            if let FlashStep::Writing(n) = s {
                last = n;
            }
        })
        .unwrap();
        assert_eq!(last, image.len());
        assert!(d.link.rom[..image.len()] == image[..] && d.link.rom[image.len()..].iter().all(|&b| b == 0xFF));
        // the stale programming answer does not disturb the next read
        assert_eq!(d.read(0, 64).unwrap(), image[..64]);
    }

    #[test]
    fn an_image_beyond_4_mib_touches_nothing() {
        let mut d = dumper(Sim::new(vec![0x11; 0x1000]));
        let big = Chip::lookup(0x017E).unwrap();
        assert!(d.flash(big, &vec![0; FLAT_BYTES + 2], &mut |_| {}).is_err());
        assert!(d.link.rom.iter().all(|&b| b == 0x11));
    }

    #[test]
    fn a_chip_of_write_algorithm_5_is_programmed_page_by_page() {
        let mut sim = Sim::new(vec![0x11; 0x1000]);
        sim.id = [0xC2, 0xF9];
        let mut d = dumper(sim);
        let chip = Chip::lookup(d.flash_id().unwrap()).unwrap();
        assert_eq!(chip.name, "MX29L3211");
        let mut image = pattern(3 * PAGE + 10);
        image[PAGE..2 * PAGE].fill(0xFF);
        let mut last = 0;
        d.flash(chip, &image, &mut |s| {
            if let FlashStep::Writing(n) = s {
                last = n;
            }
        })
        .unwrap();
        assert_eq!(last, image.len());
        assert!(d.link.rom[..image.len()] == image[..] && d.link.rom[image.len()..].iter().all(|&b| b == 0xFF));
        assert_eq!(d.read(0, 64).unwrap(), image[..64]);
    }

    #[test]
    fn a_save_is_written_read_back_and_the_rom_mapped_back() {
        let mut d = dumper(Sim::new(pattern(0x1000)));
        assert!(d.ram_present().unwrap());
        assert!(d.link.sram.as_ref().unwrap().iter().all(|&b| b == 0x5A), "the test put the content back");
        let data = pattern(100); // not a multiple of the 32-byte packet
        let stream = megadrive::save_file_to_stream(&data, 100).unwrap();
        d.write_save_stream(&stream).unwrap();
        assert_eq!(megadrive::stream_to_data(&d.read_save_stream(100).unwrap()), data);
        assert!(d.link.sram.as_ref().unwrap()[100..].iter().all(|&b| b == 0x5A));
        assert!(!d.link.sram_mapped());
        d.link.sram = None;
        assert!(!d.ram_present().unwrap());
    }

    #[test]
    fn only_the_dumper_is_picked_among_the_stm32_boards() {
        let root = std::env::temp_dir().join(format!("mddumper-sysfs-{}", std::process::id()));
        for (name, class, product) in [("1-1", "ff", "MD Dumper STM32F1"), ("1-2", "02", "Flipper"), ("1-3", "00", "MD Dumper HP")] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for (f, v) in [("idVendor", "0483"), ("idProduct", "5740"), ("bDeviceClass", class), ("product", product)] {
                std::fs::write(dir.join(f), format!("{v}\n")).unwrap();
            }
        }
        assert_eq!(find_ports_in(&root), ["1-1", "1-3"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
