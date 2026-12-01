//! GBA ROM size detection by mirror detection.
//!
//! A GBA header has no ROM size field, so a cartridge absent from the database (any homebrew) has no known size.
//! The ROM chip's high address lines are not connected beyond its real size, so its content repeats ("mirrors")
//! every `size` bytes in the 32 MiB window. We compare a few small windows at offset 0 and at offset S for each
//! power-of-two candidate S, smallest first; the first S where everything repeats is the size.
//!
//! Caveats: a cart whose ROM does not mirror (some flash carts, open bus above the ROM) is reported as 32 MiB; a ROM
//! whose real content is itself a repeat of its start at S would be reported too small (not seen in practice: the
//! header with the Nintendo logo is at 0).

/// Window length compared at each probe.
pub const WINDOW: usize = 0x1000;
/// Offset of the second reference window (checked at S + this), to reduce false positives.
pub const SECOND_WINDOW_AT: usize = 0x10000;
/// Smallest and largest candidate; anything that does not mirror up to the largest is `MAX_ROM`.
pub const MIN_ROM: usize = 0x4_0000;
pub const MAX_ROM: usize = 0x200_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectedSize {
    pub bytes: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DetectError<E> {
    /// The reference window is blank (all 0x00 or all 0xFF): nothing to compare, no cartridge or an empty one.
    Blank,
    /// The reader failed. Every read error is propagated (we never read beyond 32 MiB, so a failure is a real
    /// communication problem, not an "out of range" signal).
    Read(E),
}

fn uniform(b: &[u8]) -> bool {
    b.iter().all(|&x| x == b[0]) && (b[0] == 0x00 || b[0] == 0xFF)
}

/// `read(byte_address, len)` reads from the cartridge. About 8 to 64 KiB are read in total.
pub fn detect_agb_rom_size<E, F>(mut read: F) -> Result<DetectedSize, DetectError<E>>
where
    F: FnMut(u32, usize) -> Result<Vec<u8>, E>,
{
    let mut rd = |a: usize| read(a as u32, WINDOW).map_err(DetectError::Read);
    let a = rd(0)?;
    let b = rd(SECOND_WINDOW_AT)?;
    if a.len() < WINDOW || b.len() < WINDOW || uniform(&a) {
        return Err(DetectError::Blank);
    }
    let mut s = MIN_ROM;
    while s < MAX_ROM {
        if rd(s)? == a && rd(s + SECOND_WINDOW_AT)? == b {
            return Ok(DetectedSize { bytes: s });
        }
        s <<= 1;
    }
    Ok(DetectedSize { bytes: MAX_ROM })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(size: usize, used: usize) -> Vec<u8> {
        // pseudo-random content, then 0xFF padding after `used`
        let mut x = 0x1234_5678u32;
        (0..size).map(|i| if i < used { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 } else { 0xFF }).collect()
    }

    fn run(rom: &[u8], mirror: bool) -> (Result<DetectedSize, DetectError<()>>, usize, usize) {
        let (mut reads, mut bytes) = (0, 0);
        let r = detect_agb_rom_size(|a, n| {
            reads += 1;
            bytes += n;
            let a = a as usize;
            Ok((a..a + n).map(|i| if mirror { rom[i % rom.len()] } else if i < rom.len() { rom[i] } else { 0xFF }).collect())
        });
        (r, reads, bytes)
    }

    #[test]
    fn detects_every_power_of_two() {
        for sh in 18..=25 {
            let size = 1usize << sh;
            let (r, _, bytes) = run(&image(size, size), true);
            assert_eq!(r, Ok(DetectedSize { bytes: size }), "size {size:#x}");
            assert!(bytes < 256 * 1024, "{bytes} bytes read");
        }
    }

    #[test]
    fn ff_padding_does_not_give_too_small_size() {
        // 4 MiB ROM with only 0x30000 used: the tail is 0xFF but the header differs from it
        for sh in 19..=25 {
            let size = 1usize << sh;
            let (r, _, _) = run(&image(size, 0x30000.min(size)), true);
            assert_eq!(r, Ok(DetectedSize { bytes: size }), "size {size:#x}");
        }
    }

    #[test]
    fn no_mirror_is_32_mib() {
        let (r, reads, bytes) = run(&image(0x40_0000, 0x40_0000), false);
        assert_eq!(r, Ok(DetectedSize { bytes: MAX_ROM }));
        assert!(bytes < 256 * 1024 && reads <= 16, "{reads} reads, {bytes} bytes");
    }

    #[test]
    fn open_bus_pattern_is_32_mib() {
        // reads above the ROM return the address-derived open-bus value (never equal to the header)
        let rom = image(0x10_0000, 0x10_0000);
        let r = detect_agb_rom_size::<(), _>(|a, n| Ok((a as usize..a as usize + n).map(|i| if i < rom.len() { rom[i] } else { (i >> 1) as u8 }).collect()));
        assert_eq!(r, Ok(DetectedSize { bytes: MAX_ROM }));
    }

    #[test]
    fn blank_reference_is_refused() {
        for v in [0x00u8, 0xFF] {
            let r = detect_agb_rom_size::<(), _>(|_, n| Ok(vec![v; n]));
            assert_eq!(r, Err(DetectError::Blank));
        }
    }

    #[test]
    fn read_errors_propagate() {
        let mut n = 0;
        let r = detect_agb_rom_size(|_, len| { n += 1; if n == 3 { Err("boom") } else { Ok(image(len, len)) } });
        assert_eq!(r, Err(DetectError::Read("boom")));
    }

    #[test]
    fn short_read_is_blank() {
        let r = detect_agb_rom_size::<(), _>(|_, _| Ok(vec![1, 2, 3]));
        assert_eq!(r, Err(DetectError::Blank));
    }
}
