//! GBA save types the user can choose when the cartridge is not in the database (homebrew).
//!
//! Only what the readers can really read and write is listed: plain SRAM/FRAM at the cartridge's 0xE000000 window,
//! which `read_agb_sram` / `write_agb_sram` access directly. Flash and EEPROM saves need their own command
//! sequences (and bank switching for the 128 KiB Flash and 64 KiB+ SRAM) that this code does not have.

/// A GBA save type chosen by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSave {
    /// 32 KiB SRAM or FRAM (FlashGBX save type 3, "256K SRAM/FRAM")
    Sram32,
}

impl UserSave {
    /// Every choice, the most common for homebrew first.
    pub const ALL: [UserSave; 1] = [UserSave::Sram32];

    /// FlashGBX save type index (see `db::agb_save_name`).
    pub fn st(self) -> u32 {
        match self {
            UserSave::Sram32 => 3,
        }
    }

    /// Size of the save in bytes.
    pub fn size(self) -> usize {
        match self {
            UserSave::Sram32 => 32 * 1024,
        }
    }

    /// The name used on the command line.
    pub fn cli_name(self) -> &'static str {
        match self {
            UserSave::Sram32 => "sram32",
        }
    }

    /// Parses the `--save-type` value. The error says why a known but unsupported type is refused.
    pub fn parse(s: &str) -> Result<UserSave, String> {
        match s.to_ascii_lowercase().as_str() {
            "sram32" | "sram" | "fram32" => Ok(UserSave::Sram32),
            "sram64" | "sram128" | "flash64" | "flash128" | "flash512" | "flash1m" | "eeprom512" | "eeprom8k" | "eeprom4k"
            | "eeprom64k" => Err(format!("save type '{s}' is not supported yet (the readers can only read and write 32 KiB SRAM)")),
            _ => Err(format!("unknown save type '{s}' (supported: sram32)")),
        }
    }
}

/// How the save type of a GBA cartridge was found: needed to label results honestly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveSource {
    Database,
    User,
}

/// The save to access: from the database entry when there is one, else from the user's choice.
/// `Err(None)` : unknown type and no choice; `Err(Some(st))` : a database type the readers cannot handle.
pub fn resolve_agb(entry: Option<(u32, u64)>, user: Option<UserSave>) -> Result<(usize, SaveSource), Option<u32>> {
    match (entry, user) {
        (Some((st, ss)), _) if matches!(st, 3 | 7 | 8) => Ok((ss as usize, SaveSource::Database)),
        (Some((st, _)), _) => Err(Some(st)),
        (None, Some(u)) => Ok((u.size(), SaveSource::User)),
        (None, None) => Err(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_names() {
        assert_eq!(UserSave::parse("sram32"), Ok(UserSave::Sram32));
        assert_eq!(UserSave::parse("SRAM32"), Ok(UserSave::Sram32));
        for n in ["flash64", "flash128", "eeprom512", "eeprom8k"] {
            assert!(UserSave::parse(n).unwrap_err().contains("not supported"), "{n}");
        }
        assert!(UserSave::parse("bogus").unwrap_err().contains("unknown"));
        for u in UserSave::ALL {
            assert_eq!(UserSave::parse(u.cli_name()), Ok(u));
        }
    }

    #[test]
    fn resolve() {
        // the database wins over the user's choice
        assert_eq!(resolve_agb(Some((3, 32768)), Some(UserSave::Sram32)), Ok((32768, SaveSource::Database)));
        assert_eq!(resolve_agb(Some((8, 131072)), None), Ok((131072, SaveSource::Database)));
        assert_eq!(resolve_agb(Some((4, 65536)), Some(UserSave::Sram32)), Err(Some(4)));
        assert_eq!(resolve_agb(None, Some(UserSave::Sram32)), Ok((32768, SaveSource::User)));
        assert_eq!(resolve_agb(None, None), Err(None));
        assert_eq!(UserSave::Sram32.st(), 3);
    }
}
