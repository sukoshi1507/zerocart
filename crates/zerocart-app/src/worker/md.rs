// SPDX-License-Identifier: GPL-3.0-or-later
//! Mega Drive: what a programmer (MD Flasher or MD Dumper) can do, and the commands.
use super::{file_name, read_back, sanitize, size_label, unverified_stem, Cmd, Event, ReadBack, Session, Worker};
use crate::msg;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::time::Instant;
use zerocart_core::files::{create_unique, write_unique};
use zerocart_core::krikzz::{FlashGeometry, FlashKit, UPPER_HALF};
use zerocart_core::mddumper::{Chip, FlashStep, MdDumper, UsbFs};
use zerocart_core::megadrive::{MdHeader, MdProgrammer};
use zerocart_core::transport::SerialTransport;
use zerocart_core::ReaderKind;
use zerocart_ui::{loc, CartView, Lang, ReaderView};

/// How the chip of the cartridge is going to be written.
pub enum FlashPlan {
    /// Krikzz: only the sectors that differ.
    Sectors(FlashGeometry),
    /// MD Dumper: the firmware erases the whole chip.
    Chip(Chip),
}

/// A Mega Drive programmer as the worker uses it. The tests plug in a simulated one here.
pub trait MdDevice {
    fn programmer(&mut self) -> &mut dyn MdProgrammer;
    fn name(&self) -> &'static str;
    fn firmware(&self) -> String {
        String::new()
    }
    fn view(&self) -> ReaderView {
        ReaderView { name: self.name().into(), firmware: self.firmware(), voltage: "" }
    }
    /// Whether a flash chip that can be written answers (nothing is erased).
    fn chip_answers(&mut self) -> zerocart_core::Result<bool>;
    /// Checks that an image of `len` bytes can be written: how, and how many bytes will be overwritten. Nothing is
    /// erased. `upper`: see [`MdSession`].
    fn plan(&mut self, len: usize, l: Lang, upper: &mut Option<bool>, tx: &Sender<Event>) -> Result<(FlashPlan, usize), String>;
    /// DESTRUCTIVE. Writes the image as planned; how many sectors were rewritten and left alone, when written by sector.
    fn program(&mut self, plan: &FlashPlan, image: &[u8], l: Lang, tx: &Sender<Event>) -> Result<Option<(usize, usize)>, String>;
    /// The lines of the chip analysis.
    fn describe_chip(&mut self, l: Lang, upper: Option<bool>) -> Result<Vec<String>, String>;
}

/// A plan made by another kind of programmer: cannot happen, but must not take the thread down if it does.
fn wrong_plan(l: Lang) -> String {
    msg::internal_error(l)
}

impl MdDevice for FlashKit<SerialTransport> {
    fn programmer(&mut self) -> &mut dyn MdProgrammer {
        self
    }
    fn name(&self) -> &'static str {
        "MD Flasher"
    }
    fn chip_answers(&mut self) -> zerocart_core::Result<bool> {
        Ok(self.read_geometry()?.is_some())
    }
    fn plan(&mut self, len: usize, l: Lang, upper: &mut Option<bool>, tx: &Sender<Event>) -> Result<(FlashPlan, usize), String> {
        let kit = self;
        let geo = kit.read_geometry().map_err(|e| e.to_string())?.ok_or_else(|| msg::chip_not_recognised_md(l))?;
        if geo.command_set != 2 {
            return Err(msg::md_only_amd(l));
        }
        if len > geo.size_bytes {
            return Err(msg::rom_exceeds_chip(l, &size_label(len), &size_label(geo.size_bytes)));
        }
        // Above 4 MiB the chip is not always reachable: a standard cartridge is wired for 4 MiB only. Say so
        // instead of failing half way (the test leaves the cartridge as it was).
        if len > UPPER_HALF {
            let _ = tx.send(Event::Progress { label: msg::md_testing_upper(l), done: 0, total: 0, kib_s: 0.0 });
            let ok = kit.upper_half_writable(&geo).map_err(|e| e.to_string())?;
            *upper = Some(ok);
            if !ok {
                return Err(msg::md_limited_4mb(l, &size_label(len)));
            }
        }
        let extent = geo.extent(len);
        Ok((FlashPlan::Sectors(geo), extent))
    }
    fn program(&mut self, plan: &FlashPlan, image: &[u8], l: Lang, tx: &Sender<Event>) -> Result<Option<(usize, usize)>, String> {
        let FlashPlan::Sectors(geo) = plan else { return Err(wrong_plan(l)) };
        let started = Instant::now();
        let mut on_progress = |msg: &str, done: usize, total: usize| {
            let bytes: usize = geo.sectors.iter().take(done).map(|s| s.1 as usize).sum();
            let _ = tx.send(Event::Progress {
                label: msg::writing_sectors(l, done, total, msg),
                done: done as u64,
                total: total as u64,
                kib_s: bytes as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001),
            });
        };
        let r = self.flash_rom(geo, image, &mut on_progress, &|| false).map_err(|e| e.to_string())?;
        Ok(Some((r.rewritten, r.unchanged)))
    }
    fn describe_chip(&mut self, l: Lang, upper: Option<bool>) -> Result<Vec<String>, String> {
        let kit = self;
        let mut lines = Vec::new();
        match kit.probe_flash().map_err(|e| e.to_string())? {
            None => {
                lines.extend(msg::no_flash_answers(l));
            }
            Some(f) => {
                lines.push(msg::cfi_answers(l, f.cfi_ok));
                if f.size_bytes > 0 {
                    lines.push(msg::chip_size(l, f.size_bytes / (1 << 20)));
                }
                let ids = f.device_id.iter().map(|d| format!("{d:04X}")).collect::<Vec<_>>().join("/");
                lines.push(msg::maker_and_chip(l, f.manufacturer, &ids));
                if f.byte_wide {
                    lines.push(msg::byte_wide_pair(l));
                }
                match upper {
                    Some(true) => lines.push(msg::upper_writable(l)),
                    Some(false) => lines.push(msg::upper_dead(l)),
                    None if f.size_bytes > 4 << 20 => lines.push(msg::upper_untested(l)),
                    None => {}
                }
                if let Some(g) = kit.read_geometry().map_err(|e| e.to_string())? {
                    let mut runs: Vec<(u32, u32)> = Vec::new();
                    for &(_, size) in &g.sectors {
                        match runs.last_mut() {
                            Some(r) if r.0 == size => r.1 += 1,
                            _ => runs.push((size, 1)),
                        }
                    }
                    let desc: Vec<String> = runs.iter().map(|(sz, n)| format!("{n} × {} {}", sz / 1024, msg::ko(l))).collect();
                    lines.push(msg::sectors_line(l, &desc.join(" + ")));
                }
            }
        }
        Ok(lines)
    }
}

impl MdDevice for MdDumper<UsbFs> {
    fn programmer(&mut self) -> &mut dyn MdProgrammer {
        self
    }
    fn name(&self) -> &'static str {
        "MD Dumper"
    }
    fn firmware(&self) -> String {
        format!("{}.{}", self.version.0, self.version.1)
    }
    fn chip_answers(&mut self) -> zerocart_core::Result<bool> {
        Ok(Chip::lookup(self.flash_id()?).is_some())
    }
    fn plan(&mut self, len: usize, l: Lang, _: &mut Option<bool>, _: &Sender<Event>) -> Result<(FlashPlan, usize), String> {
        let d = self;
        let id = d.flash_id().map_err(|e| e.to_string())?;
        let chip = Chip::lookup(id).ok_or_else(|| msg::md_chip_unknown(l, id))?;
        if len > zerocart_core::mddumper::FLAT_BYTES {
            return Err(msg::md_limited_4mb(l, &size_label(len)));
        }
        if len > chip.flat_bytes() {
            return Err(msg::rom_exceeds_chip(l, &size_label(len), &size_label(chip.flat_bytes())));
        }
        // The whole chip is erased, so all of it that can be reached is backed up and verified.
        Ok((FlashPlan::Chip(chip), chip.flat_bytes()))
    }
    fn program(&mut self, plan: &FlashPlan, image: &[u8], l: Lang, tx: &Sender<Event>) -> Result<Option<(usize, usize)>, String> {
        let FlashPlan::Chip(chip) = plan else { return Err(wrong_plan(l)) };
        let started = Instant::now();
        self.flash(*chip, image, &mut |step| {
            let (label, done) = match step {
                FlashStep::Erasing => (msg::md_erasing_chip(l), 0),
                FlashStep::Writing(n) => (msg::md_programming(l), n),
            };
            let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
            let _ = tx.send(Event::Progress { label, done: done as u64, total: image.len() as u64, kib_s });
        })
        .map_err(|e| e.to_string())?;
        Ok(None)
    }
    fn describe_chip(&mut self, l: Lang, _: Option<bool>) -> Result<Vec<String>, String> {
        let id = self.flash_id().map_err(|e| e.to_string())?;
        Ok(vec![match Chip::lookup(id) {
            Some(c) => msg::md_chip_line(l, id, c.name, c.mib),
            None => msg::md_chip_unknown(l, id),
        }])
    }
}

/// Opens the Mega Drive programmer of `kind` on the USB bus (the handshake refuses any other device).
pub fn open_usb(kind: ReaderKind, l: Lang) -> Result<Box<dyn MdDevice>, String> {
    if kind == ReaderKind::MdDumper {
        if zerocart_core::mddumper::find_ports().is_empty() {
            return Err(msg::not_found(l, "MD Dumper"));
        }
        let d = UsbFs::open().and_then(MdDumper::connect).map_err(|e| msg::md_board_no_answer(l, &e.to_string()))?;
        return Ok(Box::new(d));
    }
    let port = zerocart_core::krikzz::find_ports().into_iter().next().ok_or_else(|| msg::not_found(l, "MD Flasher"))?;
    let t = SerialTransport::open(&port, 9600).map_err(|e| format!("{port} : {e}"))?;
    let k = FlashKit::connect(t).map_err(|e| msg::md_board_no_answer(l, &e.to_string()))?;
    Ok(Box::new(k))
}

/// The programmer and the header of the cartridge in it.
pub struct MdSession {
    kit: Box<dyn MdDevice>,
    header: Option<MdHeader>,
    /// Whether the chip can be written above 0x400000: `None` until it was tested (the test is made when an image
    /// that big is written), `Some(false)` on a cartridge wired as a 4 MiB one.
    upper: Option<bool>,
}

impl MdSession {
    pub fn new(kit: Box<dyn MdDevice>) -> Self {
        Self { kit, header: None, upper: None }
    }
}

impl Session for MdSession {
    fn run(&mut self, w: &Worker, cmd: Cmd, tx: &Sender<Event>) {
        match cmd {
            Cmd::Detect { dmg: _ } => {
                // no 5 V / 3.3 V choice on the Mega Drive
                let r = w.md_detect(self);
                let _ = tx.send(Event::Detected(r.map(|view| (self.kit.view(), view))));
            }
            Cmd::ReadRom => {
                let r = w.md_read_rom(self, tx);
                let _ = tx.send(Event::Finished(r));
            }
            Cmd::ReadSave => {
                let r = w.md_read_save(self, tx);
                let _ = tx.send(Event::Finished(r));
            }
            Cmd::Analyze => {
                let r = w.md_analyze(self);
                let _ = tx.send(Event::Analysis(r));
            }
            Cmd::FlashRom(path, backup) => {
                let r = w.md_flash_rom(self, &path, backup, tx);
                // the cartridge changed (or the attempt may have): read its header again, then report
                if let Ok(view) = w.md_detect(self) {
                    let _ = tx.send(Event::Detected(Ok((self.kit.view(), view))));
                }
                let _ = tx.send(Event::Finished(r));
            }
            Cmd::WriteSave(path) => {
                let r = w.md_write_save(self, &path, tx);
                let _ = tx.send(Event::Finished(r));
            }
            Cmd::BatchFlash { path, dmg: _ } => match self.kit.chip_answers() {
                Ok(true) => {
                    let r = w.md_flash_rom(self, &path, false, tx);
                    let _ = tx.send(Event::BatchResult(r));
                }
                Ok(false) => {
                    let _ = tx.send(Event::BatchSkipped(msg::batch_no_chip(w.lang())));
                }
                Err(e) => {
                    let _ = tx.send(Event::BatchSkipped(e.to_string()));
                }
            },
            // no save type to choose on the Mega Drive; the others are handled by the worker itself
            Cmd::SetSaveType(_) | Cmd::Connect(_) | Cmd::Disconnect | Cmd::Quit => {}
        }
    }
}

impl Worker {
    /// Writes a save file to the save RAM of a Mega Drive cartridge: the file is a word stream (`2 * size` bytes) or the
    /// plain data (`size` bytes); a RAM must answer; the current save is kept first (two reads that agree) and the
    /// result is read back. The reader cannot cut the power, so the result is always a warning ("not verified").
    fn md_write_save(&self, md: &mut MdSession, path: &Path, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let h = md.header.clone().ok_or_else(|| msg::no_cartridge(l))?;
        let ram = h.ram.ok_or_else(|| msg::md_no_save_declared(l))?;
        let file = std::fs::read(path).map_err(|e| e.to_string())?;
        let stream = zerocart_core::megadrive::save_file_to_stream(&file, ram.size()).ok_or_else(|| msg::save_size_mismatch(l, file.len(), ram.size()))?;
        if !md.kit.programmer().ram_present().map_err(|e| e.to_string())? {
            return Err(msg::md_no_sram(l));
        }
        let progress = |label: &str, done: usize, total: usize| {
            let _ = tx.send(Event::Progress { label: label.to_string(), done: done as u64, total: total as u64, kib_s: 0.0 });
        };
        // 1. keep the current save when it reads the same twice
        progress(msg::backing_up_old_save(l), 0, 3);
        let a = md.kit.programmer().read_save_stream(ram.size()).map_err(|e| e.to_string())?;
        progress(msg::backing_up_old_save(l), 1, 3);
        let b = md.kit.programmer().read_save_stream(ram.size()).map_err(|e| e.to_string())?;
        let note = if a == b {
            let title = if h.title().is_empty() { "megadrive".to_string() } else { sanitize(h.title()) };
            let backup = self.keep_backup(&unverified_stem(&format!("{title} before write")), "sav", &a)?;
            msg::note_old_save(l, &file_name(&Some(backup)).unwrap_or_default())
        } else {
            msg::note_old_save_unstable(l)
        };
        // 2. write, then read back in the same session
        progress(msg::writing_save(l), 2, 3);
        md.kit.programmer().write_save_stream(&stream).map_err(|e| format!("{e}{note}"))?;
        let back = md.kit.programmer().read_save_stream(ram.size()).map_err(|e| e.to_string())?;
        if zerocart_core::megadrive::stream_to_data(&back) != zerocart_core::megadrive::stream_to_data(&stream) {
            return Err(msg::save_readback_differs(l, &note));
        }
        Ok(msg::save_written_unverified(l, &note))
    }

    /// Writes a ROM file to the flash cartridge: checks, backup of what is overwritten (two reads that must agree),
    /// programming of the sectors that differ, then a full read back. From the programming on it cannot be cancelled.
    fn md_flash_rom(&self, md: &mut MdSession, path: &Path, backup: bool, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let cancelled = |e: zerocart_core::Error| if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() };
        let image = std::fs::read(path).map_err(|e| e.to_string())?;
        if image.len() < 0x200 || image.len() % 2 != 0 {
            return Err(msg::md_bad_size(l));
        }
        let file_header = zerocart_core::megadrive::parse_header(&image).filter(|h| h.sega_ok);
        let Some(file_header) = file_header else {
            return Err(msg::md_not_a_rom(l));
        };
        let (plan, extent) = md.kit.plan(image.len(), l, &mut md.upper, tx)?;
        let started = Instant::now();

        // 1. Back up what will be overwritten: two reads that must agree.
        let mut passes: Vec<Vec<u8>> = Vec::new();
        for pass in 0..if backup { 2usize } else { 0 } {
            let mut v = Vec::with_capacity(extent);
            md.kit
                .programmer()
                .dump_rom(extent, &mut v, &mut |done| {
                    let total = 2 * extent;
                    let done = pass * extent + done;
                    let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
                    let _ = tx.send(Event::Progress { label: msg::backup_cart_progress(l), done: done as u64, total: total as u64, kib_s });
                    !self.cancel.load(Ordering::SeqCst)
                })
                .map_err(cancelled)?;
            passes.push(v);
        }
        if backup && passes[0] != passes[1] {
            return Err(msg::reads_differ(l));
        }
        let name = if backup {
            let title = if file_header.title().is_empty() { "megadrive".to_string() } else { sanitize(file_header.title()) };
            file_name(&Some(self.keep_backup(&format!("{title} before flash"), "bin", &passes[0])?))
        } else {
            None
        };

        // 2. Erase and program. From here on it cannot be cancelled.
        let report = md.kit.program(&plan, &image, l, tx).map_err(|e| msg::old_rom_in(l, &e, name.as_deref()))?;

        // 3. Read everything back.
        let mut want = image.clone();
        want.resize(extent, 0xFF);
        let mut first_read = true;
        let read = || {
            let mut v = Vec::with_capacity(extent);
            let shown = std::mem::take(&mut first_read);
            md.kit
                .programmer()
                .dump_rom(extent, &mut v, &mut |done| {
                    if shown {
                        let _ = tx.send(Event::Progress { label: msg::verifying(l), done: done as u64, total: extent as u64, kib_s: 0.0 });
                    }
                    true
                })
                .map_err(|e| e.to_string())?;
            Ok(v)
        };
        match read_back(&want, read)? {
            ReadBack::Same => Ok(match report {
                Some((rewritten, unchanged)) => msg::md_written_ok(l, rewritten, unchanged, name.as_deref()),
                None => msg::md_chip_written_ok(l, name.as_deref()),
            }),
            ReadBack::SameOnReread { first, count } => Ok(msg::written_reread_ok(l, first, count)),
            ReadBack::Differs { first, count, want, got, stable } => Err(msg::written_diff_detail(l, count, first, want, got, stable)),
        }
    }

    /// Reads the "SEGA" header of the inserted cartridge. `None`: no valid Mega Drive header (empty connector, blank
    /// flash cartridge, another system).
    fn md_detect(&self, md: &mut MdSession) -> Result<Option<CartView>, String> {
        let l = self.lang();
        let header = md.kit.programmer().read_header().map_err(|e| e.to_string())?;
        md.header = header.clone().filter(|h| h.is_valid());
        Ok(md.header.as_ref().map(|h| {
            let save = match h.ram {
                Some(r) => format!(
                    "{} {}{}",
                    r.size() / 1024,
                    msg::ko(l),
                    if r.odd_bytes { loc!(l, fr: " (octets impairs)", en: " (odd bytes)", ja: "（奇数バイト）", zh: "（奇数字节）") } else { "" }
                ),
                None => loc!(l, fr: "aucune", en: "none", ja: "なし", zh: "无").into(),
            };
            CartView {
                system: "Mega Drive",
                title: h.title().to_string(),
                code: if h.serial.is_empty() { h.system.clone() } else { h.serial.clone() },
                rom: h.rom_size().map_or("?".into(), size_label),
                save,
                database: Some(format!("{} ({})", h.system, h.region)),
                header_ok: h.is_valid(),
            }
        }))
    }

    fn md_read_rom(&self, md: &mut MdSession, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let h = md.header.clone().ok_or_else(|| msg::no_md_cartridge(l))?;
        let size = h.rom_size().ok_or_else(|| msg::md_unknown_size(l))?;
        std::fs::create_dir_all(&self.out_dir).map_err(|e| e.to_string())?;
        let title = if h.title().is_empty() { "megadrive".to_string() } else { sanitize(h.title()) };
        let (path, file) = create_unique(&self.out_dir, &title, h.extension()).map_err(|e| e.to_string())?;
        let mut out = std::io::BufWriter::new(file);
        let started = Instant::now();
        let label = msg::reading_rom(l, h.title());
        let dump = md.kit.programmer().dump_rom(size, &mut out, &mut |done| {
            let kib_s = done as f32 / 1024.0 / started.elapsed().as_secs_f32().max(0.001);
            let _ = tx.send(Event::Progress { label: label.clone(), done: done as u64, total: size as u64, kib_s });
            !self.cancel.load(Ordering::SeqCst)
        });
        let dump = match dump {
            Ok(d) => d,
            Err(e) => {
                drop(out);
                let _ = std::fs::remove_file(&path);
                return Err(if matches!(e, zerocart_core::Error::Cancelled) { msg::cancelled(l) } else { e.to_string() });
            }
        };
        out.flush().map_err(|e| e.to_string())?;
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(if dump.checksum16 == h.checksum {
            msg::md_rom_read_ok(l, &file, dump.crc32)
        } else {
            // Homebrew and some repros carry a wrong checksum in their header: the CRC32 is the real proof.
            msg::md_rom_read_checksum_differs(l, &file, dump.crc32)
        })
    }

    fn md_read_save(&self, md: &mut MdSession, tx: &Sender<Event>) -> Result<String, String> {
        let l = self.lang();
        let h = md.header.clone().ok_or_else(|| msg::no_md_cartridge(l))?;
        let ram = h.ram.ok_or_else(|| msg::md_no_save_declared(l))?;
        let _ = tx.send(Event::Progress { label: msg::reading_save_progress(l), done: 0, total: ram.size() as u64, kib_s: 0.0 });
        let stream = md.kit.programmer().read_save_stream(ram.size()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.out_dir).map_err(|e| e.to_string())?;
        let title = if h.title().is_empty() { "megadrive".to_string() } else { sanitize(h.title()) };
        // The file keeps the bus's word stream (data on the odd bytes), as the reference client saves it.
        let path = write_unique(&self.out_dir, &unverified_stem(&title), "sav", &stream).map_err(|e| e.to_string())?;
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(msg::unverified_save(l, &file))
    }

    /// Read-only identification of the flash chip (CFI query, identifiers, sectors).
    fn md_analyze(&self, md: &mut MdSession) -> Result<Vec<String>, String> {
        let l = self.lang();
        let mut lines = vec![msg::md_board(l, md.kit.name())];
        lines.extend(md.kit.describe_chip(l, md.upper)?);
        Ok(lines)
    }
}
