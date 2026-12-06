//! Language names for a video's sound tracks (the Download video dialog's Sound list), from
//! `crates/app/assets/languages.tsv` (read by build.rs).

/// A row of the table: the English name and the language's own name.
pub struct Info {
    pub english: &'static str,
    pub native: &'static str,
}

type Row = (&'static str, &'static str, &'static str);
static TABLE: &[Row] = include!(concat!(env!("OUT_DIR"), "/languages.rs"));

/// The table's row for language `base` (`zh`, `pt`; #1961: a video's sound): its own row,
/// else its first with a region or script (`zh-hans`).
pub fn info_of_language(base: &str) -> Option<Info> {
    info(base).or_else(|| {
        let prefix = format!("{}-", base.to_ascii_lowercase());
        TABLE
            .iter()
            .find(|r| r.0.to_ascii_lowercase().starts_with(&prefix))
            .and_then(|r| info(r.0))
    })
}

/// The table's row for `code` (any case).
pub fn info(code: &str) -> Option<Info> {
    TABLE
        .iter()
        .find(|r| r.0.eq_ignore_ascii_case(code))
        .map(|&(_, english, native)| Info { english, native })
}
