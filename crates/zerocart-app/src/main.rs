//! ZeroCart for the CardputerZero; in a window on a desktop with the feature `desktop`.
//!   zerocart-app [--db DIR] [--out DIR] [--lang fr|en|ja|zh] [--png OUT.png --tab info|actions|tools --reader gbflash|chis]
//! `--png` renders a demo frame to a file and exits (no display, no reader): used to check the screens.
mod app;
mod batch;
#[cfg(feature = "desktop")]
mod desktop;
mod jingle;
#[cfg(not(feature = "desktop"))]
mod fb;
#[cfg_attr(feature = "desktop", allow(dead_code))] // the window only uses its signals
mod gh0st;
mod helpsound;
mod readers;
mod input;
mod msg;
mod screenshot;
mod settings;
mod share;
mod worker;

use app::App;
use zerocart_ui::{CartView, ProgressView, ReaderView, Tab, View};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
#[cfg(not(feature = "desktop"))]
use std::time::Instant;
#[cfg(not(feature = "desktop"))]
use input::{KeyRouter, Keypad};
use zerocart_ui::widgets::Painter;
use zerocart_ui::{Canvas, Fonts, Lang, SCREEN_H, SCREEN_W};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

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

/// Test aid: `--png out.png --share devices|none|files|confirm|input|sending|waiting|incoming|receiving` draws a sharing screen.
fn demo_share(which: &str, out: &str, lang: Lang, fonts: &Fonts) -> Result<(), String> {
    use zerocart_ui::share_screen::{render_share, ShareBody, ShareRow};
    let mut canvas = Canvas::new(SCREEN_W, SCREEN_H, 0);
    let mut p = Painter { canvas: &mut canvas, fonts };
    let rows = vec![
        ShareRow { name: "Pixel 8".into(), detail: "192.168.1.20  Pixel 8".into() },
        ShareRow { name: "Portable de Laurent".into(), detail: "192.168.1.21  desktop".into() },
    ];
    let pr = zerocart_ui::ProgressView { label: "MEGA PANG.bin".into(), done: 600 * 1024, total: 1024 * 1024, kib_s: 0.0 };
    let files: Vec<String> = ["MEGA PANG.bin  (1.0 Mo)", "Mr. Driller 2.gba  (4.0 Mo)", "backups/Mr. Driller 2 (non vérifiée).sav  (32 Ko)"].iter().map(|s| s.to_string()).collect();
    let confirm = vec!["Envoyer ce fichier à Pixel 8 ?".to_string(), "MEGA PANG.bin (1.0 Mo)".to_string(), "Le fichier quitte l'appareil et passe par le réseau local.".to_string()];
    let incoming = vec!["Pixel 8 veut vous envoyer :".to_string(), "rom.gba (4.0 Mo)".to_string(), "Enregistré dans ~/zerocart.".to_string()];
    let none: &[ShareRow] = &[];
    let body = match which {
        "none" => ShareBody::Devices { rows: none, selected: 0, discovering: true, port: 53317, receiving: None },
        "receiving" => ShareBody::Devices { rows: &rows, selected: 0, discovering: true, port: 53317, receiving: Some(&pr) },
        "files" => ShareBody::Files { to: "Pixel 8", items: &files, selected: 1 },
        "confirm" => ShareBody::Confirm { lines: &confirm },
        "input" => ShareBody::Input { text: "100.64.0.7", busy: false },
        "sending" => ShareBody::Sending { to: "Pixel 8", progress: &pr, waiting: false },
        "waiting" => ShareBody::Sending { to: "Pixel 8", progress: &pr, waiting: true },
        "incoming" => ShareBody::Incoming { lines: &incoming },
        _ => ShareBody::Devices { rows: &rows, selected: 1, discovering: true, port: 53317, receiving: None },
    };
    render_share(&mut p, lang, "ZeroCart", &body, None);
    screenshot::write_png(std::path::Path::new(out), &canvas.to_rgba(), SCREEN_W as u32, SCREEN_H as u32).map_err(|e| e.to_string())
}

fn demo_png(args: &[String], out: &str, lang: Lang, fonts: &Fonts) -> Result<(), String> {
    if let Some(which) = arg(args, "--share") {
        return demo_share(&which, out, lang, fonts);
    }

    let tab = match arg(args, "--tab").as_deref() {
        Some("actions") => Tab::Actions,
        Some("tools") => Tab::Tools,
        _ => Tab::Info,
    };
    let reader = if arg(args, "--reader").as_deref() == Some("chis") {
        ReaderView { name: "Chisflash".into(), firmware: String::new(), voltage: "" }
    } else {
        ReaderView { name: "GBFlash".into(), firmware: "v1.3 L15".into(), voltage: "3.3V" }
    };
    let cart = CartView {
        system: "GBA", title: "MR. DRILLER2".into(), code: "AGB-AD2P".into(), rom: "4 MiB".into(),
        save: "256K SRAM/FRAM (32 KiB)".into(), database: Some("Mr. Driller 2 (Europe)".into()), header_ok: true,
    };
    let progress = args.iter().any(|a| a == "--progress").then(|| ProgressView {
        label: "Lecture ROM : MR. DRILLER2".into(), done: 2 << 20, total: 4 << 20, kib_s: 164.0,
    });
    let mut canvas = Canvas::new(SCREEN_W, SCREEN_H, 0);
    let mut p = Painter { canvas: &mut canvas, fonts };
    // `--help-at SECONDS`: the help demo at that instant
    if let Some(t) = arg(args, "--help-at").and_then(|s| s.parse().ok()) {
        zerocart_ui::demo::render(&mut p, lang, t);
        return screenshot::write_png(std::path::Path::new(out), &canvas.to_rgba(), SCREEN_W as u32, SCREEN_H as u32)
            .map_err(|e| e.to_string());
    }
    // the start screens
    {
        use zerocart_ui::screens::{self, ReaderRow};
        use zerocart_ui::System;
        let sel: usize = arg(args, "--select").and_then(|s| s.parse().ok()).unwrap_or(0);
        let rows = vec![
            ReaderRow { name: "GBxCart RW / GBFlash".into(), detail: "/dev/ttyUSB0".into(), present: true },
            ReaderRow { name: "Chisflash".into(), detail: "USB 0483:0721".into(), present: false },
        ];
        let done = match arg(args, "--screen").as_deref() {
            Some("splash") => { screens::render_splash(&mut p, lang, env!("CARGO_PKG_VERSION")); true }
            Some("system") => { screens::render_system(&mut p, lang, sel, None); true }
            Some("readers") => { screens::render_readers(&mut p, lang, System::Gba, &rows, sel, false, None); true }
            Some("readers-none") => { screens::render_readers(&mut p, lang, System::Gb, &[rows[0].clone_absent(), rows[1].clone_absent()], 0, false, None); true }
            Some("placeholder") => {
                screens::render_placeholder(&mut p, lang, System::MegaDrive, &["Mega Drive : bientôt dans l'application", "Le MD Flasher répond.", "Utilisez zerocart-md en ligne de commande."]);
                true
            }
            Some(b) if b.starts_with("batch") => {
                use zerocart_ui::batch_screen::{render_batch, BatchPhase, BatchView};
                let phase = match b {
                    "batch-pick" => BatchPhase::Pick,
                    "batch-flash" => BatchPhase::Flashing,
                    "batch-done" => BatchPhase::Eject { ok: true },
                    "batch-fail" => BatchPhase::Eject { ok: false },
                    _ => BatchPhase::Insert,
                };
                let files = vec!["Vampire Killer.gba  (2048 KiB)".to_string(), "Mr. Driller 2.gba  (4096 KiB)".to_string()];
                let pr = ProgressView { label: "Écriture GBA".into(), done: 3 << 20, total: 4 << 20, kib_s: 52.0 };
                let t_ms = arg(args, "--t").and_then(|s| s.parse().ok()).unwrap_or(1500);
                render_batch(&mut p, &BatchView {
                    lang, phase, files: &files, selected: sel, file: "Vampire Killer.gba", ok: 11, failed: 1, last_secs: Some(94),
                    progress: Some(&pr), message: (phase == BatchPhase::Eject { ok: false }).then_some(("Vérif : 12 octet(s) faux, 1er en 0x1A2B3C (attendu 4E, lu 4F) ; 2e lecture différente : contact ?", true)), t_ms,
                });
                true
            }
            _ => false,
        };
        if done {
            return screenshot::write_png(std::path::Path::new(out), &canvas.to_rgba(), SCREEN_W as u32, SCREEN_H as u32)
                .map_err(|e| e.to_string());
        }
    }
    let items = vec!["REPUGNANTBOUNTY.gb  (4096 Ko)".to_string(), "Mr. Driller 2.gb  (4096 Ko)".to_string(), "test.gbc  (1024 Ko)".to_string()];
    let lines = vec![
        "ATTENTION : la ROM de la cartouche va être effacée".to_string(),
        "Écrire : REPUGNANTBOUNTY.gb".to_string(),
        "L'ancienne ROM est d'abord sauvegardée dans le dossier backups. Ne pas débrancher pendant l'écriture.".to_string(),
    ];
    let sitems: Vec<String> = zerocart_core::savetype::UserSave::ALL.iter().map(|u| msg::save_type_choice(lang, *u)).collect();
    let overlay = match arg(args, "--overlay").as_deref() {
        Some("picker") => Some(zerocart_ui::Overlay::Picker { title: "ROM à écrire sur la cartouche :", items: &items, selected: 1 }),
        Some("savetype") => Some(zerocart_ui::Overlay::Picker { title: msg::pick_save_type_title(lang), items: &sitems, selected: 0 }),
        Some("confirm") => Some(zerocart_ui::Overlay::Confirm { lines: &lines, raster: arg(args, "--raster").and_then(|n| n.parse().ok()), skippable: true }),
        _ => None,
    };
    let analysis: Vec<String> = [
        "Mode : GBA, 3,3 V",
        "Réponse [ AAA/A9] C1 00 CB 22 00 00 08 00",
        "Aucun profil exact. Profil probable :",
        "  Generic Flash Cartridge (AAA/A9)",
        "CFI : 8 Mo, 2.7 à 3.6 V",
        "Écriture par tampon : non",
        "Secteurs : 8 × 8 Ko + 127 × 64 Ko",
        "!Lignes de données croisées : D0↔D1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let with_analysis = arg(args, "--analysis").is_some();
    zerocart_ui::render(&mut p, &View {
        overlay, lang, tab, reader: Some(&reader), cart: Some(&cart), scanning: false, action_sel: 1,
        progress: progress.as_ref(), banner: None,
        analysis: with_analysis.then_some(analysis.as_slice()),
        analysis_scroll: arg(args, "--scroll").and_then(|s| s.parse().ok()).unwrap_or(0),
        analysing: false,
    });
    screenshot::write_png(std::path::Path::new(out), &canvas.to_rgba(), SCREEN_W as u32, SCREEN_H as u32)
        .map_err(|e| e.to_string())
}

/// A startup failure: printed, and also written to `~/.config/zerocart/error.log` because APPLaunch shows nobody the
/// standard error of an app that quits at once. The file holds the last failure only (it is rewritten each time).
fn fatal(msg: &str) -> ! {
    eprintln!("zerocart: {msg}");
    if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home).join(".config/zerocart");
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("error.log"), format!("{when} (unix time) zerocart {}: {msg}\n", env!("CARGO_PKG_VERSION"))));
    }
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let lang = settings::initial_lang(arg(&args, "--lang").as_deref());
    let fonts = match Fonts::load(lang) {
        Ok(f) => f,
        Err(e) => fatal(&e),
    };
    if let Some(out) = arg(&args, "--png") {
        if let Err(e) = demo_png(&args, &out, lang, &fonts) {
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
    };
    gh0st::catch_signals();
    let handle = std::thread::spawn(move || worker.run(cmd_rx, ev_tx));
    let mut app = App::new(lang, cmd_tx.clone(), cancel.clone(), out_dir);
    app.lang_cell = Some(lang_cell);
    if args.iter().any(|a| a == "--no-sound") {
        app.mute();
    }
    // Test aid: `--reader gbx|chis|krikzz|mddumper --system gb|gbc|gba|md` skips the start screens.
    if let (Some(r), Some(sy)) = (arg(&args, "--reader"), arg(&args, "--system")) {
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
    // Test aid: `--press Right,Enter` sends these keys once the first detection has finished.
    let mut script: Vec<input::Key> = arg(&args, "--press")
        .map(|s| s.split(',').filter_map(parse_key).collect())
        .unwrap_or_default();
    script.reverse();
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
        if !app.busy() && !script.is_empty() {
            let k = script.pop().unwrap();
            app.on_routed(input::Routed::Down(k));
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
        while let Ok(e) = ev_rx.try_recv() {
            app.on_event(e);
        }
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
