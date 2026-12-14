// SPDX-License-Identifier: GPL-3.0-or-later
//! The thread that talks to the reader. LVGL-style rule: the UI thread never blocks on USB; it sends commands
//! and receives events over channels. [`gb`] and [`md`] hold the commands of each family of readers.
mod gb;
mod md;
#[cfg(test)]
mod tests;

use crate::msg;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use zerocart_core::files::write_unique;
use zerocart_core::ReaderKind;
use zerocart_ui::{CartView, Lang, ReaderView};

#[derive(Debug)]
pub enum Cmd {
    /// Opens the reader the user confirmed and checks that it answers (the handshake).
    Connect(zerocart_core::ReaderKind),
    /// Closes the reader and forgets the cartridge.
    Disconnect,
    /// `dmg`: Game Boy mode (5 V). The default, safe mode is GBA (3.3 V).
    Detect { dmg: bool },
    ReadRom,
    ReadSave,
    /// Identify the flash chip of the inserted cartridge and read its CFI data (no erase, no program).
    Analyze,
    /// Game Boy: write the ROM file to the flash chip (the cartridge is backed up first).
    /// The ROM to write and whether to back up what it overwrites first (the user can go without).
    FlashRom(PathBuf, bool),
    /// Game Boy: write the save file to the cartridge RAM (the current save is backed up first, if it is stable).
    WriteSave(PathBuf),
    /// GBA, game absent from the database: the save type the user chose for the next save read or write
    /// (forgotten when the cartridge is looked at again).
    SetSaveType(Option<zerocart_core::savetype::UserSave>),
    /// Serial flash mode: erase, write and verify the ROM on the cartridge, without a backup (the cartridges are
    /// blank), then power it down so that it can be taken out. Answered by `Event::BatchResult`.
    BatchFlash { path: PathBuf, dmg: bool },
    Quit,
}

#[derive(Debug)]
pub enum Event {
    /// The answer to `Connect`: what the top bar shows about the reader, or why it did not answer.
    Connected(Result<ReaderView, String>),
    Detected(Result<(ReaderView, Option<CartView>), String>),
    Progress { label: String, done: u64, total: u64, kib_s: f32 },
    Finished(Result<String, String>),
    /// The lines of a flash chip analysis; a line starting with `!` is a warning.
    Analysis(Result<Vec<String>, String>),
    /// Serial flash mode: the cartridge was not started (no chip answers, wrong cartridge): nothing was touched
    BatchSkipped(String),
    BatchResult(Result<String, String>),
    /// The command is over, whatever it answered: the worker waits for the next one.
    Idle,
}

/// Opens the readers. The application uses the USB bus; the tests hand out simulated readers.
pub trait Opener: Send {
    fn gb(&self, kind: ReaderKind, l: Lang) -> Result<gb::Dev, String>;
    fn md(&self, kind: ReaderKind, l: Lang) -> Result<Box<dyn md::MdDevice>, String>;
}

pub struct Usb;

impl Opener for Usb {
    fn gb(&self, kind: ReaderKind, l: Lang) -> Result<gb::Dev, String> {
        gb::open_usb(kind, l)
    }
    fn md(&self, kind: ReaderKind, l: Lang) -> Result<Box<dyn md::MdDevice>, String> {
        md::open_usb(kind, l)
    }
}

/// The reader in use: each family carries out the commands about its cartridges.
trait Session {
    fn run(&mut self, w: &Worker, cmd: Cmd, tx: &Sender<Event>);
    /// Leaves the cartridge unpowered.
    fn close(&mut self) {}
}

pub struct Worker {
    /// The language of the messages, switched by the user on the start screen.
    pub lang: Arc<std::sync::atomic::AtomicU8>,
    pub cancel: Arc<AtomicBool>,
    pub out_dir: PathBuf,
    pub db_dir: PathBuf,
    pub opener: Box<dyn Opener>,
}

/// The event that reports the failure of `cmd`, for a command that answers.
fn failure(cmd: &Cmd, why: String) -> Option<Event> {
    Some(match cmd {
        Cmd::Connect(_) => Event::Connected(Err(why)),
        Cmd::Detect { .. } => Event::Detected(Err(why)),
        Cmd::Analyze => Event::Analysis(Err(why)),
        Cmd::BatchFlash { .. } => Event::BatchResult(Err(why)),
        Cmd::ReadRom | Cmd::ReadSave | Cmd::FlashRom(..) | Cmd::WriteSave(_) => Event::Finished(Err(why)),
        Cmd::Disconnect | Cmd::SetSaveType(_) | Cmd::Quit => return None,
    })
}

fn no_reader() -> Box<dyn Session> {
    Box::new(gb::GbSession::new(None, None))
}

fn close(session: &mut dyn Session) {
    // a reader that panics while closing must not take the thread with it either
    let _ = catch_unwind(AssertUnwindSafe(|| session.close()));
}

impl Worker {
    fn lang(&self) -> Lang {
        Lang::from_index(self.lang.load(Ordering::SeqCst))
    }

    /// Carries out the commands until `Quit` (or until the application goes). A command that panics is reported as a
    /// failure, the reader is closed and the thread goes on: the screen never waits for a thread that is gone.
    pub fn run(self, rx: Receiver<Cmd>, tx: Sender<Event>) {
        let mut session = no_reader();
        while let Ok(cmd) = rx.recv() {
            self.cancel.store(false, Ordering::SeqCst);
            if matches!(cmd, Cmd::Quit) {
                close(session.as_mut());
                return;
            }
            let on_panic = failure(&cmd, msg::internal_error(self.lang()));
            let done = catch_unwind(AssertUnwindSafe(|| self.command(&mut session, cmd, &tx)));
            if done.is_err() {
                close(session.as_mut());
                session = no_reader();
                if let Some(e) = on_panic {
                    let _ = tx.send(e);
                }
            }
            let _ = tx.send(Event::Idle);
        }
        close(session.as_mut());
    }

    fn command(&self, session: &mut Box<dyn Session>, cmd: Cmd, tx: &Sender<Event>) {
        match cmd {
            Cmd::Connect(kind) => {
                close(session.as_mut());
                *session = no_reader();
                let r = self.connect(kind).map(|(s, view)| {
                    *session = s;
                    view
                });
                let _ = tx.send(Event::Connected(r));
            }
            Cmd::Disconnect => {
                close(session.as_mut());
                *session = no_reader();
            }
            cmd => session.run(self, cmd, tx),
        }
    }

    /// Opens the reader of `kind` and asks it who it is (nothing is read from a cartridge yet).
    fn connect(&self, kind: ReaderKind) -> Result<(Box<dyn Session>, ReaderView), String> {
        let l = self.lang();
        if matches!(kind, ReaderKind::KrikzzMd | ReaderKind::MdDumper) {
            let kit = self.opener.md(kind, l)?;
            let view = kit.view();
            return Ok((Box::new(md::MdSession::new(kit)), view));
        }
        let mut d = self.opener.gb(kind, l)?;
        let info = d.r().info(zerocart_core::CartMode::Agb);
        let view = ReaderView { name: info.name, firmware: info.firmware, voltage: info.voltage };
        Ok((Box::new(gb::GbSession::new(Some(kind), Some(d))), view))
    }

    /// Keeps what is about to be overwritten in a new file of `backups`; returns its path.
    fn keep_backup(&self, stem: &str, ext: &str, data: &[u8]) -> Result<PathBuf, String> {
        let dir = self.out_dir.join("backups");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        write_unique(&dir, stem, ext, data).map_err(|e| e.to_string())
    }
}

fn file_name(path: &Option<PathBuf>) -> Option<String> {
    path.as_ref().map(|p: &PathBuf| Path::file_name(p).unwrap_or_default().to_string_lossy().into_owned())
}

/// What the read back after a write says.
#[derive(Debug, PartialEq, Eq)]
enum ReadBack {
    Same,
    /// The first read differed, the second is right: a bad read, not a bad write.
    SameOnReread { first: usize, count: usize },
    /// `stable`: the second read gave the same wrong bytes (a bad write), else other ones (a bad contact).
    Differs { first: usize, count: usize, want: u8, got: u8, stable: bool },
}

/// Reads the cartridge back and compares it with what was written; a difference is read a second time, because a read
/// can be wrong now and then (seen on hardware) without anything being wrong in the cartridge.
fn read_back(want: &[u8], mut read: impl FnMut() -> Result<Vec<u8>, String>) -> Result<ReadBack, String> {
    let got = read()?;
    if got == want {
        return Ok(ReadBack::Same);
    }
    let first = got.iter().zip(want).position(|(a, w)| a != w).unwrap_or(got.len().min(want.len()));
    let count = got.iter().zip(want).filter(|(a, w)| a != w).count() + got.len().abs_diff(want.len());
    let again = read()?;
    if again == want {
        return Ok(ReadBack::SameOnReread { first, count });
    }
    let byte = |v: &[u8]| v.get(first).copied().unwrap_or(0);
    Ok(ReadBack::Differs { first, count, want: byte(want), got: byte(&got), stable: again == got })
}

/// File name stem of a save whose retention could not be checked (the reader cannot cut the power), so it is not
/// mistaken for a real, verified save.
fn unverified_stem(stem: &str) -> String {
    format!("{stem} (unverified)")
}

fn size_label(bytes: usize) -> String {
    if bytes >= 1 << 20 { format!("{} MiB", bytes >> 20) } else { format!("{} KiB", bytes >> 10) }
}

/// A title as a file name. The names written on the card are in English whatever the language of the screen.
pub fn sanitize(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let t = t.trim().trim_matches('.').to_string();
    if t.is_empty() { "cartridge".into() } else { t }
}
