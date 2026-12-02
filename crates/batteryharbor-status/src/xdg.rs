//! Where the state file lives, for every process that reads or writes it.
//!
//! The CLI and the daemon must agree on one path, or `batteryharbor config set` would edit a
//! file the daemon never reads. `$XDG_STATE_HOME` is the spec's home for exactly this kind of
//! data (it survives across sessions but is not user-edited configuration); `~/.local/state`
//! is the documented fallback when the variable is unset.

use std::path::{Path, PathBuf};

pub fn state_dir() -> std::io::Result<PathBuf> {
    let base = match std::env::var_os("XDG_STATE_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => home()?.join(".local/state"),
    };
    Ok(base.join("batteryharbor"))
}

pub fn state_path() -> std::io::Result<PathBuf> {
    Ok(state_dir()?.join("state.json"))
}

fn home() -> std::io::Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "HOME is not set; set XDG_STATE_HOME",
            )
        })
}

/// A `Path` for display, with the home directory shortened to `~`.
pub fn display_path(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) => match path.strip_prefix(&home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        },
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_file_is_named_for_the_app() {
        let dir = state_dir().expect("state dir");
        assert!(dir.ends_with("batteryharbor"));
        assert!(
            state_path()
                .expect("state path")
                .ends_with("batteryharbor/state.json")
        );
    }

    #[test]
    fn the_home_directory_is_shortened_for_display() {
        if let Some(home) = std::env::var_os("HOME") {
            let path = PathBuf::from(home).join(".local/state/batteryharbor/state.json");
            assert!(display_path(&path).starts_with("~/"));
        }
    }
}
