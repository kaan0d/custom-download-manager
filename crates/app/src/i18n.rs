//! The text entry point. Custom Download Manager's interface is English: every text goes through
//! here (`i18n/en.tsv` lists the source texts, tools/i18n/extract.py), so a text is found and
//! changed in one place.
//!
//! `t("Options")` for a label, `tc("menu", "&Options")` where the same English has different
//! meanings, `tn(n, "{n} file", "{n} files")` for counts. Text that is data (file names,
//! addresses, paths) is never looked up; inside a sentence it is wrapped in `ltr()` or `isolate()`
//! so a file name in a right-to-left script can't reorder the words around it.

use std::sync::OnceLock;

use craft_i18n::{Digits, Format, Region};

/// Numbers as the system region writes them when it is English (a separator the user set in
/// Windows), else as CLDR writes English: `1,234.5`.
fn format() -> &'static Format {
    static F: OnceLock<Format> = OnceLock::new();
    F.get_or_init(|| {
        let system = Region::system();
        let english = system
            .numbers
            .split(['-', '_'])
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case("en"));
        if english {
            Format::new(&system, Digits::Locale)
        } else {
            Format::from_tag("en")
        }
    })
}

/// Marks `source` for the catalog (tools/i18n/extract.py) where the text is used later, e.g. a
/// menu label chosen here and drawn when the menu is. Returns it unchanged.
pub const fn mark(source: &'static str) -> &'static str {
    source
}

/// `source`, the text itself.
pub fn t(source: &str) -> &str {
    source
}

/// `source` in `context` (the same English with different meanings).
pub fn tc<'a>(_context: &str, source: &'a str) -> &'a str {
    source
}

/// A count: `one` for 1, else `other`, with `{n}` filled in.
pub fn tn(n: u64, one: &str, other: &str) -> String {
    fmt(
        if n == 1 { one } else { other },
        &[("n", &ltr(&format().integer(n)))],
    )
}

/// Fill a template's `{name}` slots.
pub fn fmt(template: &str, args: &[(&str, &str)]) -> String {
    craft_i18n::fmt(template, args)
}

/// Data that reads left to right (a path, an address, a size, a date, a speed): a left-to-right
/// isolate, inside a sentence or alone.
pub fn ltr(value: &str) -> String {
    craft_i18n::ltr(value)
}

/// Data with a direction of its own (a file name, a description) shown alone where interface text
/// goes: a first-strong isolate, so an Arabic name reads right to left in the English window.
pub fn isolate(value: &str) -> String {
    craft_i18n::isolate(value)
}

/// Text MDM hands to the system to draw (#919): a window's title (the taskbar, its preview and
/// tip, Alt+Tab), the notification-area icon's tip, a file dialog's title. MDM's own drawing
/// keeps a file name or a number apart from the sentence around it with Unicode's isolates
/// (FSI, LRI, RLI … PDI: [`isolate`], [`ltr`], [`fmt`]), which Unicode added in 2013 and
/// Windows 10's shell draws as boxes. They go:
///
/// - in text that reads left to right throughout (no right-to-left letter), without a trace: there is no order to keep;
/// - elsewhere each isolate becomes the older controls that keep the same order, which Windows
///   has drawn as nothing since Windows 2000 (its text boxes offer them under "Insert Unicode
///   control character"): an embedding (LRE U+202A or RLE U+202B … PDF U+202C) in the value's
///   own direction, so a Hebrew name with a Latin ".txt" reads as it does in MDM, and the
///   surrounding text's mark (LRM U+200E, RLM U+200F) on each side of it, so a number or a
///   bracket next to it stays on its own side ("71%" before an English name in an Arabic
///   title). The text outside every isolate reads left to right, which the first mark also
///   tells a shell that finds a line's direction from its first letter.
///
/// What it gives has no isolate, so it gives that back as it is.
pub fn os_text(text: &str) -> String {
    // The paragraph reads left to right.
    let rtl = false;
    const LRI: char = '\u{2066}';
    const RLI: char = '\u{2067}';
    const FSI: char = '\u{2068}';
    const PDI: char = '\u{2069}';
    const PDF: char = '\u{202C}';
    let isolate_mark = |c: char| matches!(c, LRI | RLI | FSI | PDI);
    if !text.chars().any(isolate_mark) {
        return text.to_owned();
    }
    if !text.chars().any(|c| strong(c) == Some(true)) {
        return text.chars().filter(|c| !isolate_mark(*c)).collect();
    }
    let mark = |rtl: bool| if rtl { '\u{200F}' } else { '\u{200E}' };
    let embedding = |rtl: bool| if rtl { '\u{202B}' } else { '\u{202A}' };
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 12);
    // Each line starts left to right, whatever its first letter.
    out.push(mark(rtl));
    // The direction of each open isolate, the paragraph's first.
    let mut open = vec![rtl];
    for (i, &c) in chars.iter().enumerate() {
        // The direction of the text this character is in.
        let here = *open.last().unwrap_or(&rtl);
        match c {
            LRI | RLI | FSI => {
                let inner = match c {
                    LRI => false,
                    RLI => true,
                    _ => first_strong(&chars[i + 1..]).unwrap_or(here),
                };
                out.push(mark(here));
                out.push(embedding(inner));
                open.push(inner);
            }
            // A PDI with no isolate open closes nothing.
            PDI if open.len() > 1 => {
                open.pop();
                out.push(PDF);
                out.push(mark(*open.last().unwrap_or(&rtl)));
            }
            PDI => {}
            '\n' => {
                out.push(c);
                out.push(mark(rtl));
            }
            _ => out.push(c),
        }
    }
    // One left open ends with the text.
    while open.len() > 1 {
        open.pop();
        out.push(PDF);
        out.push(mark(*open.last().unwrap_or(&rtl)));
    }
    out
}

/// A letter's direction: right to left (Hebrew, Arabic, Syriac, Thaana…) `Some(true)`, left to
/// right `Some(false)`; digits, spaces and punctuation have none.
fn strong(c: char) -> Option<bool> {
    use unicode_bidi::{BidiClass, bidi_class};
    match bidi_class(c) {
        BidiClass::R | BidiClass::AL => Some(true),
        BidiClass::L => Some(false),
        _ => None,
    }
}

/// The direction of a first-strong isolate's first letter, `rest` starting right after its FSI:
/// isolates inside it are skipped, its PDI ends the search.
fn first_strong(rest: &[char]) -> Option<bool> {
    let mut depth = 0usize;
    for &c in rest {
        match c {
            '\u{2066}' | '\u{2067}' | '\u{2068}' => depth += 1,
            '\u{2069}' if depth == 0 => return None,
            '\u{2069}' => depth -= 1,
            _ if depth == 0 => {
                if let Some(rtl) = strong(c) {
                    return Some(rtl);
                }
            }
            _ => {}
        }
    }
    None
}

/// `s` as a sentence of its own: its first letter a capital. A failure's reason starts in lower
/// case to follow "Error: "; alone in a paragraph it starts as a sentence does (#701).
pub fn sentence_start(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out: String = first.to_uppercase().collect();
    out.push_str(chars.as_str());
    out
}

/// A whole number as IDM writes it: plain digits, `10200`.
pub fn integer(n: u64) -> String {
    n.to_string()
}

/// `v` with `decimals` digits after the decimal point, as IDM writes it: `1234.50`.
pub fn decimal(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}")
}

/// `ratio` as a percentage with `decimals` digits, as IDM writes it: `13.38%`.
pub fn percent(ratio: f64, decimals: usize) -> String {
    format!("{:.decimals$}%", 100.0 * ratio)
}

/// A row of `i18n/languages.tsv`: the English name and the language's own name.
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

/// The table's row for `code` (a catalog's locale, any case).
pub fn info(code: &str) -> Option<Info> {
    TABLE
        .iter()
        .find(|r| r.0.eq_ignore_ascii_case(code))
        .map(|&(_, english, native)| Info { english, native })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LRI: char = '\u{2066}';
    const FSI: char = '\u{2068}';
    const PDI: char = '\u{2069}';

    #[test]
    fn a_reason_alone_starts_as_a_sentence() {
        assert_eq!(
            sentence_start("the site sent a web page"),
            "The site sent a web page"
        );
        assert_eq!(sentence_start(""), "");
    }

    #[test]
    fn counts_take_their_form_and_number() {
        assert_eq!(tn(1, "{n} file", "{n} files"), "1 file");
        assert_eq!(tn(0, "{n} file", "{n} files"), "0 files");
        assert_eq!(
            craft_i18n::strip_isolates(&tn(10_200, "{n} file", "{n} files")),
            "10,200 files"
        );
    }

    #[test]
    fn data_goes_in_as_isolates() {
        // A path or an address reads left to right; a file name takes its own direction.
        assert_eq!(ltr(r"C:\dl\a.zip"), format!(r"{LRI}C:\dl\a.zip{PDI}"));
        assert_eq!(isolate("ملف.zip"), format!("{FSI}ملف.zip{PDI}"));
        // English text with English values gets no marks; an Arabic name in an English
        // sentence is isolated, so it can't reorder the sentence.
        assert_eq!(
            fmt("Delete \"{name}\"?", &[("name", "a.zip")]),
            "Delete \"a.zip\"?"
        );
        assert_eq!(
            fmt("Delete \"{name}\"?", &[("name", "ملف.zip")]),
            format!("Delete \"{FSI}ملف.zip{PDI}\"?")
        );
    }

    /// The order a shell shows `text` in, without the invisible marks: the Unicode Bidi
    /// Algorithm's, the paragraph reading left to right.
    fn shown(text: &str, rtl: Option<bool>) -> String {
        use unicode_bidi::{BidiInfo, Level};
        let level = rtl.map(|r| if r { Level::rtl() } else { Level::ltr() });
        let info = BidiInfo::new(text, level);
        let para = &info.paragraphs[0];
        info.reorder_line(para, para.range.clone())
            .chars()
            .filter(|c| {
                !matches!(*c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
            })
            .collect()
    }

    /// #919: what goes to the system has no isolate (Windows 10's taskbar drew them as boxes),
    /// and reads in the same order as MDM's own drawing of it.
    #[test]
    fn text_for_the_system_has_no_isolates_and_keeps_its_order() {
        let name = |n: &str| isolate(n);
        // The report's title: English, a Latin name. Only the isolates go.
        let title = format!("71% {}", name("TeraLace_1.2.3_universal.apk"));
        assert_eq!(os_text(&title), "71% TeraLace_1.2.3_universal.apk");
        // No isolate: untouched.
        assert_eq!(
            os_text("Custom Download Manager"),
            "Custom Download Manager"
        );
        assert_eq!(os_text("مدير التنزيل"), "مدير التنزيل");
        let cases = [
            // A Hebrew name in an English title: it can't pull "71%" over to its side.
            format!("71% {}", name("שלום (1).txt")),
            format!("{} 71%", name("שלום")),
            // An Arabic name with an isolate inside.
            format!("x {}", name(&format!("a {} b", ltr("1 2")))),
            // Counts and a folder in a tip, one per line (the notification area's icon).
            format!(
                "Custom Download Manager\n{}",
                fmt(
                    "{n} downloads, {file}",
                    &[("n", &ltr("3")), ("file", "ملف.zip")]
                )
            ),
        ];
        for text in &cases {
            let os = os_text(text);
            assert!(
                !os.chars().any(|c| ('\u{2066}'..='\u{2069}').contains(&c)),
                "{os:?}"
            );
            for line in text.split('\n').zip(os.split('\n')) {
                let mdm = shown(line.0, Some(false));
                assert_eq!(shown(line.1, Some(false)), mdm, "{text:?} as {os:?}");
                // A shell that finds the direction itself, from the first letter, too.
                if line.1.chars().any(|c| matches!(c, '\u{200E}' | '\u{200F}')) {
                    assert_eq!(shown(line.1, None), mdm, "{text:?} as {os:?}, by itself");
                }
            }
            // Given its own result, it gives it back.
            assert_eq!(os_text(&os), os);
        }
        // An isolate left open, a PDI that closes nothing.
        let odd = format!("{FSI}abc {PDI}{PDI}d {LRI}e");
        assert_eq!(os_text(&odd), "abc d e");
    }
}
