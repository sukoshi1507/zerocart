// SPDX-License-Identifier: GPL-3.0-or-later
//! Game Boy, Game Boy Color and Game Boy Advance: what a reader of these cartridges can do, and the commands.
use super::{file_name, read_back, sanitize, size_label, unverified_stem, Cmd, Event, ReadBack, Session, Worker};
use crate::msg;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use zerocart_core::chis::{self, Chis};
use zerocart_core::db::{agb_save_name, Crc32, Database, Entry};
use zerocart_core::files::{create_unique, write_unique};
use zerocart_core::header::{parse_agb, parse_dmg};
use zerocart_core::mapper::DmgMapper;
use zerocart_core::savetype::{resolve_agb, SaveSource, UserSave};
use zerocart_core::transport::SerialTransport;
use zerocart_core::{find_ports, CartMode, CartReader, GbxCart, ReaderKind};
use zerocart_flashchips::agb::AgbReport;
use zerocart_flashchips::program::FlashReport;
use zerocart_flashchips::{FlashBus, FlashError, Profile};
use zerocart_ui::{CartView, Lang, ReaderView};

/// `done`, `total`, message: how the flash code reports where it is.
pub type FlashProgress<'a> = &'a mut dyn FnMut(usize, usize, &str);

/// A Game Boy / Advance cartridge reader as the worker uses it: the common [`CartReader`], and flashing, which is
/// different on each one. The tests plug in a simulated reader here.
pub trait GbDevice {
    fn r(&mut self) -> &mut dyn CartReader;
    fn bus(&mut self) -> &mut dyn FlashBus;
    /// The cartridge bus as the flash profiles of GBA cartridges see it (the Chisflash needs its own ROM-bus commands).
    fn agb_bus(&mut self) -> Box<dyn FlashBus + '_>;
    /// Raw bytes of the flash chip of a GBA cartridge, for its backup.
    fn read_chip(&mut self, at: u32, len: usize) -> zerocart_core::Result<Vec<u8>>;
    fn flash_gb(&mut self, p: &Profile, sectors: &[(u64, u32)], rom: &[u8], progress: FlashProgress) -> Result<FlashReport, FlashError>;
    fn flash_agb(&mut self, p: &Profile, rom: &[u8], progress: FlashProgress) -> Result<AgbReport, FlashError>;
    /// Whether the reader chooses the cartridge voltage itself.
    fn sets_voltage(&self) -> bool;
}

/// A connected reader.
pub type Dev = Box<dyn GbDevice>;

impl GbDevice for GbxCart<SerialTransport> {
    fn r(&mut self) -> &mut dyn CartReader {
        self
    }
    fn bus(&mut self) -> &mut dyn FlashBus {
        self
    }
    fn agb_bus(&mut self) -> Box<dyn FlashBus + '_> {
        Box::new(self)
    }
    fn read_chip(&mut self, at: u32, len: usize) -> zerocart_core::Result<Vec<u8>> {
        self.read_rom(at, len)
    }
    fn flash_gb(&mut self, p: &Profile, sectors: &[(u64, u32)], rom: &[u8], progress: FlashProgress) -> Result<FlashReport, FlashError> {
        zerocart_flashchips::program::flash_rom(self, p, sectors, rom, progress, &|| false)
    }
    fn flash_agb(&mut self, p: &Profile, rom: &[u8], progress: FlashProgress) -> Result<AgbReport, FlashError> {
        zerocart_flashchips::agb::flash_rom(self, p, rom, progress)
    }
    fn sets_voltage(&self) -> bool {
        true
    }
}

impl GbDevice for Chis<SerialTransport> {
    fn r(&mut self) -> &mut dyn CartReader {
        self
    }
    fn bus(&mut self) -> &mut dyn FlashBus {
        self
    }
    fn agb_bus(&mut self) -> Box<dyn FlashBus + '_> {
        Box::new(zerocart_flashchips::chis_agb::AgbBus(self))
    }
    fn read_chip(&mut self, at: u32, len: usize) -> zerocart_core::Result<Vec<u8>> {
        self.read_rom(at, len.min(chis::CHUNK))
    }
    fn flash_gb(&mut self, p: &Profile, sectors: &[(u64, u32)], rom: &[u8], progress: FlashProgress) -> Result<FlashReport, FlashError> {
        zerocart_flashchips::chis_gb::flash_rom(self, p, sectors, rom, progress, &|| false)
    }
    fn flash_agb(&mut self, p: &Profile, rom: &[u8], progress: FlashProgress) -> Result<AgbReport, FlashError> {
        zerocart_flashchips::chis_agb::flash_rom(self, p, rom, progress)
    }
    fn sets_voltage(&self) -> bool {
        false
    }
}

/// Opens the reader of this kind on the USB bus.
pub fn open_usb(kind: ReaderKind, l: Lang) -> Result<Dev, String> {
    match kind {
        ReaderKind::GbxCart => {
            let port = find_ports().into_iter().next().ok_or_else(|| msg::not_found(l, "GBFlash / GBxCart RW"))?;
            let t = SerialTransport::open(&port, 1_000_000).map_err(|e| e.to_string())?;
            let d = GbxCart::connect(t, Duration::from_millis(200)).map_err(|e| msg::no_answer(l, &e.to_string()))?;
            Ok(Box::new(d))
        }
        ReaderKind::Chisflash => {
            let port = chis::find_ports().into_iter().next().ok_or_else(|| msg::not_found(l, "Chisflash"))?;
            let t = SerialTransport::open(&port, chis::BAUD).map_err(|e| e.to_string())?;
            let mut c = Chis::new(t).map_err(|e| msg::no_answer(l, &e.to_string()))?;
            let _ = c.probe_boost(); // the Boost firmware says so; the original one stays silent
            Ok(Box::new(c))
        }
        other => Err(msg::soon(l, other.label())),
    }
}

/// The cartridge taken as blank: no header to read, so the system comes from the mode, a Game Boy cartridge is taken as
/// an MBC5 one (the only mapper that can be flashed) and its title from the ROM about to be written.
fn blank_cart(dmg: bool, rom: Option<&Path>) -> Cart {
    if dmg {
        let title = rom.and_then(|p| std::fs::read(p).ok()).and_then(|r| parse_dmg(&r).map(|h| h.title)).unwrap_or_default();
        Cart { mode: CartMode::Dmg, entry: None, rom_size: 0, title, dmg: Some((Some(DmgMapper::Mbc5), 0)), ram_size: 0 }
    } else {
        Cart { mode: CartMode::Agb, entry: None, rom_size: 0, title: String::new(), dmg: None, ram_size: 0 }
    }
}

/// What the worker knows about the inserted cartridge.
struct Cart {
    mode: CartMode,
    entry: Option<Entry>,
    rom_size: usize,
    title: String,
    /// Game Boy only: how to select ROM banks and the header's global checksum.
    dmg: Option<(Option<DmgMapper>, u16)>,
    /// Game Boy cartridge RAM size from the header.
    ram_size: usize,
}

/// The commands of the Game Boy and Advance readers, and what is known about the reader and the cartridge.
pub struct GbSession {
    pub kind: Option<ReaderKind>,
    pub dev: Option<Dev>,
    cart: Option<Cart>,
    /// The mode of the last look at the cartridge: a blank one has no header to say which system it is.
    dmg_mode: bool,
    user_save: Option<UserSave>,
}

impl GbSession {
    /// `kind`: the reader the user chose; `dev`: it, already open.
    pub fn new(kind: Option<ReaderKind>, dev: Option<Dev>) -> Self {
        Self { kind, dev, cart: None, dmg_mode: true, user_save: None }
    }
}

impl Session for GbSession {
    fn run(&mut self, w: &Worker, cmd: Cmd, tx: &Sender<Event>) {
        let no_cartridge = || msg::no_cartridge(w.lang());
        match cmd {
            Cmd::Analyze => {
                // a blank cartridge has no header: the chip is what is looked at
                let r = match self.dev.as_mut() {
                    Some(d) => match self.cart.as_ref() {
                        Some(c) => w.analyze(d, c),
                        None => w.analyze(d, &blank_cart(self.dmg_mode, None)),
                    },
                    None => Err(no_cartridge()),
                };
                let _ = tx.send(Event::Analysis(r));
            }
            Cmd::FlashRom(path, backup) => {
                // A blank cartridge (or one a failed flash left blank) has no header: flashing only needs the chip to
                // answer, and the flash code looks at it itself. A Game Boy cartridge is taken as an MBC5 one.
                let r = match self.dev.as_mut() {
                    Some(d) => match self.cart.as_ref() {
                        Some(c) => w.flash_rom(d, c, &path, backup, tx),
                        None => w.flash_rom(d, &blank_cart(self.dmg_mode, Some(&path)), &path, backup, tx),
                    },
                    None => Err(no_cartridge()),
                };
                w.after_write(&mut self.dev, self.kind, &mut self.cart, self.dmg_mode, r, tx);
            }
            Cmd::WriteSave(path) => {
                let r = match (self.dev.as_mut(), self.cart.as_ref()) {
                    (Some(d), Some(c)) => w.write_save(d, c, &path, self.user_save, tx),
                    _ => Err(no_cartridge()),
                };
                w.after_write(&mut self.dev, self.kind, &mut self.cart, self.dmg_mode, r, tx);
            }
            Cmd::BatchFlash { path, dmg } => {
                let r = w.batch_run(&mut self.dev, self.kind, &path, dmg, tx);
                let _ = tx.send(r);
            }
            Cmd::SetSaveType(u) => self.user_save = u,
            Cmd::Detect { dmg } => {
                self.dmg_mode = dmg;
                self.user_save = None;
                let r = w.detect(&mut self.dev, self.kind, dmg);
                let _ = tx.send(Event::Detected(r.map(|(rv, c)| {
                    let view = c.as_ref().map(|(v, _)| v.clone());
                    self.cart = c.map(|(_, c)| c);
                    (rv, view)
                })));
            }
            Cmd::ReadRom => {
                let r = match (self.dev.as_mut(), self.cart.as_ref()) {
                    (Some(d), Some(c)) => w.read_rom(d, c, tx),
                    _ => Err(no_cartridge()),
                };
                let _ = tx.send(Event::Finished(r));
            }
            Cmd::ReadSave => {
                let r = match (self.dev.as_mut(), self.cart.as_ref()) {
                    (Some(d), Some(c)) => w.read_save(d, c, self.user_save, tx),
                    _ => Err(no_cartridge()),
                };
                let _ = tx.send(Event::Finished(r));
            }
            // handled by the worker itself
            Cmd::Connect(_) | Cmd::Disconnect | Cmd::Quit => {}
        }
    }

    fn close(&mut self) {
        if let Some(d) = self.dev.as_mut() {
            let _ = d.r().close();
        }
    }
}

impl Worker {
    /// Serial flash mode, one cartridge: look for the flash chip (a blank cartridge has no header, so the chip answering
    /// is the only proof of a cartridge), and only then erase, write and verify. Without an answer nothing is touched
    /// and `BatchSkipped` says why. The cartridge is unpowered afterwards.
    fn batch_run(&self, dev: &mut Option<Dev>, kind: Option<ReaderKind>, path: &Path, dmg: bool, tx: &Sender<Event>) -> Event {
        let l = self.lang();
        let opened = match dev.take() {
            Some(d) => Ok(d),
            None => kind.ok_or_else(|| msg::no_cartridge(l)).and_then(|k| self.opener.gb(k, l)),
        };
        let mut d = match opened {
            Ok(d) => d,
            Err(e) => return Event::BatchSkipped(e),
        };
        let event = match self.batch_check(&mut d, dmg) {
            Ok(true) => Event::BatchResult(self.batch_flash(&mut d, path, dmg, tx)),
            Ok(false) => Event::BatchSkipped(msg::batch_no_chip(l)),
            Err(e) => Event::BatchSkipped(e),
        };
        let _ = d.r().close(); // the cartridge is unpowered: it can be taken out
        event
    }

    fn batch_check(&self, d: &mut Dev, dmg: bool) -> Result<bool, String> {
        use zerocart_flashchips::{detect, load_dir};
        // Same guard as the single-cartridge mode: a reader that sets the voltage looks at 3.3 V first, and never
        // puts 5 V on a Game Boy Advance cartridge.
        if dmg && !d.r().info(CartMode::Dmg).voltage.is_empty() {
            if let Ok(h) = d.r().read_header(CartMode::Agb) {
                if gba_cart_inside(&h) {
                    return Err(msg::batch_gba_inside(self.lang()));
                }
            }
        }
        let mode = if dmg { CartMode::Dmg } else { CartMode::Agb };
        d.r().read_header(mode).map_err(|e| e.to_string())?;
        let (profiles, _) = load_dir(&self.db_dir);
        if profiles.is_empty() {
            return Err(msg::profiles_missing(self.lang(), &self.db_dir.display().to_string()));
        }
        let found = if dmg { detect(d.bus(), &profiles, "DMG")? } else { detect(&mut *d.agb_bus(), &profiles, "AGB")? };
        Ok(found.cfi.is_some())
    }

    /// Serial flash mode: the cartridge is taken as blank (no backup). A Game Boy cartridge is taken as an MBC5 one,
    /// the only mapper that can be flashed, since a blank chip has no header to say so.
    fn batch_flash(&self, d: &mut Dev, path: &Path, dmg: bool, tx: &Sender<Event>) -> Result<String, String> {
        let cart = blank_cart(dmg, Some(path));
        self.flash_rom(d, &cart, path, false, tx)
    }

    /// After a write the cartridge may have changed: identify it again, then report the result.
    fn after_write(&self, dev: &mut Option<Dev>, kind: Option<ReaderKind>, cart: &mut Option<Cart>, dmg: bool, result: Result<String, String>, tx: &Sender<Event>) {
        if let Ok((reader, found)) = self.detect(dev, kind, dmg) {
            let view = found.as_ref().map(|(v, _)| v.clone());
            *cart = found.map(|(_, c)| c);
            let _ = tx.send(Event::Detected(Ok((reader, view))));
        }
        let _ = tx.send(Event::Finished(result));
    }

    /// Identifies the flash chip and reads its CFI table, as a list of short lines for the Tools tab.
    fn analyze(&self, d: &mut Dev, c: &Cart) -> Result<Vec<String>, String> {
        let l = self.lang();
        use zerocart_flashchips::{agb, detect, load_dir};
        let agb_mode = c.mode == CartMode::Agb;
        let (profiles, _) = load_dir(&self.db_dir);
        if profiles.is_empty() {
            return Err(msg::profiles_missing(l, &self.db_dir.display().to_string()));
        }
        let found = if agb_mode { detect(&mut *d.agb_bus(), &profiles, "AGB")? } else { detect(d.bus(), &profiles, "DMG")? };
        let volts = d.sets_voltage();
        let mut lines = vec![msg::mode_line(l, agb_mode, volts)];
        if found.id_lines.is_empty() && found.cfi.is_none() {
            lines.extend(msg::no_flash_answers(l));
            return Ok(lines);
        }
        for line in found.id_lines.iter().take(3) {
            lines.push(msg::chip_answer(l, line));
        }
        match found.matches.as_slice() {
            [] => {
                let probable = if agb_mode {
                    agb::choose_profile(&mut *d.agb_bus(), &profiles, &found.matches, &found.answered).ok()
                } else {
                    None
                };
                match probable {
                    Some(i) => {
                        lines.push(msg::no_exact_profile(l));
                        lines.push(format!("  {}", profiles[i].name));
                    }
                    None => lines.push(msg::no_known_profile(l)),
                }
            }
            m => {
                lines.push(msg::profile_recognised(l, m.len() == 1));
                for &i in m.iter().take(3) {
                    lines.push(format!("  {}", profiles[i].name));
                }
                if m.len() > 3 {
                    lines.push(msg::more_profiles(l, m.len() - 3));
                }
            }
        }
        if let Some(w) = found.we_pin {
            lines.push(msg::write_pin(l, w));
        }
        match &found.cfi {
            None => lines.push(msg::cfi_unreadable(l)),
            Some(cfi) => {
                lines.push(msg::cfi_summary(l, cfi.device_size / (1 << 20), cfi.vdd_min as f64, cfi.vdd_max as f64));
                lines.push(msg::buffer_write(l, cfi.buffer_size.map(|b| b as usize)));
                let runs: Vec<String> = cfi
                    .sector_runs()
                    .iter()
                    .map(|(size, n)| format!("{n} × {} {}", size / 1024, msg::ko(l)))
                    .collect();
                lines.push(msg::sectors_line(l, &runs.join(" + ")));
                if !cfi.swapped.is_empty() {
                    let pins: Vec<String> = cfi.swapped.iter().map(|(a, b)| format!("D{a}↔D{b}")).collect();
                    lines.push(msg::crossed_data_lines(l, &pins.join(", ")));
                }
            }
        }
        Ok(lines)
    }

    /// GBA: erase the whole flash chip and write the ROM (profile chosen from what the chip answers), after a
    /// backup of the whole chip made of two reads that must agree.
    fn flash_rom_agb(&self, d: &mut Dev, path: &Path, backup: bool, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        use zerocart_flashchips::{agb, detect, load_dir, program};
        let rom = std::fs::read(path).map_err(|e| e.to_string())?;
        if !parse_agb(&rom).is_some_and(|h| h.logo_ok && h.header_checksum_ok) {
            return Err(msg::gba_bad_file(l));
        }
        let (profiles, _) = load_dir(&self.db_dir);
        let found = detect(&mut *d.agb_bus(), &profiles, "AGB")?;
        let cfi = found.cfi.as_ref().ok_or_else(|| msg::chip_not_identified(l))?;
        if rom.len() as u64 > cfi.device_size {
            return Err(msg::rom_exceeds_chip(l, &format!("{} {}", rom.len() / 1024, msg::ko(l)), &format!("{} {}", cfi.device_size / 1024, msg::ko(l))));
        }
        let idx = agb::choose_profile(&mut *d.agb_bus(), &profiles, &found.matches, &found.answered)?;
        let profile = &profiles[idx];
        let chip = cfi.device_size as usize;
        let started = Instant::now();

        // 1. Back up the whole chip (it is all erased): two reads that must agree.
        let name = if backup {
            let mut pass = 0u64;
            let current = program::read_until_stable::<String>(|| {
                let base = pass * chip as u64;
                pass += 1;
                let mut v = Vec::with_capacity(chip);
                while v.len() < chip {
                    if self.cancel.load(Ordering::SeqCst) {
                        return Err(msg::cancelled(l));
                    }
                    let n = 0x4000.min(chip - v.len());
                    let at = v.len() as u32;
                    v.extend(d.read_chip(at, n).map_err(|e| e.to_string())?);
                    let done = base + v.len() as u64;
                    let _ = tx.send(Event::Progress {
                        label: msg::backup_chip_progress(l),
                        done,
                        total: 2 * chip as u64,
                        kib_s: done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001),
                    });
                }
                Ok(v)
            })?;
            let title = parse_agb(&rom).map(|h| h.title).unwrap_or_default();
            Some(self.keep_backup(&format!("{} chip before flash", sanitize(&title)), "gba", &current)?)
        } else {
            None
        };

        // 2. Erase and write. From here on the transfer cannot be cancelled.
        let t1 = Instant::now();
        let mut on_progress = |done: usize, total: usize, m: &str| {
            let _ = tx.send(Event::Progress {
                label: msg::writing_gba(l, m),
                done: done as u64,
                total: total as u64,
                kib_s: done as f32 / 1024.0 / t1.elapsed().as_secs_f32().max(0.001),
            });
        };
        let report = d.flash_agb(profile, &rom, &mut on_progress).map_err(|e| msg::old_chip_in(l, &e.to_string(), file_name(&name).as_deref()))?;
        Ok(msg::gba_written_ok(l, report.attempts as usize, report.repaired as usize, file_name(&name).as_deref()))
    }

    fn flash_rom(&self, d: &mut Dev, c: &Cart, path: &Path, backup: bool, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        use zerocart_flashchips::{detect, load_dir, program};
        let mapper = match c.dmg {
            Some((Some(m), _)) if m == DmgMapper::Mbc5 => m,
            Some(_) => return Err(msg::only_mbc5(l)),
            None => {
                return self.flash_rom_agb(d, path, backup, tx);
            }
        };
        let rom = std::fs::read(path).map_err(|e| e.to_string())?;
        if !rom.len().is_power_of_two() || rom.len() < 0x8000 {
            return Err(msg::gb_bad_size(l));
        }
        if !parse_dmg(&rom).is_some_and(|h| h.logo_ok) {
            return Err(msg::gb_bad_file(l));
        }
        let (profiles, _) = load_dir(&self.db_dir);
        let found = detect(d.bus(), &profiles, "DMG")?;
        let (Some(cfi), [idx]) = (found.cfi.as_ref(), found.matches.as_slice()) else {
            return Err(msg::chip_not_recognised(l));
        };
        let profile = &profiles[*idx];
        if rom.len() as u64 > cfi.device_size {
            return Err(msg::rom_exceeds_chip(l, &format!("{} {}", rom.len() / 1024, msg::ko(l)), &format!("{} {}", cfi.device_size / 1024, msg::ko(l))));
        }
        let chip = cfi.device_size as usize;
        let started = Instant::now();

        // 1. Back up the cartridge as it is (two reads that must agree).
        let backup_file = if backup {
            let mut pass = 0u64;
            let current = program::read_until_stable::<String>(|| {
                let label = msg::backup_cart_progress(l);
                let mut v = Vec::new();
                let base = pass * chip as u64;
                pass += 1;
                d.r().dump_dmg_rom(mapper, chip, &mut v, &mut |done| {
                    let kib_s = (base as f32 + done as f32) / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
                    let _ = tx.send(Event::Progress { label: label.clone(), done: base + done as u64, total: 2 * chip as u64, kib_s });
                    !self.cancel.load(Ordering::SeqCst)
                })
                .map_err(|e| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() })?;
                Ok(v)
            })?;
            Some(self.keep_backup(&format!("{} before flash", sanitize(&c.title)), "gb", &current)?)
        } else {
            None
        };

        // 2. Write, only the sectors that differ. From here on the transfer cannot be cancelled.
        let sectors = cfi.sectors();
        let t1 = Instant::now();
        let mut on_progress = |i: usize, n: usize, m: &str| {
            let done = sectors.iter().filter(|s| s.0 < rom.len() as u64).nth(i).map_or(rom.len() as u64, |s| s.0);
            let _ = tx.send(Event::Progress {
                label: msg::writing_sectors(l, i.min(n), n, m),
                done,
                total: rom.len() as u64,
                kib_s: done as f32 / 1024.0 / t1.elapsed().as_secs_f32().max(0.001),
            });
        };
        let report = d
            .flash_gb(profile, &sectors, &rom, &mut on_progress)
            .map_err(|e| msg::failed_backup_in(l, &e.to_string(), backup_file.as_ref().map(|f| f.display().to_string()).as_deref()))?;

        // 3. Verify. A read of a Game Boy cartridge can be wrong now and then (a burst of bad bytes that is not in the
        // cartridge: seen on hardware, the next read was perfect). Only a difference that shows up in two reads in a row
        // is a failed write; one wrong read is read again.
        let name = file_name(&backup_file);
        let read = || {
            let mut after = Vec::new();
            d.r().dump_dmg_rom(mapper, rom.len(), &mut after, &mut |_| true).map_err(|e| e.to_string())?;
            Ok(after)
        };
        match read_back(&rom, read)? {
            ReadBack::Differs { .. } => Err(msg::written_mismatch(l, name.as_deref())),
            ReadBack::Same | ReadBack::SameOnReread { .. } => Ok(msg::gb_written_ok(l, report.rewritten, name.as_deref())),
        }
    }

    fn write_save(&self, d: &mut Dev, c: &Cart, path: &Path, user: Option<UserSave>, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        // Game Boy: the RAM size comes from the header and the mapper; GBA: the database gives the SRAM size.
        let (size, mapper) = match c.dmg {
            Some((Some(_), _)) if c.ram_size == 0 => return Err(msg::no_save_on_cart(l)),
            Some((Some(m), _)) => (c.ram_size, Some(m)),
            Some(_) => return Err(msg::mapper_unsupported(l)),
            None => (gba_save_size(c, user, l)?.0, None),
        };
        let by_user = if c.dmg.is_none() && c.entry.is_none() { user } else { None };
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        if data.len() != size {
            return Err(msg::save_size_mismatch(l, data.len(), size));
        }
        let started = Instant::now();
        let progress = |label: &str, base: usize, total: usize| {
            let label = label.to_string();
            move |done: usize, cancel: &AtomicBool, tx: &Sender<Event>| {
                let kib_s = (base + done) as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
                let _ = tx.send(Event::Progress { label: label.clone(), done: (base + done) as u64, total: total as u64, kib_s });
                !cancel.load(Ordering::SeqCst)
            }
        };
        let total = size * 4;
        // 1. Keep the current save, when it reads the same twice.
        let p_ = progress(msg::backing_up_old_save(l), 0, total);
        let a = read_save_data(d, mapper, size, l, &mut |n| p_(n, &self.cancel, tx))?;
        let p_ = progress(msg::backing_up_old_save(l), size, total);
        let b = read_save_data(d, mapper, size, l, &mut |n| p_(n, &self.cancel, tx))?;
        
        let note: String = if a == b {
            let mut stem = format!("{} before write", sanitize(&c.title));
            if !d.r().can_power_cycle() {
                stem = unverified_stem(&stem);
            }
            let file = self.keep_backup(&stem, "sav", &a)?;
            msg::note_old_save(l, &file_name(&Some(file)).unwrap_or_default())
        } else {
            msg::note_old_save_unstable(l)
        };
        let note = match by_user {
            Some(u) => note + &msg::save_type_by_user(l, u),
            None => note,
        };
        // 2. Write, read back in the same power session.
        let p_ = progress(msg::writing_save(l), 2 * size, total);
        write_save_data(d, mapper, &data, l, &mut |n| p_(n, &self.cancel, tx))?;
        let back = read_save_data(d, mapper, data.len(), l, &mut |_| true)?;
        if back != data {
            return Err(msg::save_readback_differs(l, &note));
        }
        // 3. Does it survive a power cycle? (A dead battery does not keep it.)
        match d.r().power_cycle(Duration::from_millis(500)).map_err(|e| e.to_string())? {
            false => Ok(msg::save_written_unverified(l, &note)),
            true => {
                let again = read_save_data(d, mapper, data.len(), l, &mut |_| true)?;
                if again == data {
                    Ok(msg::save_written_ok(l, &note))
                } else {
                    Err(msg::save_lost_at_cut(l, &note))
                }
            }
        }
    }

    fn detect(&self, dev: &mut Option<Dev>, kind: Option<ReaderKind>, dmg: bool) -> Result<(ReaderView, Option<(CartView, Cart)>), String> {
        if let Some(mut d) = dev.take() {
            let _ = d.r().close(); // leaves the cartridge unpowered before reconnecting
        }
        // without a reader chosen there is nothing to look at
        let mut d = self.opener.gb(kind.ok_or_else(|| msg::no_cartridge(self.lang()))?, self.lang())?;
        let mode = if dmg { CartMode::Dmg } else { CartMode::Agb };
        // A reader that sets the voltage must never put 5 V on a GBA cartridge: when the user chose a Game Boy, look
        // first at 3.3 V whether the cartridge has a valid GBA header, and if so do not go to 5 V.
        if dmg && !d.r().info(CartMode::Dmg).voltage.is_empty() {
            if let Ok(h) = d.r().read_header(CartMode::Agb) {
                if gba_cart_inside(&h) {
                    let info = d.r().info(CartMode::Agb);
                    let reader = ReaderView { name: info.name, firmware: info.firmware, voltage: info.voltage };
                    *dev = Some(d);
                    return Ok((reader, None));
                }
            }
        }
        let header = d.r().read_header(mode).map_err(|e| e.to_string())?;
        let info = d.r().info(mode);
        let reader = ReaderView { name: info.name, firmware: info.firmware, voltage: info.voltage };
        let db_name = if dmg { "db_DMG.json" } else { "db_AGB.json" };
        let db = Database::load(&self.db_dir.join(db_name)).ok();
        let entry = db.as_ref().and_then(|db| if dmg { db.lookup_dmg(&header) } else { db.lookup_agb(&header) }).cloned();
        let database = entry.as_ref().map(|e| format!("{} {}", e.gn, e.ne).trim().to_string());
        let found = if dmg {
            parse_dmg(&header).filter(|h| h.logo_ok).map(|h| {
                let rom_size = entry.as_ref().map(|e| e.rs as usize).unwrap_or(h.rom_size);
                let save = if h.ram_size > 0 { format!("{} ({} KiB)", h.mapper, h.ram_size / 1024) } else { h.mapper.to_string() };
                (
                    CartView {
                        system: "GB/GBC",
                        title: h.title.clone(),
                        code: h.game_code.clone().map(|c| format!("DMG-{c}")).unwrap_or_else(|| format!("sum {:04X}", h.global_checksum)),
                        rom: size_label(rom_size),
                        save,
                        database,
                        header_ok: h.header_checksum_ok,
                    },
                    Cart {
                        mode, entry, rom_size, dmg: Some((DmgMapper::from_cart_type(h.cart_type), h.global_checksum)),
                        ram_size: h.ram_size,
                        title: h.title,
                    },
                )
            })
        } else {
            parse_agb(&header).filter(|h| h.logo_ok).map(|h| {
                let rom_size = entry.as_ref().map(|e| e.rs as usize).unwrap_or(0);
                let save = entry.as_ref().map(|e| format!("{} ({} KiB)", agb_save_name(e.st), e.ss / 1024)).unwrap_or_else(|| "?".into());
                (
                    CartView {
                        system: "GBA",
                        title: h.title.clone(),
                        code: format!("AGB-{}", h.game_code),
                        rom: if rom_size > 0 { size_label(rom_size) } else { "?".into() },
                        save,
                        database,
                        header_ok: h.header_checksum_ok,
                    },
                    Cart { mode, entry, rom_size, title: h.title, dmg: None, ram_size: 0 },
                )
            })
        };
        *dev = Some(d);
        Ok((reader, found))
    }

    fn read_rom(&self, d: &mut Dev, c: &Cart, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let mut rom_size = c.rom_size;
        if rom_size == 0 {
            if c.mode != CartMode::Agb {
                return Err(msg::rom_size_unknown_db(l));
            }
            // GBA cartridge absent from the database: detect the size by ROM mirroring
            let det = zerocart_core::detect_agb_rom_size(|a, n| d.r().read_agb_rom(a, n)).map_err(|_| msg::rom_size_unknown_db(l))?;
            let _ = tx.send(Event::Progress { label: msg::rom_size_detected(l, &size_label(det.bytes)), done: 0, total: det.bytes as u64, kib_s: 0.0 });
            rom_size = det.bytes;
        }
        let name = file_stem(c);
        let ext = if c.mode == CartMode::Agb { "gba" } else { "gb" };
        std::fs::create_dir_all(&self.out_dir).map_err(|e| e.to_string())?;
        let (path, file) = create_unique(&self.out_dir, &name, ext).map_err(|e| e.to_string())?;
        let mut out = std::io::BufWriter::new(file);
        let started = Instant::now();
        let label = msg::reading_rom(l, &c.title);
        let total = rom_size as u64;
        let progress = |done: usize| {
            let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
            let _ = tx.send(Event::Progress { label: label.clone(), done: done as u64, total, kib_s });
            !self.cancel.load(Ordering::SeqCst)
        };
        // Game Boy only: how the reads agreed (how many passes, banks put right by a vote, banks nobody agreed on)
        let mut gb_note: Option<GbReadNote> = None;
        let result: Result<(u32, Option<bool>), String> = match c.dmg {
            Some((mapper, global)) => {
                let mapper = mapper.ok_or_else(|| msg::mapper_unsupported(l))?;
                self.read_gb_rom(d, mapper, c, global, tx, &mut out).map(|(crc, ok, note)| {
                    gb_note = Some(note);
                    (crc, Some(ok))
                })
            }
            None => {
                let mut crc = Crc32::new();
                let (mut addr, block) = (0usize, 0x4000usize);
                let mut res = Ok(());
                while addr < rom_size {
                    let n = block.min(rom_size - addr);
                    match d.r().read_agb_rom(addr as u32, n) {
                        Ok(data) => {
                            crc.update(&data);
                            if let Err(e) = out.write_all(&data) {
                                res = Err(e.to_string());
                                break;
                            }
                        }
                        Err(e) => {
                            res = Err(e.to_string());
                            break;
                        }
                    }
                    addr += n;
                    if !progress(addr) {
                        res = Err(msg::cancelled(l));
                        break;
                    }
                }
                res.map(|_| (crc.finalize(), None))
            }
        };
        let (got, header_ok) = match result {
            Ok(v) => v,
            Err(e) => {
                drop(out);
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
        };
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let note = gb_note.unwrap_or_default();
        match (&c.entry, header_ok) {
            (Some(e), _) if e.rc == got => Ok(msg::rom_verified_crc(l, &file)),
            (Some(_), _) if note.unresolved == 0 && note.passes >= 2 && note.identical => Ok(msg::rom_stable_checksum_differs(l, &file)),
            (Some(_), _) => Err(msg::rom_crc_differs(l, &file)),
            (None, Some(true)) if note.corrected > 0 => Ok(msg::rom_corrected(l, &file, note.corrected)),
            (None, Some(true)) => Ok(msg::rom_verified_header(l, &file)),
            // two reads that agree with each other: the cartridge says what it says, its header is what is wrong
            (None, Some(false)) if note.unresolved == 0 && note.passes >= 2 && note.identical => Ok(msg::rom_stable_checksum_differs(l, &file)),
            (None, Some(false)) => Err(msg::rom_header_checksum_wrong(l, &file)),
            (None, None) => Ok(msg::rom_unverifiable(l, &file)),
        }
    }

    /// Reads a Game Boy ROM so that a burst of wrong bytes (seen on hardware, now and then) does not end in a bad
    /// file: one pass; if its checksum matches the header (or the database), that is all. Otherwise a second pass; if the
    /// two agree the cartridge really holds that; if not, a third pass and a vote per bank, bank by bank. Writes the
    /// result to `out` and returns its CRC-32, whether its Game Boy checksum matches the header's, and what happened.
    fn read_gb_rom(
        &self,
        d: &mut Dev,
        mapper: DmgMapper,
        c: &Cart,
        header_checksum: u16,
        tx: &Sender<Event>,
        out: &mut dyn Write,
    ) -> Result<(u32, bool, GbReadNote), String> {
        let l = self.lang();
        let started = Instant::now();
        let total = c.rom_size as u64;
        let mut passes: Vec<Vec<u8>> = Vec::new();
        let good = |data: &[u8]| -> bool {
            gb_global_checksum(data) == header_checksum || c.entry.as_ref().is_some_and(|e| e.rc == crc32_of(data))
        };
        for pass in 1..=3usize {
            let label = if pass == 1 { msg::reading_rom(l, &c.title) } else { msg::reading_rom_pass(l, &c.title, pass) };
            let mut data = Vec::with_capacity(c.rom_size);
            d.r()
                .dump_dmg_rom(mapper, c.rom_size, &mut data, &mut |done| {
                    let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
                    let _ = tx.send(Event::Progress { label: label.clone(), done: done as u64, total, kib_s });
                    !self.cancel.load(Ordering::SeqCst)
                })
                .map_err(|e| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() })?;
            let ok = good(&data);
            passes.push(data);
            if ok && pass == 1 {
                break; // the usual case: nothing to put right
            }
            if pass == 2 && passes[0] == passes[1] {
                break; // two reads agree
            }
        }
        let identical = passes.windows(2).all(|w| w[0] == w[1]);
        let made = passes.len();
        let (data, corrected, unresolved) = if passes.len() == 3 {
            let refs: Vec<&[u8]> = passes.iter().map(|p| p.as_slice()).collect();
            vote_banks(&refs, ROM_BANK)
        } else {
            (passes.swap_remove(0), 0, 0)
        };
        out.write_all(&data).map_err(|e| e.to_string())?;
        let crc = crc32_of(&data);
        let note = GbReadNote { passes: made, corrected, unresolved, identical };
        Ok((crc, good(&data), note))
    }

    fn read_save(&self, d: &mut Dev, c: &Cart, user: Option<UserSave>, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let size = match c.dmg {
            Some((Some(_), _)) if c.ram_size == 0 => return Err(msg::no_save_on_cart(l)),
            Some((None, _)) => return Err(msg::mapper_unsupported(l)),
            Some(_) => c.ram_size,
            None => gba_save_size(c, user, l)?.0,
        };
        let by_user = if c.dmg.is_none() && c.entry.is_none() { user } else { None };
        let mut reads: Vec<Vec<u8>> = Vec::new();
        let started = Instant::now();
        let mut cycled = false;
        for pass in 0..2u64 {
            if pass == 1 {
                // A battery-backed RAM keeps its data through a power cycle; one with a dead battery gives
                // different data after it, while two reads in one session always agree.
                cycled = d.r().power_cycle(Duration::from_millis(500)).map_err(|e| e.to_string())?;
            }
            let label = msg::reading_save_two_passes(l, &c.title);
            let mut progress = |done: usize| {
                let done = pass * size as u64 + done as u64;
                let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
                let _ = tx.send(Event::Progress { label: label.clone(), done, total: 2 * size as u64, kib_s });
                !self.cancel.load(Ordering::SeqCst)
            };
            let data = match c.dmg {
                Some((Some(mapper), _)) => d.r().read_dmg_ram(mapper, size, &mut progress),
                _ => {
                    let mut data = Vec::with_capacity(size);
                    let mut res = Ok(());
                    while data.len() < size {
                        let n = 0x2000.min(size - data.len());
                        match d.r().read_agb_sram(data.len() as u32, n) {
                            Ok(b) => data.extend(b),
                            Err(e) => {
                                res = Err(e);
                                break;
                            }
                        }
                        if !progress(data.len()) {
                            res = Err(zerocart_core::Error::Cancelled);
                            break;
                        }
                    }
                    res.map(|_| data)
                }
            }
            .map_err(|e| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() })?;
            reads.push(data);
        }
        if reads[0] != reads[1] {
            let diff = reads[0].iter().zip(&reads[1]).filter(|(a, b)| a != b).count();
            return Err(if cycled { msg::save_lost_after_cut(l, diff) } else { msg::save_unstable(l, diff) });
        }
        std::fs::create_dir_all(&self.out_dir).map_err(|e| e.to_string())?;
        let stem = if cycled { file_stem(c) } else { unverified_stem(&file_stem(c)) };
        let path = write_unique(&self.out_dir, &stem, "sav", &reads[0]).map_err(|e| e.to_string())?;
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let by_user = by_user.map(|u| msg::save_type_by_user(l, u)).unwrap_or_default();
        Ok(if cycled {
            msg::save_read_ok(l, &file) + &by_user
        } else {
            // A leading '!' makes the application show it as a warning, not as a success.
            msg::unverified_save(l, &file) + &by_user
        })
    }
}

/// A header read at 3.3 V that is a valid GBA header (fixed byte and complement checksum): a Game Boy cartridge
/// read this way gives junk, which almost never passes both checks.
pub fn gba_cart_inside(header: &[u8]) -> bool {
    parse_agb(header).is_some_and(|h| h.logo_ok && h.header_checksum_ok)
}

/// The size of a GBA save: from the database entry, else from the type the user chose.
fn gba_save_size(c: &Cart, user: Option<UserSave>, l: Lang) -> Result<(usize, SaveSource), String> {
    resolve_agb(c.entry.as_ref().map(|e| (e.st, e.ss)), user).map_err(|e| match e {
        Some(st) => msg::save_type_unsupported(l, agb_save_name(st)),
        None => msg::game_not_in_database(l),
    })
}

/// Reads the whole save (Game Boy RAM through the mapper, or GBA SRAM). `progress(done)` returns false to cancel.
fn read_save_data(d: &mut Dev, mapper: Option<DmgMapper>, size: usize, l: Lang, progress: &mut dyn FnMut(usize) -> bool) -> Result<Vec<u8>, String> {
    let fail = |e: zerocart_core::Error| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() };
    match mapper {
        Some(m) => d.r().read_dmg_ram(m, size, progress).map_err(fail),
        None => {
            let mut data = Vec::with_capacity(size);
            while data.len() < size {
                let n = 0x2000.min(size - data.len());
                data.extend(d.r().read_agb_sram(data.len() as u32, n).map_err(fail)?);
                if !progress(data.len()) {
                    return Err(msg::cancelled(l));
                }
            }
            Ok(data)
        }
    }
}

/// Writes the whole save (Game Boy RAM through the mapper, or GBA SRAM).
fn write_save_data(d: &mut Dev, mapper: Option<DmgMapper>, data: &[u8], l: Lang, progress: &mut dyn FnMut(usize) -> bool) -> Result<(), String> {
    let fail = |e: zerocart_core::Error| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() };
    match mapper {
        Some(m) => d.r().write_dmg_ram(m, data, progress).map_err(fail),
        None => d.r().write_agb_sram(data, progress).map_err(fail),
    }
}

/// The size of a Game Boy ROM bank, the unit in which a bad read is put right.
const ROM_BANK: usize = 0x4000;

/// How the reads of a Game Boy ROM went.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct GbReadNote {
    /// How many reads of the whole ROM were made (1 to 3).
    passes: usize,
    /// Banks whose first read was wrong and was put right by the vote.
    corrected: usize,
    /// Banks on which no two reads agreed.
    unresolved: usize,
    /// All the reads gave the same bytes.
    identical: bool,
}

fn crc32_of(data: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(data);
    crc.finalize()
}

/// The Game Boy global checksum: the sum of every byte except the two of the checksum itself (0x14E-0x14F).
fn gb_global_checksum(rom: &[u8]) -> u16 {
    rom.iter().enumerate().filter(|(i, _)| *i != 0x14E && *i != 0x14F).fold(0u16, |s, (_, &b)| s.wrapping_add(b as u16))
}

/// A vote between reads of the same ROM, bank by bank: a bank's content is the one that at least two reads agree on.
/// Returns the ROM, how many banks differ from the first read, and how many banks have no majority (the first read's
/// bank is kept there).
fn vote_banks(reads: &[&[u8]], bank: usize) -> (Vec<u8>, usize, usize) {
    let len = reads[0].len();
    let mut out = Vec::with_capacity(len);
    let (mut corrected, mut unresolved) = (0, 0);
    for start in (0..len).step_by(bank) {
        let end = (start + bank).min(len);
        let slices: Vec<&[u8]> = reads.iter().map(|r| &r[start..end]).collect();
        let winner = slices.iter().find(|s| slices.iter().filter(|o| *o == *s).count() >= 2);
        match winner {
            Some(w) => {
                if *w != slices[0] {
                    corrected += 1;
                }
                out.extend_from_slice(w);
            }
            None => {
                unresolved += 1;
                out.extend_from_slice(slices[0]);
            }
        }
    }
    (out, corrected, unresolved)
}

fn file_stem(c: &Cart) -> String {
    let base = match &c.entry {
        Some(e) => format!("{} {}", e.gn, e.ne).trim().to_string(),
        None => c.title.clone(),
    };
    sanitize(&base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vote_between_three_reads_puts_a_bad_bank_right() {
        let good: Vec<u8> = (0..0x10000usize).map(|i| (i * 7 + 3) as u8).collect();
        let mut bad = good.clone();
        bad[0x4100..0x4180].fill(0x6E); // a burst of wrong bytes inside bank 1
        let (out, corrected, unresolved) = vote_banks(&[&bad, &good, &good], ROM_BANK);
        assert_eq!((out, corrected, unresolved), (good.clone(), 1, 0), "the first read was the wrong one");
        let (out, corrected, unresolved) = vote_banks(&[&good, &bad, &good], ROM_BANK);
        assert_eq!((out, corrected, unresolved), (good.clone(), 0, 0), "a wrong second read changes nothing");
        // three reads that disagree on one bank: no majority, the first read is kept and it is counted
        let (mut a, mut b) = (good.clone(), good.clone());
        a[0x8000] ^= 1;
        b[0x8000] ^= 2;
        let (out, corrected, unresolved) = vote_banks(&[&a, &b, &good], ROM_BANK);
        assert_eq!((corrected, unresolved), (0, 1));
        assert_eq!(out[0x8000], a[0x8000]);
        // the last bank may be shorter than a bank
        let short = &good[..0xC100];
        assert_eq!(vote_banks(&[short, short, short], ROM_BANK).0, short);
    }

    #[test]
    fn the_game_boy_checksum_skips_its_own_two_bytes() {
        let mut rom = vec![1u8; 0x200];
        let before = gb_global_checksum(&rom);
        rom[0x14E] = 0xAA;
        rom[0x14F] = 0xBB;
        assert_eq!(gb_global_checksum(&rom), before, "the checksum bytes do not count");
        rom[0x150] = 9;
        assert_eq!(gb_global_checksum(&rom), before.wrapping_add(8));
        assert_eq!(gb_global_checksum(&[]), 0);
        assert_eq!(crc32_of(b"123456789"), 0xCBF43926, "the standard CRC-32 check value");
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    fn gba_header() -> Vec<u8> {
        let mut h = vec![0u8; 0x180];
        h[0xA0..0xA8].copy_from_slice(b"TESTGAME");
        h[0xB2] = 0x96;
        let sum = h[0xA0..=0xBC].iter().fold(0u8, |a, &b| a.wrapping_sub(b)).wrapping_sub(0x19);
        h[0xBD] = sum;
        h
    }

    #[test]
    fn a_valid_gba_header_is_recognised_so_that_5_v_is_not_applied() {
        assert!(gba_cart_inside(&gba_header()));
    }

    #[test]
    fn junk_and_game_boy_data_read_at_3_3_v_are_not_taken_for_a_gba_cartridge() {
        assert!(!gba_cart_inside(&vec![0xFF; 0x180]));
        assert!(!gba_cart_inside(&vec![0u8; 0x180]));
        let mut half = gba_header();
        half[0xBD] ^= 1; // fixed byte right, checksum wrong
        assert!(!gba_cart_inside(&half));
        let mut other = gba_header();
        other[0xB2] = 0x00; // checksum right for the old bytes, fixed byte wrong
        assert!(!gba_cart_inside(&other));
        assert!(!gba_cart_inside(&[1, 2, 3]), "a short read is not a header");
    }
}
