//! Where the `configs` directory (game databases and flash profiles) lives.
use std::path::{Path, PathBuf};

/// Directory installed by the Debian package.
pub const SYSTEM_CONFIGS: &str = "/usr/share/zerocart/configs";

/// Resolves the configs directory: `$ZEROCART_CONFIGS` (if set and non-empty), then
/// `/usr/share/zerocart/configs` (if it is a directory), then `./configs`.
pub fn configs_dir() -> PathBuf {
    resolve(
        std::env::var_os("ZEROCART_CONFIGS").as_deref(),
        Path::new(SYSTEM_CONFIGS),
    )
}

fn resolve(env: Option<&std::ffi::OsStr>, system: &Path) -> PathBuf {
    if let Some(v) = env.filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    if system.is_dir() {
        return system.to_path_buf();
    }
    PathBuf::from("configs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn env_wins() {
        let sys = std::env::temp_dir();
        assert_eq!(
            resolve(Some(OsStr::new("/x/y")), &sys),
            PathBuf::from("/x/y")
        );
    }

    #[test]
    fn empty_env_is_ignored() {
        let sys = std::env::temp_dir();
        assert_eq!(resolve(Some(OsStr::new("")), &sys), sys);
    }

    #[test]
    fn system_dir_used() {
        let sys = std::env::temp_dir();
        assert_eq!(resolve(None, &sys), sys);
    }

    #[test]
    fn falls_back_to_local() {
        assert_eq!(
            resolve(None, Path::new("/nonexistent/zerocart/configs")),
            PathBuf::from("configs")
        );
    }
}
