//! SIGTERM from the launcher (Gh0st OS sends it when Esc is held, then SIGKILL 3 s later): the default action would
//! kill the application before the worker has powered the cartridge off, so the signal only raises a flag that the
//! main loop watches, and the application leaves by its normal way out.

use std::sync::atomic::{AtomicBool, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    // Storing into an atomic is all a signal handler may safely do here.
    REQUESTED.store(true, Ordering::SeqCst);
}

/// Catches SIGTERM, SIGINT and SIGHUP.
pub fn install() {
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only stores into a static atomic, which is async-signal-safe.
        unsafe { libc::signal(signal, handler) };
    }
}

/// True once one of these signals has been received.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigterm_raises_the_flag_instead_of_killing() {
        install();
        assert!(!requested());
        // SAFETY: raise delivers the signal to this thread, where the handler installed above takes it.
        unsafe { libc::raise(libc::SIGTERM) };
        assert!(requested());
    }
}
