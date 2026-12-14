// SPDX-License-Identifier: GPL-3.0-or-later
//! Why an operation on a flash cartridge did not go through. The callers match on the cause (a cancellation is not a
//! failure), never on the wording.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlashError {
    #[error("cancelled")]
    Cancelled,
    #[error("the ROM ({image} bytes) does not fit the chip ({chip} bytes)")]
    TooLarge { image: u64, chip: u64 },
    #[error("no GBA flash profile fits this chip")]
    UnknownProfile,
    #[error("the chip did not answer as this profile expects at either voltage: nothing was erased")]
    NoChip,
    /// Everything else: the reader, the profile or the chip, as text.
    #[error("{0}")]
    Other(String),
}

impl From<String> for FlashError {
    fn from(s: String) -> Self {
        Self::Other(s)
    }
}

impl From<&str> for FlashError {
    fn from(s: &str) -> Self {
        Self::Other(s.to_string())
    }
}

impl From<zerocart_core::Error> for FlashError {
    fn from(e: zerocart_core::Error) -> Self {
        match e {
            zerocart_core::Error::Cancelled => Self::Cancelled,
            e => Self::Other(e.to_string()),
        }
    }
}

/// For the command line tools and the application, which show text.
impl From<FlashError> for String {
    fn from(e: FlashError) -> Self {
        e.to_string()
    }
}
