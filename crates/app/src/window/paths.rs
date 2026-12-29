//! Where OpenNote keeps its files, and the settings stored there.
use gtk::glib;
use std::path::PathBuf;

pub(super) fn env_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(fallback))
        .join("opennote")
}

pub fn data_dir() -> PathBuf {
    env_dir("XDG_DATA_HOME", ".local/share")
}

pub fn client_id() -> Option<String> {
    std::env::var("OPENNOTE_CLIENT_ID")
        .ok()
        .or_else(|| std::fs::read_to_string(env_dir("XDG_CONFIG_HOME", ".config").join("client_id")).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The organisation to sign in to; empty for any account.
pub fn tenant() -> String {
    std::fs::read_to_string(env_dir("XDG_CONFIG_HOME", ".config").join("tenant")).unwrap_or_default().trim().into()
}

pub(super) fn private_dir(p: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p)
}
