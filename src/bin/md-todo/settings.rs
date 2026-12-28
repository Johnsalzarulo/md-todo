//! What the window remembers between runs: how the lists are laid out, and the text size.
//!
//! One file, one line a setting, written `name = value`. It is kept apart from the todo
//! folder, which holds only tasks.

use std::io;
use std::path::{Path, PathBuf};

use crate::app::{Layout, TEXT_SIZE, TEXT_SIZES};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub layout: Layout,
    /// One of [`TEXT_SIZES`].
    pub text_size: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            layout: Layout::Default,
            text_size: TEXT_SIZE,
        }
    }
}

/// Where the settings are kept: with the user's other app settings, unless the
/// `MD_TODO_SETTINGS` environment variable names another file.
pub fn default_file() -> Option<PathBuf> {
    if let Some(file) = std::env::var_os("MD_TODO_SETTINGS").filter(|file| !file.is_empty()) {
        return Some(PathBuf::from(file));
    }
    let home = std::env::home_dir()?;
    let folder = match cfg!(target_os = "macos") {
        true => home.join("Library/Application Support"),
        false => match std::env::var_os("XDG_CONFIG_HOME") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => home.join(".config"),
        },
    };
    Some(folder.join("md-todo").join("settings"))
}

/// The settings saved in `file`. A setting the file does not have, or that it gives a value
/// the window does not know, is as the window starts without a file.
pub fn read(file: &Path) -> Settings {
    let mut settings = Settings::default();
    let Ok(text) = std::fs::read_to_string(file) else {
        return settings;
    };
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "view" => settings.layout = Layout::named(value).unwrap_or(settings.layout),
            "text" => {
                let size = value.parse().ok().filter(|size| TEXT_SIZES.contains(size));
                settings.text_size = size.unwrap_or(settings.text_size);
            }
            _ => {}
        }
    }
    settings
}

/// Saves the settings in `file`, making its folder if it is missing.
pub fn write(file: &Path, settings: Settings) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let text = format!("view = {}\ntext = {}\n", settings.layout.name(), settings.text_size);
    std::fs::write(file, text)
}
