//! Extensions shipped inside the desktop client.
//!
//! `pi` only loads an extension from a real file (`--extension <path>`), so the
//! TypeScript source is embedded at compile time and written out next to the
//! agent directory on demand. The file lives under `desktop-bundled/`, which
//! `pi` does not scan by itself — the client passes the path when it spawns RPC.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::config::pi_config;

/// Source of `resources/extensions/pi-purge.ts` (pi-purge 0.3.0).
const PI_PURGE_SOURCE: &str = include_str!("../resources/extensions/pi-purge.ts");

pub const PI_PURGE_VERSION: &str = "0.3.0";

/// Where the embedded extension is materialized. Not inside `extensions/`,
/// so `pi`'s own discovery does not load it a second time.
pub fn bundled_pi_purge_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("desktop-bundled").join("pi-purge.ts")
}

/// Write the embedded source if the on-disk copy is missing or stale.
pub fn ensure_pi_purge(agent_dir: &Path) -> io::Result<PathBuf> {
    let path = bundled_pi_purge_path(agent_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let desired = PI_PURGE_SOURCE.as_bytes();
    let current = fs::read(&path).unwrap_or_default();
    if current.as_slice() != desired {
        fs::write(&path, desired)?;
    }
    Ok(path)
}

/// `pi` will already load a pi-purge the user installed, so the client must
/// not pass a second `--extension` (that registers `/purge` twice).
pub fn pi_purge_loaded_by_pi(agent_dir: &Path, cwd: &Path) -> bool {
    const FILES: &[&str] = &["pi-purge.ts", "pi-purge.js", "pi-purge.mjs"];
    let dirs = [
        agent_dir.join("extensions"),
        cwd.join(".pi").join("extensions"),
    ];
    if dirs
        .iter()
        .any(|dir| FILES.iter().any(|name| dir.join(name).is_file()))
    {
        return true;
    }

    let settings = [
        pi_config::settings_file_in(agent_dir),
        pi_config::project_settings_file(cwd),
    ];
    settings.iter().any(|path| {
        pi_config::load_installed_packages_at(path)
            .iter()
            .any(|spec| is_pi_purge_spec(spec))
    })
}

/// Extra argv for `pi --mode rpc`. Empty when the user already has pi-purge.
pub fn pi_purge_extension_args(cwd: &Path) -> Vec<String> {
    pi_purge_extension_args_in(&pi_config::resolve_agent_dir(), cwd)
}

pub fn pi_purge_extension_args_in(agent_dir: &Path, cwd: &Path) -> Vec<String> {
    if pi_purge_loaded_by_pi(agent_dir, cwd) {
        return Vec::new();
    }
    match ensure_pi_purge(agent_dir) {
        Ok(path) => vec![
            "--extension".to_string(),
            path.to_string_lossy().into_owned(),
        ],
        Err(err) => {
            warn!(error = %err, "failed to materialize bundled pi-purge");
            Vec::new()
        }
    }
}

/// Package name or `settings.json` spec for the extension the client ships.
pub fn is_pi_purge_package(name: &str) -> bool {
    let name = name.trim();
    name == "pi-purge" || name == "npm:pi-purge" || name.starts_with("npm:pi-purge@")
}

/// Standalone extension file that would duplicate the built-in copy.
pub fn is_pi_purge_extension_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("pi-purge.ts")
                || name.eq_ignore_ascii_case("pi-purge.js")
                || name.eq_ignore_ascii_case("pi-purge.mjs")
        })
}

fn is_pi_purge_spec(spec: &str) -> bool {
    is_pi_purge_package(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("pi-desktop-{label}-{nanos}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn materializes_extension_when_user_has_none() {
        let agent = TempDir::new("purge-agent");
        let cwd = TempDir::new("purge-cwd");
        let args = pi_purge_extension_args_in(&agent.0, &cwd.0);
        assert_eq!(args[0], "--extension");
        let written = fs::read_to_string(&args[1]).unwrap();
        assert!(written.contains("export default function piPurge"));
        assert_eq!(written, PI_PURGE_SOURCE);

        fs::write(&args[1], "stale").unwrap();
        let again = pi_purge_extension_args_in(&agent.0, &cwd.0);
        assert_eq!(fs::read_to_string(&again[1]).unwrap(), PI_PURGE_SOURCE);
    }

    #[test]
    fn skips_when_standalone_file_or_package_is_already_present() {
        let agent = TempDir::new("purge-installed-agent");
        let cwd = TempDir::new("purge-installed-cwd");
        let ext_dir = agent.0.join("extensions");
        fs::create_dir_all(&ext_dir).unwrap();
        fs::write(ext_dir.join("pi-purge.ts"), "export default function() {}").unwrap();
        assert!(pi_purge_extension_args_in(&agent.0, &cwd.0).is_empty());

        let _ = fs::remove_file(ext_dir.join("pi-purge.ts"));
        fs::write(
            agent.0.join("settings.json"),
            r#"{ "packages": ["npm:pi-purge"] }"#,
        )
        .unwrap();
        assert!(pi_purge_extension_args_in(&agent.0, &cwd.0).is_empty());

        fs::write(
            agent.0.join("settings.json"),
            r#"{ "packages": ["npm:pi-subagents"] }"#,
        )
        .unwrap();
        assert_eq!(
            pi_purge_extension_args_in(&agent.0, &cwd.0).first().map(String::as_str),
            Some("--extension")
        );
    }
}
