// SPDX-License-Identifier: GPL-3.0-or-later
//! Why sending to a device, or adding one, did not work. The application translates each variant: nothing depends on
//! the English wording of `Display`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    Cancelled,
    NothingToSend,
    /// The device did not answer in time.
    NoAnswer,
    ConnectionRefused,
    /// The certificate is not the one of the fingerprint the device announced.
    FingerprintMismatch,
    EmptyAnswer,
    InvalidAnswer(String),
    /// The file became shorter while it was being sent.
    FileShortened,
    InvalidAddress(String),
    AddressNotFound(String),
    /// The address given is this device itself.
    ThisDevice,
    /// Nothing answers at this address.
    Unreachable(String),
    /// The device answered with an HTTP status that means no.
    Refused(u16),
    FileRefused { name: String, status: u16 },
    /// A system or TLS error, as it came.
    Other(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::NothingToSend => f.write_str("nothing to send"),
            Self::NoAnswer => f.write_str("no answer from the device"),
            Self::ConnectionRefused => f.write_str("connection refused: is LocalSend open?"),
            Self::FingerprintMismatch => f.write_str("the certificate does not match the device's fingerprint"),
            Self::EmptyAnswer => f.write_str("empty answer"),
            Self::InvalidAnswer(x) => write!(f, "invalid answer: {x}"),
            Self::FileShortened => f.write_str("the file is shorter than expected"),
            Self::InvalidAddress(x) => write!(f, "invalid address: {x}"),
            Self::AddressNotFound(x) => write!(f, "address not found: {x}"),
            Self::ThisDevice => f.write_str("that is this device"),
            Self::Unreachable(x) => write!(f, "{x} does not answer (is LocalSend open?)"),
            Self::Refused(s) => write!(f, "refused (HTTP {s})"),
            Self::FileRefused { name, status } => write!(f, "{name}: refused (HTTP {status})"),
            Self::Other(x) => f.write_str(x),
        }
    }
}

impl std::error::Error for SendError {}

impl From<String> for SendError {
    fn from(s: String) -> Self {
        Self::Other(s)
    }
}

/// For the command line tool, which shows text.
impl From<SendError> for String {
    fn from(e: SendError) -> Self {
        e.to_string()
    }
}
