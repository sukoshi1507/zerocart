//! ZeroCart for the CardputerZero; in a window on a desktop with the feature `desktop`.
//! `zerocart-app --help` lists the options.
mod app;
mod batch;
#[cfg(feature = "demo")]
mod demo;
#[cfg(feature = "desktop")]
mod desktop;
mod jingle;
#[cfg(not(feature = "desktop"))]
mod fb;
mod gh0st;
mod helpsound;
mod readers;
mod input;
mod msg;
#[cfg(feature = "demo")]
mod screenshot;
mod settings;
mod share;
mod worker;
#[cfg(test)]
mod version_tests;

use app::App;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
#[cfg(not(feature = "desktop"))]
use std::time::Instant;
#[cfg(not(feature = "desktop"))]
use input::{KeyRouter, Keypad};
#[cfg(not(feature = "desktop"))]
use zerocart_ui::widgets::Painter;
use zerocart_ui::Fonts;
#[cfg(not(feature = "desktop"))]
use zerocart_ui::{Canvas, SCREEN_H, SCREEN_W};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

#[cfg(feature = "demo")]
fn parse_key(s: &str) -> Option<input::Key> {
    use input::Key;
    Some(match s {
        "Right" => Key::Right,
        "Left" => Key::Left,
        "Up" => Key::Up,
        "Down" => Key::Down,
        "Enter" => Key::Enter,
        "Esc" => Key::Esc,
        c if c.chars().count() == 1 => Key::Char(c.chars().next()?),
        _ => return None,
    })
}

fn find_db(args: &[String]) -> PathBuf {
    if let Some(a) = arg(args, "--db") {
        return a.into();
    }
    zerocart_core::configs_dir()
}

const USAGE: &str = "usage: zerocart-app [--db DIR] [--out DIR] [--lang fr|en|ja|zh] [--no-sound] [--help]";

/// Options of the builds with the feature `demo`.
const DEMO_OPTIONS: [&str; 6] = ["--png", "--press", "--exit-after-idle", "--reader", "--system", "--help-at"];

const DEMO_USAGE: &str = "test aids (feature demo):
  --reader gbx|chis|krikzz|mddumper --system gb|gbc|gba|md   skip the start screens
  --press Right,Enter,y        send these keys, each when the previous command is over
  --exit-after-idle            quit once a transfer is over
  --png OUT.png                draw one frame with made-up data and exit, with:
      --screen splash|system|readers|readers-none|placeholder|batch-pick|batch-flash|batch-done|batch-fail|batch-insert
      --tab info|actions|tools   --reader chis   --select N   --progress   --analysis   --scroll N
      --overlay picker|savetype|confirm [--raster N]   --help-at SECONDS
      --share devices|none|files|confirm|input|sending|waiting|incoming|receiving";

/// What happened, printed and written to `~/.config/zerocart/error.log` because nobody sees the standard error of an
/// app started by APPLaunch. The file holds the last failure only (it is rewritten each time).
pub(crate) fn log_error(msg: &str) {
    eprintln!("zerocart: {msg}");
    if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home).join(".config/zerocart");
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("error.log"), format!("{when} (unix time) zerocart {}: {msg}\n", env!("CARGO_PKG_VERSION"))));
    }
}

/// A startup failure.
fn fatal(msg: &str) -> ! {
    log_error(msg);
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}\n{DEMO_USAGE}");
        return;
    }
    if !cfg!(feature = "demo") {
        if let Some(a) = args.iter().find(|a| DEMO_OPTIONS.contains(&a.as_str())) {
            eprintln!("zerocart: {a} needs a build with --features demo\n{USAGE}");
            std::process::exit(2);
        }
    }
    // a panic is reported on screen by whoever catches it; its cause is kept in the log
    std::panic::set_hook(Box::new(|p| log_error(&p.to_string())));
    let lang = settings::initial_lang(arg(&args, "--lang").as_deref());
    let fonts = match Fonts::load(lang) {
        Ok(f) => f,
        Err(e) => fatal(&e),
    };
    #[cfg(feature = "demo")]
    if let Some(out) = arg(&args, "--png") {
        if let Err(e) = demo::demo_png(&args, &out, lang, &fonts) {
            eprintln!("zerocart: {e}");
            std::process::exit(1);
        }
        return;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into()));
    let out_dir = arg(&args, "--out").map(PathBuf::from).unwrap_or_else(|| home.join("zerocart"));
    let cancel = Arc::new(AtomicBool::new(false));
    let (cmd_tx, cmd_rx) = channel();
    let (ev_tx, ev_rx) = channel();
    let lang_cell = Arc::new(AtomicU8::new(lang.index()));
    let worker = worker::Worker {
        lang: lang_cell.clone(),
        cancel: cancel.clone(),
        out_dir: out_dir.clone(),
        db_dir: find_db(&args),
        opener: Box::new(worker::Usb),
    };
    gh0st::catch_signals();
    let handle = std::thread::spawn(move || worker.run(cmd_rx, ev_tx));
    let mut app = App::new(lang, cmd_tx.clone(), cancel.clone(), out_dir);
    app.lang_cell = Some(lang_cell);
    if args.iter().any(|a| a == "--no-sound") {
        app.mute();
    }
    #[cfg(feature = "demo")]
    start_from_options(&args, &mut app);
    #[cfg(feature = "demo")]
    let script = scripted_keys(&args);
    #[cfg(not(feature = "demo"))]
    let script = Vec::new();
    #[cfg(feature = "desktop")]
    if let Err(e) = desktop::run(app, ev_rx, fonts, script) {
        fatal(&e);
    }
    #[cfg(not(feature = "desktop"))]
    run_panel(&args, app, ev_rx, fonts, script);
    // a window can be closed at any time, the device quits only from an idle screen or when told to
    if cfg!(feature = "desktop") || gh0st::quit_requested() {
        // Stops a transfer that can still be stopped, so that the worker reaches `Quit` before SIGKILL.
        cancel.store(true, Ordering::SeqCst);
    }
    let _ = cmd_tx.send(worker::Cmd::Quit);
    let _ = handle.join(); // powers the cartridge off before leaving
}

/// `--reader gbx|chis|krikzz|mddumper --system gb|gbc|gba|md` skips the start screens.
#[cfg(feature = "demo")]
fn start_from_options(args: &[String], app: &mut App) {
    if let (Some(r), Some(sy)) = (arg(args, "--reader"), arg(args, "--system")) {
        let kind = match r.as_str() {
            "gbx" | "gbflash" => zerocart_core::ReaderKind::GbxCart,
            "chis" | "chisflash" => zerocart_core::ReaderKind::Chisflash,
            "krikzz" | "md" => zerocart_core::ReaderKind::KrikzzMd,
            "mddumper" => zerocart_core::ReaderKind::MdDumper,
            other => {
                eprintln!("zerocart: unknown --reader '{other}' (gbx, chis, krikzz, mddumper)");
                std::process::exit(2);
            }
        };
        let system = match sy.as_str() {
            "gb" => zerocart_ui::System::Gb,
            "gbc" => zerocart_ui::System::Gbc,
            "gba" => zerocart_ui::System::Gba,
            "md" => zerocart_ui::System::MegaDrive,
            other => {
                eprintln!("zerocart: unknown --system '{other}' (gb, gbc, gba, md)");
                std::process::exit(2);
            }
        };
        app.start_with(kind, system);
    }
}

/// `--press Right,Enter` sends these keys; the last one first in the list returned.
#[cfg(feature = "demo")]
fn scripted_keys(args: &[String]) -> Vec<input::Key> {
    let mut script: Vec<input::Key> = arg(args, "--press").map(|s| s.split(',').filter_map(parse_key).collect()).unwrap_or_default();
    script.reverse();
    script
}

/// Takes what the worker reported.
#[cfg(not(feature = "desktop"))]
fn drain(events: &std::sync::mpsc::Receiver<worker::Event>, app: &mut App) {
    use std::sync::mpsc::TryRecvError;
    loop {
        match events.try_recv() {
            Ok(e) => app.on_event(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => return app.worker_lost(),
        }
    }
}

/// The CardputerZero: its framebuffer and its keyboard.
#[cfg(not(feature = "desktop"))]
fn run_panel(
    args: &[String],
    mut app: App,
    ev_rx: std::sync::mpsc::Receiver<worker::Event>,
    mut fonts: Fonts,
    mut script: Vec<input::Key>,
) {
    let framebuffer = match fb::Framebuffer::open(SCREEN_W as usize, SCREEN_H as usize) {
        Ok(f) => f,
        Err(e) => fatal(&e.to_string()),
    };
    let mut keypads = Keypad::discover();
    let mut router = KeyRouter::default();
    let mut canvas = Canvas::new(SCREEN_W, SCREEN_H, 0);
    let exit_when_done = args.iter().any(|a| a == "--exit-after-idle");
    let mut transfer_seen = false;
    let mut shell = gh0st::Shell::new(Instant::now());
    let mut music = helpsound::HelpSound::default();
    while !app.want_quit && !gh0st::quit_requested() {
        let now = Instant::now();
        if shell.follow(now, &mut keypads, &mut router, Keypad::discover) == Some(gh0st::Change::Resume) {
            framebuffer.invalidate();
        }
        app.tick(now);
        if !app.busy() {
            if let Some(k) = script.pop() {
                app.on_routed(input::Routed::Down(k));
            }
        }
        transfer_seen |= app.progress.is_some();
        shell.link.awake(app.busy() || app.progress.is_some() || app.help_time(now).is_some());
        if exit_when_done && transfer_seen && app.progress.is_none() && app.banner.is_some() {
            if let Some((m, e)) = &app.banner {
                eprintln!("zerocart: {} {m}", if *e { "ERROR" } else { "OK" });
            }
            break;
        }
        for kp in &mut keypads {
            for ev in kp.poll() {
                shell.touch(now);
                for r in router.on_event(ev, now) {
                    app.on_routed(r);
                }
            }
        }
        drain(&ev_rx, &mut app);
        music.follow(&app, shell.behind);
        if !fonts.serves(app.lang) {
            // Simplified Chinese uses another face of the collection than the other three languages
            if let Ok(f) = Fonts::load(app.lang) {
                fonts = f;
            }
        }
        if shell.frame(app.take_dirty(), now) {
            let mut p = Painter { canvas: &mut canvas, fonts: &fonts };
            app.render(&mut p);
            if let Err(e) = framebuffer.present(&canvas) {
                eprintln!("zerocart: framebuffer: {e}");
            }
        }
        shell.sleep(keypads.iter().map(Keypad::fd), now);
    }
}
