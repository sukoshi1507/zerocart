# MD Dumper (X-death): protocol reference

What `crates/zerocart-core/src/mddumper.rs` relies on. Sources: the public GPL-3.0 host software and open-hardware
firmware of [MD_Dumper](https://github.com/X-death25/MD_Dumper), checked against the source of the firmware of the board
that is sold (V1.0, 2023-08-04), shared privately by its author and **not included in this repository**.

**Not yet tried on hardware.**

## USB

- `0483:5740` (STMicroelectronics' generic id), device class `0xFF`: not a serial port.
- Product string `MD Dumper STM32F1`. One interface (number 1), bulk endpoints `0x01` (to the board) and `0x82` (from it).
- Packets of 64 bytes both ways.

## Packet

| Byte | |
|---|---|
| 0 | command |
| 1..3 | address in 16-bit words, low byte first |
| 4..63 | arguments and data, per command |

## Commands

| Code | Name | Arguments | Answer |
|---|---|---|---|
| `0x10` | wake up | | `READY!`, version at 20 (major) and 21 (minor), board type at 24, 8-bit mode (Master System) at 25 |
| `0x11` | read ROM | byte 4 = 0: one block; 1: stream | 64 bytes (32 words, high byte first) |
| `0x12` | read save | | 64 bytes, one per word from the address |
| `0x13` | write save | byte 7 = `0xCC` write, `0xBB` erase; data at 32..63 (always 32 bytes) | byte 6 = `0xAA` |
| `0x14` | write flash | length at 4 (at most 54, even), data from 5 | one per packet (the host does not read it) |
| `0x15` | erase the whole chip | erase algorithm at 1 (1 to 5) | byte 0 = `0xFF` when done |
| `0x18` | chip ids | | manufacturer at 1, device at 3 |
| `0x20` | write a cartridge register (`/TIME`) | value at 5 | none |
| `0x65` | select the write algorithm | algorithm at 4 (1 to 5) | byte 6 = `0xDD` |

## Write algorithm 5 (MX29L3211)

Programming goes through a 256-byte page buffer of the board instead of `0x14`:

| Code | Name | Arguments | Answer |
|---|---|---|---|
| `0x60` | clear the page buffer (to `0xFF`) | | byte 6 = `0xAA` |
| `0x61` | fill the page buffer | part number (0 to 7) at 6, 32 bytes at 32..63 | byte 6 = `0xBB` |
| `0x62` | program the buffer | page address | byte 6 = `0xCC` |

The board waits a fixed time and sends one reset, without polling the chip: ZeroCart reads the end of each page back,
and resets again until it is there.

## Behaviour to know

- **The stream does not end.** After `0x11` with byte 4 = 1 the board sends packet after packet until it receives a read
  command without that flag (or another command that clears it). One packet is then left in the endpoint, and the answer
  to the stopping command may be lost: drain before and after.
- **`0x18` leaves the chip in identification mode**: reads return ids instead of the ROM. There is no reset command;
  selecting write algorithm 2 and sending a write of length 0 makes the firmware send the chip its reset sequence.
- The save commands pulse `/TIME` with D0 set at whatever address is on the bus: write 1 to `0xA130F1` first, 0 after.
- Above 4 MiB, the ROM is read through the Sega mapper: bank number (512 KiB) into `0xA130F9`, window at `0x200000`;
  write 4 to put it back.
- Programming skips `0xFFFF` words and does not poll the chip for completion: always read back.

The chip list (ids, sizes, algorithm numbers) comes from the reference's `flashlist.csv`.
