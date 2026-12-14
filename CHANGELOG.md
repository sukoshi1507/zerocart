# Changelog

## 1.4.0

A robustness release, from a review of 1.3.1. The commands of the readers are reorganised; they were checked with
simulated readers, not with a real cartridge.

- A fault inside a transfer no longer freezes the screen: it is reported, the reader is closed and the app goes on.
  The cause is kept in `~/.config/zerocart/error.log`, as is the reason when ZeroSend cannot start.
- File names made by ZeroCart are in English: `Title (unverified).sav`, `backups/Title before write.sav`,
  `backups/Title before flash.gb`, `backups/Title chip before flash.gba`. Files already there keep their name.
- A dump, a save or a backup never overwrites a file, even one that ZeroSend receives at the same moment.
- ZeroSend errors are translated in full; `zerocart-share --serve` receives into `~/zerocart`, like the app.
- A cancelled operation is recognised whatever the language of the messages.
- Test options (`--png`, `--press`, `--reader`...) are no longer in the packaged binary (build with `--features demo`);
  `--help` lists the options.
- Project: CI, tests of the reader commands, fuzz targets for the network and MD Dumper inputs.

## 1.3.1

- Installed and validated on a CardputerZero (the MD Dumper excepted, not yet tried on hardware).
- MD Dumper: the MX29L3211 flash chip can now be written (write algorithm 5), so every chip of the reference's list is
  handled. Not yet tried on hardware.

## 1.3.0

- Mega Drive: support for X-death's **MD Dumper** (ROM and save dump, save write, flashing of known chips, serial flash
  mode). Not yet tried on hardware. The Mega Drive tile of the start screen now counts its two readers.
- ZeroCart also runs in a window on a desktop Linux (`packaging/install-desktop.sh`).
- A help screen on `H` / `Fn`+`H`, as a demo with music like the rest of the ZeroStack; the French key legend of
  the start screen is no longer cut off.

## 1.2.6

- Gh0st OS: closing the app (Esc held, SIGTERM) now takes its normal way out, in a few milliseconds.
- The app speaks the Gh0st OS shell link: it pauses cleanly behind other apps, and a dump or a flash goes on behind and with the screen
  dark instead of being frozen in the middle of the serial exchange (not tested with a cartridge reader).
- The screen and the keyboard are those the launcher names (`LV_LINUX_FBDEV_DEVICE`, `LV_LINUX_KEYBOARD_DEVICE`), with
  the previous detection as a fallback.
- A quiet app wakes 4 times a second instead of 50, and still answers a key at once.
- `.desktop` file: `X-Gh0st-Permissions=network` and `X-Gh0st-Background=true`.

## 1.2.5

- SIGTERM (Esc held on Gh0st OS), SIGINT and SIGHUP no longer kill the app on the spot: a transfer that can still be cancelled is cancelled, and the app leaves by its normal way out, which powers the cartridge off. An erase or write past the point of no return still cannot be stopped, and the system kills the app after 3 s. Checked on the device without a cartridge reader (SIGTERM, SIGINT and SIGHUP end the app with status 0); cancelling a transfer and powering a cartridge off were not tested on hardware.

## 1.2.4

- Fixes the app not starting on a stock Debian image: it asked for `NotoSansCJK-Medium.ttc`, which the `fonts-noto-cjk` package does not ship (only Regular and Bold), and quit at once with nothing on screen. The fonts now fall back from Medium to Bold to Regular, so any Noto Sans CJK file is enough.
- A failure at startup is now also written to `~/.config/zerocart/error.log` (APPLaunch does not show the standard error of an app that quits at once).
- The command-line tools (`zerocart`, `zerocart-chis`, `zerocart-flash`, `zerocart-chis-flash`, `zerocart-chis-gba-flash`) no longer look for `configs/` in the current directory only: `$ZEROCART_CONFIGS`, then `/usr/share/zerocart/configs`, then `./configs`. Before, outside that folder they loaded no flash profile and no game database, so a known cartridge could not be identified. `--db` and `--configs` still win.
- The GBA voltage on the system screen follows the language ("3,3 V" in French, "3.3 V" elsewhere).
- ZeroSend: the "port 53317 busy" banner is short enough to be read in full and names the port; the `zerocart-share` error names the port too.
- Package: `iproute2` is now a dependency (ZeroSend discovery uses `ip`); `alsa-utils` is only recommended (the app runs without sound).
- GBA cartridge absent from the database (homebrew): the ROM can now be dumped. The size is detected by mirroring (the ROM repeats above its real size; windows are compared at 256 KiB, 512 KiB ... 16 MiB, else 32 MiB), for GBFlash / GBxCart RW and for the Chisflash, in the app, in `zerocart --dump-rom` and in `zerocart-chis --gba-dump`. The screen says the size was detected, not read from the database. Without a database entry there is no CRC to check against. A cartridge whose ROM does not mirror (some flash carts) is reported as 32 MiB.
- GBA cartridge absent from the database: the save can be read and written after choosing its type in a list (only SRAM / FRAM 32 KiB is offered: Flash and EEPROM saves are not handled by the readers' code yet). Writing keeps the confirmation (with a warning that the type was chosen by hand), the backup before writing and the read-back check. Command line: `zerocart --dump-save --save-type sram32`.
- Not tested on hardware: no cartridge reader was available (the new ROM size detection and save choice are covered by unit tests with a simulated cartridge only). The other cartridge commands are unchanged apart from where they find `configs/`.

## 1.2.3

- Mega Drive flash: fixes cartridges that failed the verification at the end and were left with a blank boot block (no header, no vectors, not bootable). On some chips (seen on a Macronix one: eight 8 KiB boot sectors) erasing one small sector erases the whole 64 KiB boot block, so the sectors written one by one were wiped by the next erase and only the last one survived. After the sector loop the small sectors are now checked again and mended: erased first, programmed after. The mending is reported as one retry. Found by flashing `blacktiger_MD_v2.0.1.bin` on a cartridge that no longer worked since the serial mode.

## 1.2.2

- Game Boy / Color and GBA: same as the Mega Drive in 1.2.1. A cartridge without a readable header (blank, or erased by a failed flash) can be flashed by hand and its flash chip analysed: the system comes from the mode chosen at the start (a Game Boy cartridge is taken as an MBC5 one, the only mapper that can be flashed), and the flash code identifies the chip itself. The banner says that flashing is still possible.
- After a flash, the cartridge is read again in the right mode even when it has no header (it used to fall back to Game Boy mode).

## 1.2.1

- Mega Drive: a cartridge without a SEGA header (blank, or erased by a failed flash) can be flashed by hand again. "Flash ROM" no longer wants a header, only that the flash chip answers (it says so when it does not), and the Tools tab analyses the chip without a header too. The banner now says that flashing is still possible. Reading still needs a cartridge.

## 1.2.0

- Serial flash mode, new process: no more automatic detection of the cartridge. You put it in, press `Enter`, and ZeroCart looks for the chip, erases, writes and verifies; the verdict stays on screen until `Enter` goes on to the next cartridge (`R` retries a failed one). The connector is no longer polled while waiting (it powered the cartridge on and off every second, and started the write as soon as the chip answered, possibly before the cartridge was fully in).
- A cartridge whose chip does not answer is not touched: the screen says so and `Enter` tries again, without counting a failure.
- Mega Drive: a failed verification now says how many bytes differ, the first address with the expected and the read value, and whether a second read gives the same bytes (bad write) or others (bad contact). If the second read is right, the cartridge is counted as good and the message warns about the contact.

## 1.1.1

- The footer of the main screen offers a single `R` read action. It used to list "read GB" and "read GBA" whatever the reader (the MD Flasher included), although the system is chosen at the start and `G` does nothing.

## 1.1.0

- Serial flash mode (`I` on the system screen): one ROM written on cartridge after cartridge, for blank cartridges, or any cartridge you accept to overwrite (the contents are never looked at, nothing is backed up: at the user's own risk). Pick the system and the reader as usual, then the ROM; after that the screen only says what to do. A jingle asks for a cartridge (ding), the flash chip answering is the proof that one is in (a blank cartridge has no header), a double ding starts the work (erase, write, verify, no backup), a fanfare says "done, eject" (or a low buzz says it failed), and as soon as the connector is seen empty the next cartridge is asked for. `Enter` on the eject screen goes on when a quick swap went unnoticed; `Esc` stops (not while a cartridge is being written). Counts of good and failed cartridges and the time of the last one are shown. Works for Game Boy / Color (taken as MBC5), Game Boy Advance and Mega Drive.
- The screen is a small cracktro: copper bars, a shadowed logo with a glint, a starfield and a sine-wave scroller. The jingles are chiptune synthesised in memory and played with `aplay` (the package now depends on `alsa-utils`); `--no-sound` silences them.
- Limit: a reader that cannot cut the power (Chisflash) keeps the cartridge powered while it is swapped; the GBFlash is powered down between looks.

## 1.0.5

- New icon: the ZeroStack family logo (neon cartridge with the slashed zero, pixel-notched tile), shared with ZeroTag and ZeroTier. Source in `assets/logo/zerocart.svg`, rendered by `packaging/make_icon.py`.

## 1.0.4

- Chisflash: the ChisFlash Beggar Boost firmware (same USB ids as the original one) is recognised by a `55 AA` probe and shown as "Chisflash Boost" with its firmware text; the reader is resynchronised after the probe, nothing is written to the cartridge. It is still driven with the original commands, which that firmware keeps. `zerocart-chis --info` prints which firmware answered.
- The backup before a ROM flash is optional: `B` on the confirmation screen writes without it, with a red raster-bar scrolling warning ("no backup, at your own risk") and a confirmation line saying the old contents will be lost. The result message says that no backup was made. Saves are always backed up.

## 1.0.3

- Chisflash, GBA: cartridges whose flash chip needs another programming sequence than the one the reader's firmware sends (crossed data lines, `A9`/`56` unlock) are now programmed word by word with the profile's own sequence. Slow (about 4.5 ms a word, 42 minutes for 2 MiB) but verified on hardware: a 2 MiB cartridge was flashed and read back identical. Cartridges the firmware command suits keep the fast path.
- New `zerocart-chis-gba-flash` tool (backup, erase, program, verify; a dry run without `--yes`).

## 1.0.2

- Chisflash: flashing a GBA ROM is now supported. Backup of the whole chip from two agreeing reads, chip erase with the profile's commands, programming with the reader's own command, read back and repair. Chips whose programming sequence is not the one the firmware sends are refused before anything is erased. New and not yet tried on real hardware: use a cartridge you can afford to lose first.
- Chisflash: the Tools tab analysed a GBA cartridge on the Game Boy bus; it now uses the GBA bus.

## 1.0.1

- ZeroSend now saves the files it receives in `~/zerocart` (the folder the flash screens look in) instead of `~/Downloads`: a ROM sent from a phone or a computer is listed at once.
- The "no file" message of the flash screens names every accepted extension (`.gb / .gbc`, `.bin / .md / .gen`, ...), so a Game Boy Color `.gbc` ROM is no longer thought to be refused.

## 1.0.0

First release of ZeroCart: an all-in-one cartridge reader and flasher for the M5Stack CardputerZero.

**Systems and readers**
- Game Boy, Game Boy Color, Game Boy Advance and Mega Drive, chosen on the first screen (it sets the mode and the voltage).
- Readers: GBFlash / GBxCart RW, Chisflash (original firmware) and the MD Flasher (Krikzz FlashKit MD), found by USB.

**Reading**
- ROM dumps checked against the FlashGBX database or the header checksum (Mega Drive: CRC32 and header checksum).
- A Game Boy read that comes back wrong (a burst of bad bytes seen on hardware) is put right on its own: second pass, then a
  vote per 16 KiB bank, and the result says what happened.
- Saves for Game Boy (MBC1/2/3/5), GBA (SRAM) and Mega Drive; a reader that cannot cut the power flags them "not verified".

**Writing** (always a file picker, a confirmation on `Y`, a backup from two agreeing reads, and a read back)
- Game Boy and GBA: flash a ROM on rewritable cartridges (CFI, AMD flash, sector by sector); save writing with a power-cycle check
  where the reader can cut the power.
- Mega Drive: flash a ROM (Spansion S29GL064N tested, 1 MiB in about 25 s with the chip's write buffer; a cartridge wired for 4 MiB is
  detected before anything is erased) and write a save to a cartridge with a real save RAM.

**ZeroSend (built in)**: LocalSend v2 file sharing in Rust (HTTPS with certificates, multicast and subnet-scan discovery): send dumps and
saves to a phone or a computer, receive files, text messages; every transfer is accepted or confirmed on screen. Tested with the LocalSend app.

**Interface**: 320x170 Famicom-style screens in French, English, Japanese and Simplified Chinese (key `L`).

**Tools**: `zerocart`, `zerocart-flash`, `zerocart-chis`, `zerocart-chis-flash`, `zerocart-md`, `zerocart-share`.

Based on the protocol and chip databases of FlashGBX by Lesserkuma (GPL-3.0), flashkit-md-dotnet (MIT) and ZeroSend (MIT); see THIRD_PARTY.md.
