// SPDX-License-Identifier: GPL-3.0-or-later
//! Test aids, compiled with the feature `demo` only: `--png` renders a frame with made-up data to a file (no display,
//! no reader), to check the screens.
use crate::{arg, msg, screenshot};
use zerocart_ui::widgets::Painter;
use zerocart_ui::{CartView, Canvas, Fonts, Lang, ProgressView, ReaderView, Tab, View, SCREEN_H, SCREEN_W};

/// Test aid: `--png out.png --share devices|none|files|confirm|input|sending|waiting|incoming|receiving` draws a sharing screen.
fn demo_share(which: &str, out: &str, lang: Lang, fonts: &Fonts) -> Result<(), String> {
    use zerocart_ui::share_screen::{render_share, ShareBody, ShareRow};
    let mut canvas = Canvas::new(SCREEN_W, SCREEN_H, 0);
    let mut p = Painter { canvas: &mut canvas, fonts };
    let rows = vec![
        ShareRow { name: "Pixel 8".into(), detail: "192.168.1.20  Pixel 8".into() },
        ShareRow { name: "Laptop".into(), detail: "192.168.1.21  desktop".into() },
    ];
    let pr = zerocart_ui::ProgressView { label: "MEGA PANG.bin".into(), done: 600 * 1024, total: 1024 * 1024, kib_s: 0.0 };
    let files: Vec<String> = ["MEGA PANG.bin  (1.0 Mo)", "Mr. Driller 2.gba  (4.0 Mo)", "backups/Mr. Driller 2 (unverified).sav  (32 Ko)"].iter().map(|s| s.to_string()).collect();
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

pub fn demo_png(args: &[String], out: &str, lang: Lang, fonts: &Fonts) -> Result<(), String> {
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
