// SPDX-License-Identifier: GPL-3.0-or-later
//! Creating a new file without ever replacing one. The name is claimed atomically (`create_new`), so a file that
//! another thread is writing to the same folder (ZeroSend receiving, for instance) cannot be overwritten between
//! "does it exist?" and "create it".
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Creates `dir/stem.ext`, or `stem (2).ext`, `stem (3).ext`... : the first name that is free.
pub fn create_unique(dir: &Path, stem: &str, ext: &str) -> io::Result<(PathBuf, File)> {
    for n in 1..10_000u32 {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free file name"))
}

/// Writes `data` to a new file of `dir` (see [`create_unique`]); nothing is left behind when the write fails.
pub fn write_unique(dir: &Path, stem: &str, ext: &str, data: &[u8]) -> io::Result<PathBuf> {
    let (path, mut file) = create_unique(dir, stem, ext)?;
    if let Err(e) = file.write_all(data).and_then(|()| file.flush()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_file_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("zerocart-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = write_unique(&dir, "Game", "gba", b"first").unwrap();
        let b = write_unique(&dir, "Game", "gba", b"second").unwrap();
        assert_eq!(a.file_name().unwrap(), "Game.gba");
        assert_eq!(b.file_name().unwrap(), "Game (2).gba");
        assert_eq!(std::fs::read(&a).unwrap(), b"first");
        assert!(write_unique(&dir.join("missing"), "Game", "gba", b"x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
