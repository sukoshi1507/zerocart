// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support, shared with the other crates (feature `testing`): the [`Transport`] side of the simulated readers.
//! Each simulator keeps its own firmware behaviour; only the byte pipe is written once.

/// Implements [`Transport`](crate::Transport) for a simulator that has a `fn feed(&mut self, data: &[u8])` (what the
/// host sends) and an `out: VecDeque<u8>` field (what the device answers). `reset: method` names the method
/// called when the host resets the device.
#[macro_export]
macro_rules! sim_transport {
    ($sim:ty $(, reset: $reset:ident)?) => {
        impl $crate::Transport for $sim {
            fn write_all(&mut self, data: &[u8]) -> $crate::Result<()> {
                self.feed(data);
                Ok(())
            }
            fn read(&mut self, buf: &mut [u8]) -> $crate::Result<usize> {
                let n = buf.len().min(self.out.len());
                for b in buf.iter_mut().take(n) {
                    *b = self.out.pop_front().expect("n bytes are queued");
                }
                Ok(n)
            }
            fn set_timeout(&mut self, _: ::std::time::Duration) -> $crate::Result<()> {
                Ok(())
            }
            fn set_baud(&mut self, _: u32) -> $crate::Result<()> {
                Ok(())
            }
            fn clear_input(&mut self) -> $crate::Result<()> {
                self.out.clear();
                Ok(())
            }
            $(
                fn reset_device(&mut self) -> $crate::Result<()> {
                    self.$reset();
                    Ok(())
                }
            )?
        }
    };
}
