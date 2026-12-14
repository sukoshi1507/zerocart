// SPDX-License-Identifier: GPL-3.0-or-later
//! What a board that says it is an MD Dumper can answer: whatever it sends, the driver ends with a result or an
//! error, never a panic.
#![no_main]
use libfuzzer_sys::fuzz_target;
use std::time::Duration;
use zerocart_core::mddumper::{MdDumper, Packet, UsbLink, CHIPS};
use zerocart_core::megadrive::MdProgrammer;

/// Answers the packets of the fuzzer's input, one after the other.
struct Board(Vec<u8>, usize);

impl UsbLink for Board {
    fn send(&mut self, _: &Packet) -> zerocart_core::Result<()> {
        Ok(())
    }
    fn recv(&mut self, timeout: Duration) -> zerocart_core::Result<Option<Packet>> {
        // the short waits empty the endpoint before a command: nothing is pending there
        if timeout < Duration::from_millis(100) || self.1 >= self.0.len() {
            return Ok(None);
        }
        let mut p = [0; 64];
        let n = 64.min(self.0.len() - self.1);
        p[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
        self.1 += n;
        Ok(Some(p))
    }
}

fuzz_target!(|data: &[u8]| {
    // the first packet is made a good wake-up answer half of the time, to get past it
    let mut bytes = data.to_vec();
    if bytes.len() >= 64 && bytes[63] & 1 == 0 {
        bytes[..5].copy_from_slice(b"READY");
        bytes[25] = 0;
    }
    let Ok(mut d) = MdDumper::connect(Board(bytes, 0)) else { return };
    let _ = d.read_header();
    let _ = d.flash_id();
    let _ = d.dump_rom(0x400, &mut std::io::sink(), &mut |_| true);
    let _ = d.read_save_stream(64);
    let _ = d.ram_present();
    let _ = d.flash(CHIPS[0], &[0u8; 512], &mut |_| {});
});
