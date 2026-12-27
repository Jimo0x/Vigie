//! What the user chose, kept in `$XDG_CONFIG_HOME/vigie/settings.json`.

use crate::i18n::Lang;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// None until the first start has asked.
    pub lang: Option<Lang>,
    /// Ask for the language at every start, not only at the first one.
    pub ask_lang: bool,
    pub theme: Theme,
    pub interval_ms: u64,
    /// Whether the history is written to the disk, and for how many days.
    pub record: bool,
    pub keep_days: u64,
    pub alerts: bool,
    pub alert_cpu: f32,
    pub alert_memory: f32,
    pub alert_temperature: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lang: None,
            ask_lang: false,
            theme: Theme::System,
            interval_ms: 1500,
            record: true,
            keep_days: 7,
            alerts: false,
            alert_cpu: 90.,
            alert_memory: 90.,
            alert_temperature: 90.,
        }
    }
}

/// `$XDG_CONFIG_HOME`, or `~/.config`.
pub fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
}

fn path() -> Option<PathBuf> {
    Some(config_dir()?.join("vigie/settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let text = path().and_then(|path| fs::read_to_string(path).ok());
        let mut settings: Self = text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        // The file may have been edited by hand.
        settings.interval_ms = settings.interval_ms.clamp(500, 10_000);
        settings.keep_days = settings.keep_days.clamp(1, 365);
        settings
    }

    pub fn save(&self) -> io::Result<()> {
        let path = path().ok_or_else(|| io::Error::other("HOME"))?;
        fs::create_dir_all(path.parent().expect("a file in a folder"))?;
        write_whole(&path, &serde_json::to_string_pretty(self)?)
    }
}

/// Writes beside `path`, then renames: a full disk never leaves half a file.
pub fn write_whole(path: &std::path::Path, text: &str) -> io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".new");
    fs::write(&partial, text)?;
    fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_files_keep_their_choices_and_take_new_defaults() {
        let read: Settings = serde_json::from_str(r#"{"lang":"fr","gone":1}"#).unwrap();
        assert_eq!(read.lang, Some(Lang::Fr));
        assert_eq!(read.interval_ms, Settings::default().interval_ms);
        let text = serde_json::to_string(&read).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), read);
    }
}
