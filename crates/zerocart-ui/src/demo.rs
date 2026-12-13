// SPDX-License-Identifier: GPL-3.0-or-later
//! The help, shown as a small demo like in the rest of the ZeroStack: what ZeroCart does, the readers it drives, its
//! keys and the people it owes. Effects, timeline and music come from the family crate `zerostack-cardputer3d`; the
//! scene changes fall on bar lines of its demo track.

use crate::style::*;
use crate::widgets::Painter;
use crate::{Canvas, Lang, SCREEN_H, SCREEN_W};
use zerostack_cardputer3d::chiptune;
use zerostack_cardputer3d::demo::fx::{background, copper, fade, panel, wave_glyphs};
use zerostack_cardputer3d::demo::Timeline;
use zerostack_cardputer3d::{smooth, v3, Camera, Scene, Surface, Xf, V3};

/// Bars of each scene (their total is the length of the track).
const SCENE_BARS: [u32; 5] = [6, 6, 7, 8, 5];
pub const TIMELINE: Timeline = Timeline::new(chiptune::BPM, &SCENE_BARS);
const TITLE: usize = 0;
const WHAT: usize = 1;
const READERS: usize = 2;
const KEYS: usize = 3;
const SCROLL_PX_PER_S: f32 = 55.0;

impl Surface for Canvas {
    fn width(&self) -> i32 {
        self.w
    }
    fn height(&self) -> i32 {
        self.h
    }
    fn set(&mut self, x: i32, y: i32, c: u32) {
        Canvas::set(self, x, y, c)
    }
    fn get(&self, x: i32, y: i32) -> Option<u32> {
        Canvas::get(self, x, y)
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        Canvas::fill_rect(self, x, y, w, h, c)
    }
}

fn title(scene: usize, l: Lang) -> &'static str {
    match scene {
        TITLE => loc!(l, fr: "Le lecteur de cartouches de poche", en: "The pocket cartridge reader", ja: "ポケットの中のカートリッジリーダー", zh: "口袋里的卡带读写器"),
        WHAT => loc!(l, fr: "À QUOI ÇA SERT", en: "WHAT IT DOES", ja: "できること", zh: "能做什么"),
        READERS => loc!(l, fr: "LES LECTEURS", en: "THE READERS", ja: "対応リーダー", zh: "支持的读卡器"),
        KEYS => loc!(l, fr: "LES TOUCHES", en: "THE KEYS", ja: "キー操作", zh: "按键"),
        _ => loc!(l, fr: "MERCI À", en: "THANKS TO", ja: "感謝", zh: "鸣谢"),
    }
}

fn body(scene: usize, l: Lang) -> &'static str {
    match scene {
        TITLE => "",
        WHAT => loc!(l,
            fr: "Game Boy, Color, Advance, Mega Drive\nLire la ROM et la sauvegarde\nRestaurer une sauvegarde\nÉcrire une cartouche flash\nLa ROM d'avant est d'abord mise à l'abri",
            en: "Game Boy, Color, Advance, Mega Drive\nDump the ROM and the save\nRestore a save\nWrite a flash cartridge\nThe old ROM is backed up first",
            ja: "GB・カラー・アドバンス・メガドライブ\nROMとセーブの吸い出し\nセーブの書き戻し\nフラッシュカートへの書き込み\n書き込む前に元のROMを保存",
            zh: "GB、GBC、GBA、Mega Drive\n读取 ROM 和存档\n恢复存档\n写入烧录卡\n写入前先备份原 ROM"),
        READERS => loc!(l,
            fr: "GBxCart RW et GBFlash : Game Boy\nChisflash : Game Boy\nMD Flasher de Krikzz : Mega Drive\nMD Dumper de X-death : Mega Drive\nBranchez, ZeroCart le reconnaît",
            en: "GBxCart RW and GBFlash: Game Boy\nChisflash: Game Boy\nKrikzz MD Flasher: Mega Drive\nX-death MD Dumper: Mega Drive\nPlug it in, ZeroCart finds it",
            ja: "GBxCart RW・GBFlash：ゲームボーイ\nChisflash：ゲームボーイ\nKrikzz MD Flasher：メガドライブ\nX-death MD Dumper：メガドライブ\n接続するだけで認識",
            zh: "GBxCart RW、GBFlash：Game Boy\nChisflash：Game Boy\nKrikzz MD Flasher：Mega Drive\nX-death MD Dumper：Mega Drive\n插上即可识别"),
        KEYS => loc!(l,
            fr: "F Z X C ou flèches : se déplacer\nEntrée : valider   Esc : retour\nTab : onglet suivant   R : relire\nI : flasher en série   S : partager\nL : langue   H : cette aide",
            en: "F Z X C or arrows: move\nEnter: ok   Esc: back\nTab: next tab   R: read again\nI: batch flashing   S: share\nL: language   H: this help",
            ja: "F Z X C / 矢印：移動\nEnter：決定   Esc：戻る\nTab：次のタブ   R：再読込\nI：連続書き込み   S：共有\nL：言語   H：このヘルプ",
            zh: "F Z X C 或方向键：移动\nEnter：确定   Esc：返回\nTab：下一页   R：重新读取\nI：批量写入   S：分享\nL：语言   H：本帮助"),
        _ => loc!(l,
            fr: "Lesserkuma : FlashGBX, le protocole\nKrikzz : le MD Flasher\nX-death : le MD Dumper\nLa ZeroStack",
            en: "Lesserkuma: FlashGBX, the protocol\nKrikzz: the MD Flasher\nX-death: the MD Dumper\nThe ZeroStack",
            ja: "Lesserkuma：FlashGBXのプロトコル\nKrikzz：MD Flasher\nX-death：MD Dumper\nZeroStack",
            zh: "Lesserkuma：FlashGBX 与协议\nKrikzz：MD Flasher\nX-death：MD Dumper\nZeroStack"),
    }
}

fn scroller(l: Lang) -> &'static str {
    loc!(l,
        fr: "*** ZEROCART sur CardputerZero ... sauvez vos vieilles sauvegardes avant que la pile ne lâche ... salut à la ZeroStack ... logiciel libre GPL-3.0 ... tout est dessiné et synthétisé par le code ... ***",
        en: "*** ZEROCART on CardputerZero ... rescue your old saves before the battery dies ... greetings to the ZeroStack ... free software, GPL-3.0 ... everything drawn and synthesised by code ... ***",
        ja: "*** ZEROCART on CardputerZero ... 電池が切れる前にセーブを救出しよう ... ZeroStack によろしく ... GPL-3.0 の自由ソフト ... すべてコードで描画と合成 ***",
        zh: "*** ZEROCART on CardputerZero ... 趁电池还没耗尽，抢救你的老存档 ... 向 ZeroStack 致意 ... GPL-3.0 自由软件 ... 画面与音乐全部由代码生成 ***")
}

fn keys_line(l: Lang) -> &'static str {
    loc!(l,
        fr: "Z C : scène    M : son    Esc : retour",
        en: "Z C: scene    M: sound    Esc: back",
        ja: "Z C：場面    M：音    Esc：戻る",
        zh: "Z C：场景    M：声音    Esc：返回")
}

fn centred(p: &mut Painter, s: &str, px: u32, bold: bool, color: u32, y: i32) {
    p.text_centered(s, px, bold, 0x000000, 1, y + 1, SCREEN_W, px as i32 + 4);
    p.text_centered(s, px, bold, color, 0, y, SCREEN_W, px as i32 + 4);
}

/// A cartridge modelled in 3D, its label facing the viewer.
fn cartridge(s: &mut Scene, at: &Xf, shell: u32, label: u32) {
    s.cuboid(V3::default(), v3(1.5, 1.6, 0.30), shell, at);
    s.cuboid(v3(0.0, 0.88, 0.0), v3(1.2, 0.16, 0.30), shell, at);
    // the label and the grip lines sit proud of the face
    s.bias = 2.0;
    s.cuboid(v3(0.0, 0.05, -0.17), v3(1.14, 0.92, 0.03), label, at);
    s.cuboid(v3(0.0, 0.16, -0.20), v3(0.86, 0.16, 0.03), 0xf1ebd8, at);
    for i in 0..3 {
        s.cuboid(v3(0.0, -0.56 - i as f32 * 0.09, -0.17), v3(0.7, 0.035, 0.03), 0x2a2a30, at);
    }
    s.bias = 0.0;
}

/// The opening picture: three cartridges dropping in, then swaying to the beat.
fn cartridges(canvas: &mut Canvas, t: f32, local: f32, kick: f32) {
    let cam = Camera { yaw: 0.0, pitch: -0.18, pivot: V3::default(), dist: 7.4, focal: 200.0, cx: 160.0, cy: 74.0 };
    let mut s = Scene::new(cam);
    let carts = [(-2.5, 0x9a9da6, 0x3b55c8), (0.0, 0x8a8d96, ACCENT), (2.5, 0x4b3a6e, 0x2f9e6a)];
    for (i, (x, shell, label)) in carts.into_iter().enumerate() {
        let arrive = smooth(i as f32 * 0.25, i as f32 * 0.25 + 1.4, local);
        let at = Xf {
            yaw: (t * 1.1 + i as f32 * 2.1).sin() * 0.55,
            pitch: 0.0,
            roll: (t * 0.8 + i as f32).sin() * 0.08,
            pos: v3(x, (1.0 - arrive) * 4.0 + if i == 1 { kick * 0.12 } else { 0.0 }, if i == 1 { -0.4 } else { 0.3 }),
        };
        cartridge(&mut s, &at, shell, label);
    }
    s.paint(canvas);
}

/// Draws the help `t` seconds after its start (it loops).
pub fn render(p: &mut Painter, lang: Lang, t: f32) {
    let t = t.rem_euclid(TIMELINE.length());
    let (scene, local) = TIMELINE.scene_at(t);
    let kick = TIMELINE.kick(t);
    let canvas = &mut *p.canvas;
    background(canvas, t, [0.12, 0.0, 0.55, 0.8, 0.35][scene], kick);
    if scene == TITLE {
        cartridges(canvas, t, local, kick);
    } else {
        panel(canvas, 8, 13, SCREEN_W - 16, 109, if scene == KEYS { ACCENT } else { PRIMARY });
    }
    copper(canvas, 0, 9, t);
    Canvas::fill_rect(canvas, 0, 152, SCREEN_W, SCREEN_H - 152, BAR);
    // every scene comes out of the dark
    fade(canvas, 1.0 - local / 0.35, 0x000000);

    if scene == TITLE {
        centred(p, "ZEROCART", 20, true, PRIMARY, 12);
        centred(p, title(scene, lang), 10, false, TEXT, 112);
    } else {
        centred(p, title(scene, lang), 12, true, PRIMARY, 19);
        for (i, line) in body(scene, lang).lines().enumerate() {
            centred(p, line, 10, false, TEXT, 39 + i as i32 * 16);
        }
    }
    // the wavy scroller, in every scene
    let fonts = p.fonts;
    let text = scroller(lang);
    let advance = |c: &str| fonts.width(c, 11, true);
    let width: i32 = text.chars().map(|c| advance(&c.to_string()) + 1).sum();
    let x = SCREEN_W - ((t * SCROLL_PX_PER_S) as i32).rem_euclid(width + SCREEN_W);
    let (glyphs, _) = wave_glyphs(text, x, 130, t, 4.0, 0.0, advance);
    for g in glyphs.iter().filter(|g| g.x > -24 && g.x < SCREEN_W) {
        p.text(&g.ch, 11, true, 0x000000, g.x + 1, g.y + 1, None);
        p.text(&g.ch, 11, true, g.color, g.x, g.y, None);
    }
    centred(p, keys_line(lang), 9, false, DIM, 154);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fonts;

    #[test]
    fn the_show_lasts_as_long_as_the_track() {
        assert_eq!(TIMELINE.total_bars() as usize, chiptune::DEMO_BARS);
    }

    #[test]
    fn every_line_fits_the_screen_and_every_scene_renders() {
        for lang in [Lang::Fr, Lang::En, Lang::Ja, Lang::Zh] {
            let Ok(fonts) = Fonts::load(lang) else { return }; // skipped without Noto CJK
            let mut c = Canvas::new(SCREEN_W, SCREEN_H, 0);
            for (scene, start) in TIMELINE.starts().into_iter().enumerate() {
                assert!(fonts.width(title(scene, lang), 12, true) <= SCREEN_W - 22, "{}", title(scene, lang));
                for line in body(scene, lang).lines() {
                    assert!(fonts.width(line, 10, false) <= SCREEN_W - 22, "{line}");
                }
                assert!(body(scene, lang).lines().count() <= 5);
                render(&mut Painter { canvas: &mut c, fonts: &fonts }, lang, start + 1.0);
            }
            assert!(fonts.width(keys_line(lang), 9, false) <= SCREEN_W - 8);
        }
    }
}
