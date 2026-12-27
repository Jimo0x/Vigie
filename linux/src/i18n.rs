//! The interface's texts. Every text gives its French and its English form in
//! one place, so a missing translation does not compile.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub fn parse(tag: &str) -> Option<Self> {
        match tag
            .split(['_', '-', '.'])
            .next()?
            .to_ascii_lowercase()
            .as_str()
        {
            "fr" => Some(Self::Fr),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    /// The session's language, English when it is neither of the two.
    pub fn system() -> Self {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .and_then(|value| Self::parse(&value))
            .unwrap_or(Self::En)
    }

    pub fn t(self, fr: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Fr => fr,
            Self::En => en,
        }
    }

    /// `1,5` in French, `1.5` in English.
    pub fn number(self, value: f64, decimals: usize) -> String {
        let text = format!("{value:.decimals$}");
        match self {
            Self::Fr => text.replace('.', ","),
            Self::En => text,
        }
    }

    pub fn bytes(self, bytes: u64) -> String {
        let units = match self {
            Self::Fr => ["o", "Kio", "Mio", "Gio", "Tio"],
            Self::En => ["B", "KiB", "MiB", "GiB", "TiB"],
        };
        let mut value = bytes as f64;
        let mut unit = 0;
        while value >= 1024. && unit < units.len() - 1 {
            value /= 1024.;
            unit += 1;
        }
        format!(
            "{} {}",
            self.number(value, usize::from(unit > 0)),
            units[unit]
        )
    }

    pub fn duration(self, seconds: u64) -> String {
        let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
        let day = self.t("j", "d");
        if days > 0 {
            format!("{days} {day} {hours} h {minutes} min")
        } else if hours > 0 {
            format!("{hours} h {minutes} min")
        } else if minutes > 0 {
            format!("{minutes} min {} s", seconds % 60)
        } else {
            format!("{seconds} s")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lang::{self, En, Fr};

    #[test]
    fn tags_and_formats() {
        assert_eq!(Lang::parse("fr_FR.UTF-8"), Some(Fr));
        assert_eq!(Lang::parse("EN"), Some(En));
        assert_eq!(Lang::parse("C.UTF-8"), None);
        assert_eq!(Fr.bytes(1536), "1,5 Kio");
        assert_eq!(En.bytes(512), "512 B");
        assert_eq!(Fr.duration(90_061), "1 j 1 h 1 min");
        assert_eq!(En.duration(61), "1 min 1 s");
        assert_eq!(Fr.duration(12), "12 s");
    }
}
