# ZeroCart

All-in-one cartridge reader and flasher for the M5Stack **CardputerZero**: Game Boy, Game Boy Color, Game Boy
Advance and Mega Drive, with a 320x170 Famicom-style interface driven by the keyboard, in French, English, Japanese
and Simplified Chinese. The Game Boy and GBA side is a Rust port of the protocol and chip databases of
[FlashGBX](https://github.com/lesserkuma/FlashGBX) by Lesserkuma; ZeroSend, built in, exchanges dumps and saves with
phones and computers running [LocalSend](https://localsend.org).

## Hardware

One reader at a time in the CardputerZero USB port; ZeroCart finds out which one is plugged in.

| Reader | For | Notes |
|---|---|---|
| **GBFlash** (tested: v1.3, firmware L15) / GBxCart RW | Game Boy, Game Boy Color, Game Boy Advance | sets the voltage itself (5 V / 3.3 V). GBxCart RW should work through the same protocol but has not been tried. |
| **Chisflash** (original firmware, USB 0483:0721; the Boost firmware is recognised and shown as "Chisflash Boost", but it is driven like the original one) | Game Boy, Game Boy Color, Game Boy Advance | cannot cut the power: saves are flagged "not verified". GBA ROM flashing with it (new in 1.0.2) was tried on one cartridge (Vampire Killer, 2 MiB, crossed data lines: 42 minutes). Use a cartridge you can afford to lose first. |
| **MD Flasher** (Krikzz FlashKit MD, FTDI 0403:6001) | Mega Drive | |
| **MD Dumper** (X-death, USB 0483:5740) | Mega Drive | **not yet tried on hardware**. Flashing erases the whole chip, known chips only, 4 MiB at most; no Master System / Game Gear. [Protocol](docs/mddumper-protocol.md). |

The user must be allowed to open the serial port (group `dialout`, the default user is in it). The MD Dumper is not a serial
port: the package installs a udev rule that gives the same group access to it (plug it in again after installing).

## What it does

| | Game Boy / Color | Game Boy Advance | Mega Drive |
|---|---|---|---|
| Read ROM (checked against the FlashGBX database, or the header checksum) | yes | yes | yes (CRC32 and header checksum) |
| Read save | yes (MBC1/2/3/5) | yes (SRAM) | yes (declared in the header) |
| Write save (read back, then re-read after a power cycle) | yes | yes (SRAM) | yes, on a cartridge with a real save RAM (flash carts without RAM are refused; not yet tried on hardware) |
| Flash a ROM on a rewritable cartridge | yes (MBC5, AMD flash, 8 KiB and 64 KiB sectors) | yes (AMD flash, whole-chip erase; GBFlash only) | yes (AMD/Spansion flash, only the sectors that differ) |
| Identify the flash chip (CFI) | yes | yes | yes |

Everything that changes a cartridge asks for a file, then for a confirmation with `Y`; before writing, the whole
ROM chip (or the current save) is backed up to `~/zerocart/backups` from two reads that must agree, and the result is
read back and compared. A reader that cannot cut the cartridge's power cannot tell a dead save battery from a good
one: the saves it reads are flagged "not verified".

The system chosen on the first screen sets the mode and the voltage (Game Boy and Game Boy Color 5 V, Game Boy
Advance 3.3 V). When Game Boy is chosen on a reader that sets the voltage, ZeroCart first looks at 3.3 V whether the
cartridge is a Game Boy Advance one, and then does not go to 5 V.

Mega Drive: a standard flash cartridge is wired for 4 MiB. For a ROM larger than that, ZeroCart first tests the upper
half of the chip and refuses, before erasing anything, when it cannot be reached.

Not handled yet: other Game Boy mappers, flash chips with buffered writes or other command sets (they are refused,
not guessed), Mega Drive save writing, interleaved `.smd` files, GBxCart-specific firmware features, the e-Reader
and the Pocket Camera.

## Serial flash mode

For flashing many blank cartridges with the same ROM. On the system screen, put the cursor on a system and press `I`
(instead of Enter), choose the reader, then the ROM from `~/zerocart`. Then, for each cartridge: put it in, push it all
the way, press `Enter`. ZeroCart looks for the flash chip (a cartridge whose chip does not answer is not touched, the
screen says so and `Enter` tries again), then erases, writes and verifies (**no backup**). A fanfare says it is good, a
low buzz says it failed, and the screen gives the reason (for a Mega Drive verification: how many bytes differ, where, and
whether a second read gives the same bytes, which separates a bad write from a bad contact). `Enter` on that verdict goes
on to the next cartridge, `R` tries a failed one again, `Esc` stops (not while a cartridge is being written). The jingles
need `aplay` (package `alsa-utils`); `--no-sound` turns them off. What is on the cartridge is never looked at: a blank
one and one already flashed are overwritten without a question. This mode is at the user's own risk.

## Sharing with ZeroSend

`S` on the system screen opens ZeroSend, a Rust implementation of the LocalSend v2 protocol (TLS with a certificate
made on first use in `~/.config/zerocart/send`). The other devices on the Wi-Fi appear in a list (`A` adds one by
its address, `R` looks again); `Enter` picks a dump or a save from `~/zerocart` and sends it after a confirmation on
`Y`. What others send you is accepted or declined with `Y` / `N` and saved in `~/zerocart` (where the flash screens look for ROMs). The port is 53317;
LocalSend must not be running on the same machine.

## Languages

French, English, Japanese and Simplified Chinese. The first start follows the system's `LANG` (French if it is none
of these), `L` on the system screen changes it and remembers the choice in `~/.config/zerocart/lang`, and
`--lang fr|en|ja|zh` forces it for one run. Japanese and Chinese use the system's Noto Sans CJK font (the package
depends on `fonts-noto-cjk`). Every text is written once per language, next to the code that shows it, with the
`loc!` macro, so the compiler refuses a text that lacks a language; the messages of the worker thread are in
`crates/zerocart-app/src/msg.rs`.

## Using it

Start **ZeroCart** from the APPLaunch menu: logo, then the system (four icons), then the reader (checked live over
USB), then the tabs *Cartridge*, *Actions* and *Tools*. Put the ROMs (`.gb`, `.gbc`, `.gba`, `.bin`, `.md`, `.gen`) and
saves (`.sav`) you want to write in `~/zerocart`; dumps are written there too. File names made by ZeroCart are in
English in every language of the screen: `Title (unverified).sav`, `backups/Title before flash.bin`. A file is never
overwritten: a second dump of the same game is `Title (2).gb`.

| Key | |
|---|---|
| `Z` / `C` (or Fn + arrows) | left / right: choose the system, change tab |
| `F` / `X` (or Fn + arrows) | up / down: choose a reader, an action, a file |
| Enter | confirm the choice, run |
| `S` / `L` (system screen) | ZeroSend / next language |
| `R` | read the cartridge again (after swapping it) |
| `Y` | confirm a write |
| Esc | back one level, cancel (only before the writing starts), quit |

## Command line tools

The tools that use the game database or the flash profiles (`--db` / `--configs` DIR) look for the `configs` directory in this order: `$ZEROCART_CONFIGS`, `/usr/share/zerocart/configs`, then `./configs`. An explicit `--db` / `--configs` always wins.

A GBA cartridge that is not in the game database (a homebrew, for instance) has no known ROM size, since a GBA header has none. Zerocart then detects it by mirror detection (the ROM repeats above its real size; a few 4 KiB windows are compared) and says so. A cart whose ROM does not mirror is read as 32 MiB.

- `zerocart --info | --dump-rom FILE | --dump-save FILE | --write-save FILE [--agb]` (GBFlash).
  For a GBA cartridge absent from the database (homebrew), `--dump-save FILE --agb --save-type sram32` reads a 32 KiB SRAM/FRAM save; Flash and EEPROM saves are not supported. In the app, the same choice is offered in a list when a GBA save is read or written for such a cartridge.
- `zerocart-flash --probe [--agb]`, `--rewrite-sector N --rom FILE`, `--flash-rom FILE --backup BACKUP [--yes]`
  (GBFlash; a dry run unless `--yes`).
- `zerocart-chis --info | --gba-header | --gba-dump FILE | --gb-header | --gb-dump FILE` (Chisflash, read only).
- `zerocart-chis-flash --flash-rom --rom FILE --backup BACKUP.gb [--yes]` (Chisflash, Game Boy MBC5).
- `zerocart-chis-gba-flash --rom FILE --backup BACKUP.gba [--yes]` (Chisflash, GBA: backup, erase, program, verify; a dry run without `--yes`).
- `zerocart-md --info | --header | --dump FILE | --save FILE | --identify | --flash FILE --backup OUT [--yes] [--word-by-word]`
  (MD Flasher; `--flash` is a dry run unless `--yes`).
- `zerocart-share --list | --send TARGET FILE... | --text TARGET MESSAGE | --serve [--accept-all]` : ZeroSend (LocalSend) without the screen, to script it or test it (`--accept-all` skips the question: only on a network you trust). Received files go to `~/zerocart` (`--downloads DIR` to change it).

- `zerocart-md --dumper [--header] [--identify] [--dump FILE] [--save FILE]` (MD Dumper, reading only).

## Build

```shell
cargo test --release
packaging/build-deb.sh        # needs the aarch64 Rust target and aarch64-linux-gnu-gcc; output in dist/
```

The feature `demo` adds test aids to `zerocart-app` (`--help` lists them), among them drawing a screen to a file without
a reader or a display: `cargo run -p zerocart-app --features demo -- --png screen.png --tab info`. The packaged binary is
built without it.

The code is laid out by hand, with long lines: `cargo fmt` is turned off (`rustfmt.toml`); `cargo clippy` must pass
without a warning. `fuzz/` holds the fuzz targets of the two inputs that come from outside.

## Help

`H` (or `Fn`+`H`) opens the help: a small demo with music, in the four languages. `Z`/`C` change scene, `M` turns the
sound off, `Esc` closes it.

## On a desktop Linux

The same application runs in a window (Wayland or X11): the 320x170 screen enlarged by a whole number, and the
computer's keyboard (the arrow keys work as they are). `packaging/install-desktop.sh` builds it, installs it under
`~/.local` with an entry in the application launcher, and prints what is needed to open the readers (serial port group,
udev rule of the MD Dumper). ZeroSend needs port 53317: quit LocalSend first.

## Licence

GPL-3.0-or-later (the protocol and the databases come from FlashGBX, GPL-3.0). Some files copied from ZeroTag stay
MIT, see `THIRD_PARTY.md`.
