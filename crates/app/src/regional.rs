//! How dates and times are written (Options → Regional): as the system's region writes them
//! (Windows' region settings, elsewhere the language's convention), or the user's own choice of
//! date order, 12- or 24-hour clock and first day of the week. The download list, the
//! Scheduler's date and time boxes and its calendar read it here.

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

/// The order of a date's day, month and year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateOrder {
    Dmy,
    #[default]
    Mdy,
    Ymd,
}

/// What Options → Regional holds (saved in the settings by these names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Regional {
    /// Write dates and times the user's way rather than the system's.
    pub custom: bool,
    pub order: DateOrder,
    pub clock24: bool,
    /// The first day of the week, 0 = Sunday … 6 = Saturday.
    pub week_start: u8,
}

impl Default for Regional {
    fn default() -> Self {
        let system = system();
        Regional {
            custom: false,
            ..system
        }
    }
}

/// The formats in use: the custom ones, or the system's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats {
    /// The user's own choice (else the system's).
    pub custom: bool,
    pub order: DateOrder,
    pub clock24: bool,
    pub week_start: u8,
}

static CURRENT: RwLock<Option<Formats>> = RwLock::new(None);

/// Use `r` from now on (the settings loaded, or Options → OK).
pub fn set(r: &Regional) {
    *CURRENT.write().unwrap() = Some(effective(r));
}

pub fn effective(r: &Regional) -> Formats {
    let custom = r.custom;
    let r = if r.custom { *r } else { system() };
    Formats {
        custom,
        order: r.order,
        clock24: r.clock24,
        week_start: r.week_start.min(6),
    }
}

/// The system's region formats: native settings on Windows and macOS, or the locale environment
/// (`LC_ALL`, `LC_TIME`, `LANG`): the United States and a few others month first and 12-hour,
/// East Asia and Hungary year first, the rest day first and 24-hour.
pub fn system() -> Regional {
    if let Some((order, clock24, week_start)) = crate::win32::region_formats() {
        return Regional {
            custom: false,
            order,
            clock24,
            week_start,
        };
    }
    let lang = ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let lang = lang.split('.').next().unwrap_or("").replace('-', "_");
    let us_like = ["en_us", "en_ph", "en_ca", "es_us"].contains(&lang.as_str());
    let year_first = ["ja", "zh", "ko", "hu", "lt", "mn"]
        .iter()
        .any(|p| lang.starts_with(p));
    Regional {
        custom: false,
        order: if us_like {
            DateOrder::Mdy
        } else if year_first {
            DateOrder::Ymd
        } else {
            DateOrder::Dmy
        },
        clock24: !(us_like || lang.starts_with("en_au") || lang.starts_with("en_in")),
        week_start: if us_like || lang.starts_with("ja") || lang.starts_with("he") {
            0
        } else {
            1
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_formats_win_over_the_system() {
        let r = Regional {
            custom: true,
            order: DateOrder::Ymd,
            clock24: true,
            week_start: 9,
        };
        let f = effective(&r);
        assert_eq!(f.order, DateOrder::Ymd);
        assert!(f.clock24);
        assert_eq!(f.week_start, 6, "clamped to a weekday");
        let system = system();
        let auto = effective(&Regional { custom: false, ..r });
        assert_eq!(auto.order, system.order, "not custom: the system's");
    }
}
