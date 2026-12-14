//! The worker from the outside: commands in, events out, with simulated readers behind the [`Opener`].
use super::gb::{Dev, FlashProgress, GbDevice};
use super::md::{FlashPlan, MdDevice};
use super::*;
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;
use zerocart_core::krikzz::{FlashGeometry, MdDump};
use zerocart_core::mapper::DmgMapper;
use zerocart_core::megadrive::{parse_header, MdHeader, MdProgrammer};
use zerocart_core::{CartMode, CartReader, DumpSums, Error, ReaderInfo, HEADER_LEN};
use zerocart_flashchips::agb::AgbReport;
use zerocart_flashchips::program::FlashReport;
use zerocart_flashchips::{FlashBus, FlashError, Profile};

/// What the simulated hardware does, and what was done to it.
#[derive(Default)]
struct Hw {
    /// The successive reads of the save RAM; the last one repeats.
    saves: Vec<Vec<u8>>,
    save_reads: usize,
    can_power_cycle: bool,
    /// The ROM read panics (a bug somewhere below).
    panic_on_rom: bool,
    /// The user presses Esc while the ROM is being read.
    cancel_on_dump: Option<Arc<AtomicBool>>,
    /// Mega Drive: what each dump returns (the last one repeats), how often the chip was programmed, whether it answers.
    md_dumps: Vec<Vec<u8>>,
    md_dump_reads: usize,
    md_programmed: usize,
    md_no_chip: bool,
}

type Shared = Arc<Mutex<Hw>>;

fn pick(list: &[Vec<u8>], n: &mut usize) -> Vec<u8> {
    let v = list[(*n).min(list.len() - 1)].clone();
    *n += 1;
    v
}

/// A Game Boy cartridge with an MBC5, 32 KiB of ROM and 8 KiB of save RAM.
fn gb_header() -> Vec<u8> {
    let mut h = vec![0u8; HEADER_LEN];
    h[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
    h[0x134..0x138].copy_from_slice(b"TEST");
    h[0x147] = 0x1B;
    h[0x149] = 0x02;
    let logo = [
        0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C, 0x00, 0x0D, 0x00, 0x08, 0x11, 0x1F, 0x88, 0x89, 0x00, 0x0E,
        0xDC, 0xCC, 0x6E, 0xE6, 0xDD, 0xDD, 0xD9, 0x99, 0xBB, 0xBB, 0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC, 0xDD, 0xDC, 0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
    ];
    h[0x104..0x134].copy_from_slice(&logo);
    h[0x14D] = h[0x134..=0x14C].iter().fold(0u8, |a, &b| a.wrapping_sub(b).wrapping_sub(1));
    h
}

struct FakeGb(Shared);

impl CartReader for FakeGb {
    fn kind(&self) -> ReaderKind {
        ReaderKind::GbxCart
    }
    fn info(&self, _: CartMode) -> ReaderInfo {
        ReaderInfo { name: "Fake".into(), firmware: String::new(), voltage: "" }
    }
    fn read_header(&mut self, _: CartMode) -> zerocart_core::Result<Vec<u8>> {
        Ok(gb_header())
    }
    fn read_agb_rom(&mut self, _: u32, len: usize) -> zerocart_core::Result<Vec<u8>> {
        Ok(vec![0; len])
    }
    fn dump_dmg_rom(&mut self, _: DmgMapper, size: usize, out: &mut dyn std::io::Write, progress: &mut dyn FnMut(usize) -> bool) -> zerocart_core::Result<DumpSums> {
        let hw = self.0.lock().unwrap();
        assert!(!hw.panic_on_rom, "simulated bug");
        if let Some(c) = &hw.cancel_on_dump {
            c.store(true, Ordering::SeqCst);
        }
        out.write_all(&vec![0; size / 2])?;
        if !progress(size / 2) {
            return Err(Error::Cancelled);
        }
        out.write_all(&vec![0; size - size / 2])?;
        Ok(DumpSums { crc32: 0, checksum16: 0 })
    }
    fn read_dmg_ram(&mut self, _: DmgMapper, _: usize, _: &mut dyn FnMut(usize) -> bool) -> zerocart_core::Result<Vec<u8>> {
        let mut hw = self.0.lock().unwrap();
        let mut n = hw.save_reads;
        let data = pick(&hw.saves, &mut n);
        hw.save_reads = n;
        Ok(data)
    }
    fn write_dmg_ram(&mut self, _: DmgMapper, data: &[u8], _: &mut dyn FnMut(usize) -> bool) -> zerocart_core::Result<()> {
        let mut hw = self.0.lock().unwrap();
        hw.saves = vec![data.to_vec()];
        Ok(())
    }
    fn read_agb_sram(&mut self, _: u32, len: usize) -> zerocart_core::Result<Vec<u8>> {
        Ok(vec![0; len])
    }
    fn write_agb_sram(&mut self, _: &[u8], _: &mut dyn FnMut(usize) -> bool) -> zerocart_core::Result<()> {
        Ok(())
    }
    fn can_power_cycle(&self) -> bool {
        self.0.lock().unwrap().can_power_cycle
    }
    fn power_cycle(&mut self, _: Duration) -> zerocart_core::Result<bool> {
        Ok(self.0.lock().unwrap().can_power_cycle)
    }
    fn close(&mut self) -> zerocart_core::Result<()> {
        Ok(())
    }
}

/// No flash chip behind the connector: every read gives the same bytes.
struct NoChip;

impl FlashBus for NoChip {
    fn write_cmds(&mut self, _: &[(u32, u16)]) -> Result<(), String> {
        Ok(())
    }
    fn read(&mut self, _: u32, len: usize) -> Result<Vec<u8>, String> {
        Ok(vec![0xFF; len])
    }
    fn set_we_pin(&mut self, _: u8) -> Result<(), String> {
        Ok(())
    }
}

struct FakeDev(FakeGb, NoChip);

impl GbDevice for FakeDev {
    fn r(&mut self) -> &mut dyn CartReader {
        &mut self.0
    }
    fn bus(&mut self) -> &mut dyn FlashBus {
        &mut self.1
    }
    fn agb_bus(&mut self) -> Box<dyn FlashBus + '_> {
        Box::new(NoChip)
    }
    fn read_chip(&mut self, _: u32, len: usize) -> zerocart_core::Result<Vec<u8>> {
        Ok(vec![0xFF; len])
    }
    fn flash_gb(&mut self, _: &Profile, _: &[(u64, u32)], _: &[u8], _: FlashProgress) -> Result<FlashReport, FlashError> {
        unreachable!("no chip is ever detected")
    }
    fn flash_agb(&mut self, _: &Profile, _: &[u8], _: FlashProgress) -> Result<AgbReport, FlashError> {
        unreachable!("no chip is ever detected")
    }
    fn sets_voltage(&self) -> bool {
        true
    }
}

/// A Mega Drive ROM of 64 KiB named TEST, with 8 KiB of save RAM.
fn md_image() -> Vec<u8> {
    let mut b = vec![0u8; 0x10000];
    b[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    b[0x150..0x180].fill(b' ');
    b[0x150..0x154].copy_from_slice(b"TEST");
    b[0x1A4..0x1A8].copy_from_slice(&0xFFFFu32.to_be_bytes());
    b[0x1B0..0x1B4].copy_from_slice(&[b'R', b'A', 0xF8, 0x20]);
    b[0x1B4..0x1B8].copy_from_slice(&0x200001u32.to_be_bytes());
    b[0x1B8..0x1BC].copy_from_slice(&0x203FFFu32.to_be_bytes());
    b
}

struct FakeMd(Shared);

impl MdProgrammer for FakeMd {
    fn read_header(&mut self) -> zerocart_core::Result<Option<MdHeader>> {
        Ok(parse_header(&md_image()))
    }
    fn dump_rom(&mut self, size: usize, out: &mut dyn std::io::Write, progress: &mut dyn FnMut(usize) -> bool) -> zerocart_core::Result<MdDump> {
        let data = {
            let mut hw = self.0.lock().unwrap();
            if let Some(c) = &hw.cancel_on_dump {
                c.store(true, Ordering::SeqCst);
            }
            let mut n = hw.md_dump_reads;
            let data = pick(&hw.md_dumps, &mut n);
            hw.md_dump_reads = n;
            data
        };
        if !progress(size / 2) {
            return Err(Error::Cancelled);
        }
        out.write_all(&data[..size])?;
        Ok(MdDump { crc32: 0, checksum16: 0 })
    }
    fn read_save_stream(&mut self, save_bytes: usize) -> zerocart_core::Result<Vec<u8>> {
        Ok(vec![0xFF; 2 * save_bytes])
    }
    fn write_save_stream(&mut self, _: &[u8]) -> zerocart_core::Result<()> {
        Ok(())
    }
    fn ram_present(&mut self) -> zerocart_core::Result<bool> {
        Ok(true)
    }
}

impl MdDevice for FakeMd {
    fn programmer(&mut self) -> &mut dyn MdProgrammer {
        self
    }
    fn name(&self) -> &'static str {
        "Fake MD"
    }
    fn chip_answers(&mut self) -> zerocart_core::Result<bool> {
        Ok(!self.0.lock().unwrap().md_no_chip)
    }
    fn plan(&mut self, len: usize, _: Lang, _: &mut Option<bool>, _: &Sender<Event>) -> Result<(FlashPlan, usize), String> {
        let geometry = FlashGeometry { command_set: 2, size_bytes: 4 << 20, buffer_bytes: 0, sectors: vec![(0, 0x10000)] };
        Ok((FlashPlan::Sectors(geometry), len))
    }
    fn program(&mut self, _: &FlashPlan, _: &[u8], _: Lang, _: &Sender<Event>) -> Result<Option<(usize, usize)>, String> {
        self.0.lock().unwrap().md_programmed += 1;
        Ok(Some((1, 0)))
    }
    fn describe_chip(&mut self, _: Lang, _: Option<bool>) -> Result<Vec<String>, String> {
        Ok(vec!["a chip".into()])
    }
}

struct Fake(Shared);

impl Opener for Fake {
    fn gb(&self, _: ReaderKind, _: Lang) -> Result<Dev, String> {
        Ok(Box::new(FakeDev(FakeGb(self.0.clone()), NoChip)))
    }
    fn md(&self, _: ReaderKind, _: Lang) -> Result<Box<dyn MdDevice>, String> {
        Ok(Box::new(FakeMd(self.0.clone())))
    }
}

struct Rig {
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
    hw: Shared,
    cancel: Arc<AtomicBool>,
    dir: tempfile::TempDir,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Rig {
    fn new(hw: Hw) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let hw = Arc::new(Mutex::new(hw));
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            lang: Arc::new(std::sync::atomic::AtomicU8::new(Lang::En.index())),
            cancel: cancel.clone(),
            out_dir: dir.path().to_path_buf(),
            db_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs"),
            opener: Box::new(Fake(hw.clone())),
        };
        let (tx, commands) = channel();
        let (events, rx) = channel();
        let thread = std::thread::spawn(move || worker.run(commands, events));
        Rig { tx, rx, hw, cancel, dir, thread: Some(thread) }
    }

    /// Sends a command and returns what it reported, without the progress.
    fn run(&self, cmd: Cmd) -> Vec<Event> {
        self.tx.send(cmd).unwrap();
        let mut events = Vec::new();
        loop {
            match self.rx.recv_timeout(Duration::from_secs(20)).expect("the worker answers") {
                Event::Idle => return events,
                Event::Progress { .. } => {}
                e => events.push(e),
            }
        }
    }

    /// The reader connected and the cartridge read.
    fn start(&self, kind: ReaderKind) {
        assert!(matches!(self.run(Cmd::Connect(kind))[..], [Event::Connected(Ok(_))]));
        assert!(matches!(self.run(Cmd::Detect { dmg: true })[..], [Event::Detected(Ok((_, Some(_))))]));
    }

    fn files(&self, sub: &str) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(self.dir.path().join(sub))
            .map(|rd| rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        let _ = self.thread.take().map(|t| t.join());
    }
}

fn finished(events: &[Event]) -> &Result<String, String> {
    events.iter().find_map(|e| if let Event::Finished(r) = e { Some(r) } else { None }).unwrap_or_else(|| panic!("no result in {events:?}"))
}

#[test]
fn a_command_that_panics_is_reported_and_the_worker_goes_on() {
    let rig = Rig::new(Hw { panic_on_rom: true, ..Hw::default() });
    rig.start(ReaderKind::GbxCart);
    let events = rig.run(Cmd::ReadRom);
    assert_eq!(finished(&events), &Err(msg::internal_error(Lang::En)));
    // the reader was let go: the next command says so instead of hanging
    assert_eq!(finished(&rig.run(Cmd::ReadRom)), &Err(msg::no_cartridge(Lang::En)));
    rig.start(ReaderKind::GbxCart);
}

#[test]
fn a_cancelled_rom_read_leaves_no_file() {
    let rig = Rig::new(Hw::default());
    rig.start(ReaderKind::GbxCart);
    rig.hw.lock().unwrap().cancel_on_dump = Some(rig.cancel.clone());
    assert_eq!(finished(&rig.run(Cmd::ReadRom)), &Err(msg::cancelled(Lang::En)));
    assert_eq!(rig.files(""), Vec::<String>::new());
}

#[test]
fn two_save_reads_that_differ_are_refused() {
    let rig = Rig::new(Hw { saves: vec![vec![1; 0x2000], vec![2; 0x2000]], ..Hw::default() });
    rig.start(ReaderKind::GbxCart);
    assert_eq!(finished(&rig.run(Cmd::ReadSave)), &Err(msg::save_unstable(Lang::En, 0x2000)));
    assert_eq!(rig.files(""), Vec::<String>::new());
}

#[test]
fn a_save_is_named_in_english_and_says_when_it_could_not_be_verified() {
    for (can_power_cycle, name) in [(false, "TEST (unverified).sav"), (true, "TEST.sav")] {
        let rig = Rig::new(Hw { saves: vec![vec![7; 0x2000]], can_power_cycle, ..Hw::default() });
        rig.start(ReaderKind::GbxCart);
        assert!(finished(&rig.run(Cmd::ReadSave)).is_ok());
        assert_eq!(rig.files(""), vec![name.to_string()]);
    }
}

#[test]
fn writing_a_save_keeps_the_old_one_first() {
    let rig = Rig::new(Hw { saves: vec![vec![1; 0x2000]], can_power_cycle: true, ..Hw::default() });
    rig.start(ReaderKind::GbxCart);
    let new = rig.dir.path().join("new.sav");
    std::fs::write(&new, vec![9; 0x2000]).unwrap();
    let events = rig.run(Cmd::WriteSave(new));
    assert!(finished(&events).is_ok(), "{events:?}");
    assert_eq!(rig.files("backups"), vec!["TEST before write.sav".to_string()]);
    assert_eq!(std::fs::read(rig.dir.path().join("backups/TEST before write.sav")).unwrap(), vec![1; 0x2000]);
}

#[test]
fn a_cartridge_whose_chip_does_not_answer_is_not_touched() {
    let rig = Rig::new(Hw { md_no_chip: true, ..Hw::default() });
    let rom = rig.dir.path().join("game.gb");
    std::fs::write(&rom, gb_header()).unwrap();
    rig.start(ReaderKind::GbxCart);
    let events = rig.run(Cmd::BatchFlash { path: rom.clone(), dmg: true });
    assert!(matches!(&events[..], [Event::BatchSkipped(why)] if *why == msg::batch_no_chip(Lang::En)), "{events:?}");
    rig.start(ReaderKind::MdDumper);
    let events = rig.run(Cmd::BatchFlash { path: rom, dmg: false });
    assert!(matches!(&events[..], [Event::BatchSkipped(why)] if *why == msg::batch_no_chip(Lang::En)), "{events:?}");
    assert_eq!(rig.hw.lock().unwrap().md_programmed, 0);
}

fn md_flash(hw: Hw, cancel_during_backup: bool) -> (Rig, Result<String, String>) {
    let rig = Rig::new(hw);
    let rom = rig.dir.path().join("game.md");
    std::fs::write(&rom, md_image()).unwrap();
    rig.start(ReaderKind::MdDumper);
    if cancel_during_backup {
        rig.hw.lock().unwrap().cancel_on_dump = Some(rig.cancel.clone());
    }
    let result = finished(&rig.run(Cmd::FlashRom(rom, true))).clone();
    (rig, result)
}

#[test]
fn a_flash_backs_up_writes_and_reads_back() {
    let old = vec![0x11; 0x10000];
    let (rig, r) = md_flash(Hw { md_dumps: vec![old.clone(), old.clone(), md_image()], ..Hw::default() }, false);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(rig.hw.lock().unwrap().md_programmed, 1);
    assert_eq!(rig.files("backups"), vec!["TEST before flash.bin".to_string()]);
    assert_eq!(std::fs::read(rig.dir.path().join("backups/TEST before flash.bin")).unwrap(), old);
}

#[test]
fn a_flash_is_refused_when_the_two_backup_reads_differ() {
    let (rig, r) = md_flash(Hw { md_dumps: vec![vec![1; 0x10000], vec![2; 0x10000]], ..Hw::default() }, false);
    assert_eq!(r, Err(msg::reads_differ(Lang::En)));
    assert_eq!(rig.hw.lock().unwrap().md_programmed, 0);
    assert_eq!(rig.files("backups"), Vec::<String>::new());
}

#[test]
fn a_flash_cancelled_during_the_backup_writes_nothing() {
    let (rig, r) = md_flash(Hw { md_dumps: vec![vec![1; 0x10000]], ..Hw::default() }, true);
    assert_eq!(r, Err(msg::cancelled(Lang::En)));
    assert_eq!(rig.hw.lock().unwrap().md_programmed, 0);
}

#[test]
fn a_read_back_that_differs_fails_the_flash() {
    let old = vec![0x11; 0x10000];
    let (_rig, r) = md_flash(Hw { md_dumps: vec![old.clone(), old.clone(), old], ..Hw::default() }, false);
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn a_read_back_is_read_again_before_a_write_is_called_bad() {
    let reads = |list: Vec<Vec<u8>>| {
        let mut list = list.into_iter();
        read_back(&[1, 2, 3], move || Ok(list.next().unwrap())).unwrap()
    };
    assert_eq!(reads(vec![vec![1, 2, 3]]), ReadBack::Same);
    assert_eq!(reads(vec![vec![1, 0, 3], vec![1, 2, 3]]), ReadBack::SameOnReread { first: 1, count: 1 });
    assert_eq!(reads(vec![vec![1, 0, 3], vec![1, 0, 3]]), ReadBack::Differs { first: 1, count: 1, want: 2, got: 0, stable: true });
    assert_eq!(reads(vec![vec![1, 0, 3], vec![9, 2, 3]]), ReadBack::Differs { first: 1, count: 1, want: 2, got: 0, stable: false });
}

#[test]
fn names_are_safe_and_in_english() {
    assert_eq!(sanitize("Mr. Driller 2: (Europe)"), "Mr. Driller 2_ (Europe)");
    assert_eq!(sanitize("../.."), "_");
    assert_eq!(sanitize("  "), "cartridge");
    assert_eq!(unverified_stem("Game"), "Game (unverified)");
}
