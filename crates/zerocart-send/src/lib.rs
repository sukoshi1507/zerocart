// SPDX-License-Identifier: GPL-3.0-or-later
//! File sharing compatible with LocalSend (protocol v2), embedded in ZeroCart.
//!
//! Written from the open protocol (https://github.com/localsend/protocol) and from ZeroSend
//! (https://github.com/InstantComet/zerosend, MIT, see THIRD_PARTY.md), which does the same in Python for the
//! CardputerZero. Everything here works on plain `Read`/`Write` streams so that it can be tested without a network:
//! the TLS and UDP layers are added around it.
//!
//! - [`protocol`]: the JSON messages and the constants of the protocol.
//! - [`identity`]: the self-signed certificate of the device; its SHA-256 is the device's LocalSend fingerprint.
//! - [`http`]: the small part of HTTP/1.1 the protocol needs (requests with a body, responses).
//! - [`receive`]: the receiving side (register, prepare-upload, upload, cancel) with the user's accept/decline.
//! - [`discovery`]: the multicast announcements and the list of devices.
//! - [`service`]: everything together (identity, server, discovery, sending) for the application.
//! - [`tls`]: the HTTPS server and the client's TLS configuration (self-signed certificates, fingerprints).
//! - [`send`]: the sending side (register, prepare-upload, upload, cancel).
pub mod discovery;
pub mod error;
pub mod http;
pub mod identity;
pub mod protocol;
pub mod receive;
pub mod send;
pub mod service;
pub mod tls;

pub use error::SendError;

/// Locks a mutex even when a thread panicked while holding it. What the mutexes of this program guard (a list of
/// devices, a session, a glyph cache, a channel) stays consistent after a panic, and the screen must not die with
/// the network thread that did.
pub fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_poisoned_mutex_is_still_usable() {
        let m = std::sync::Arc::new(std::sync::Mutex::new(1));
        let other = m.clone();
        let _ = std::thread::spawn(move || {
            let _guard = other.lock().unwrap();
            panic!("while holding the lock");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(*super::lock(&m), 1);
    }
}
