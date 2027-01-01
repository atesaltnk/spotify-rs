//! The language of the interface: Turkish or English.
//!
//! The texts of the `.slint` files are Turkish and marked with `@tr`; their English versions are in
//! `lang/en/LC_MESSAGES/*.po` and are built into the exe. The texts the program makes itself have both
//! versions side by side: `t("Ara", "Search")`, or `tr!("{n} şarkı", "{n} songs")` with values in them.
//! The language is chosen once, at startup, because many texts are kept with the data they belong to;
//! a change in the settings applies after a restart. The setup wizard uses this file as well.

/// Whether the interface is in English.
#[cfg(not(test))]
mod flag {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ENGLISH: AtomicBool = AtomicBool::new(false);
    pub fn get() -> bool {
        ENGLISH.load(Ordering::Relaxed)
    }
    pub fn set(on: bool) {
        ENGLISH.store(on, Ordering::Relaxed);
    }
}

/// Tests run side by side in one process: each has a language of its own.
#[cfg(test)]
mod flag {
    use std::cell::Cell;
    thread_local!(static ENGLISH: Cell<bool> = const { Cell::new(false) });
    pub fn get() -> bool {
        ENGLISH.get()
    }
    pub fn set(on: bool) {
        ENGLISH.set(on);
    }
}

pub use flag::{get as en, set};

/// "tr" or "en", as in `settings.json` and in the addresses of Spotify's covers.
#[allow(dead_code)] // the setup wizard has no use for it
pub fn code() -> &'static str {
    if en() { "en" } else { "tr" }
}

/// The text in the language of the interface.
pub fn t(tr: &'static str, eng: &'static str) -> &'static str {
    if en() { eng } else { tr }
}

/// `format!` in the language of the interface.
macro_rules! tr {
    ($tr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::en() { format!($en $(, $arg)*) } else { format!($tr $(, $arg)*) }
    };
}

/// Selects the language for the `.slint` texts too; a component must exist by then.
pub fn show() {
    let _ = slint::select_bundled_translation(if en() { "en" } else { "" });
}

/// Which language to start in, from the text of `settings.json`: the one that was chosen, or else
/// Turkish, which was the only one before there was a choice. Without settings, that of Windows.
pub fn wanted(settings: Option<&str>) -> bool {
    let Some(text) = settings else { return windows_language() != TURKISH };
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    text.contains("\"lang\":\"en\"")
}

const TURKISH: u16 = 0x1F;

/// The primary language of the Windows interface.
#[cfg(windows)]
fn windows_language() -> u16 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetUserDefaultUILanguage() -> u16;
    }
    GetUserDefaultUILanguage() & 0x3FF
}

#[cfg(not(windows))]
fn windows_language() -> u16 {
    match std::env::var("LANG") {
        Ok(l) if l.starts_with("tr") => TURKISH,
        _ => 0x09,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_language_wins() {
        assert!(wanted(Some(r#"{"volume":0.5,"lang":"en"}"#)));
        assert!(wanted(Some("{\n  \"lang\": \"en\"\n}")));
        assert!(!wanted(Some(r#"{"lang":"tr"}"#)));
        // Settings from before there was a choice.
        assert!(!wanted(Some(r#"{"volume":0.5}"#)));
    }

    #[test]
    fn both_texts() {
        let n = 3;
        assert_eq!(tr!("{n} şarkı, {}", "{n} songs, {}", 7), "3 şarkı, 7");
        set(true);
        assert_eq!(tr!("{n} şarkı, {}", "{n} songs, {}", 7), "3 songs, 7");
        assert_eq!((t("Ara", "Search"), code()), ("Search", "en"));
    }

    /// Every text of the `.slint` files has its English version, with the same places for values, and
    /// there are none left over.
    #[test]
    fn nothing_is_left_untranslated() {
        let app = [
            include_str!("../ui/app.slint"),
            include_str!("../ui/extra.slint"),
            include_str!("../ui/menus.slint"),
            include_str!("../ui/panel.slint"),
            include_str!("../ui/parts.slint"),
            include_str!("../ui/icons.slint"),
            include_str!("../ui/state.slint"),
        ];
        check(&app, include_str!("../lang/en/LC_MESSAGES/spotify-rs.po"));
        check(&[include_str!("../installer/ui/setup.slint")], include_str!("../lang/en/LC_MESSAGES/spotify-rs-setup.po"));
    }

    fn check(files: &[&'static str], po: &'static str) {
        // `@tr("text", …)` or `@tr("context" => "text")`; the context tells equal texts apart.
        let text = |s: &'static str| {
            let first = first_literal(s);
            let rest = s[first.len() + 1..].trim_start();
            rest.strip_prefix("=> \"").map_or(first, first_literal)
        };
        let mut used: Vec<&str> = files.iter().flat_map(|f| f.split("@tr(\"").skip(1)).map(text).collect();
        used.sort_unstable();
        used.dedup();
        let mut known: Vec<&str> = Vec::new();
        for entry in po.split("\nmsgid \"").skip(1).filter(|e| !e.starts_with('"')) {
            let id = first_literal(entry);
            let text = entry.split_once("\nmsgstr \"").map(|x| first_literal(x.1)).unwrap_or_default();
            assert!(!text.is_empty(), "no English text for \"{id}\"");
            assert_eq!(id.matches('{').count(), text.matches('{').count(), "values in \"{id}\"");
            known.push(id);
        }
        known.sort_unstable();
        known.dedup();
        let missing: Vec<_> = used.iter().filter(|u| !known.contains(u)).collect();
        let extra: Vec<_> = known.iter().filter(|k| !used.contains(k)).collect();
        assert!(missing.is_empty() && extra.is_empty(), "missing: {missing:#?}, not used: {extra:#?}");
        // A Turkish text that nobody marked.
        for line in files.iter().flat_map(|f| f.lines()) {
            let mut rest = line.split("//").next().unwrap_or_default();
            while let Some((before, after)) = rest.split_once('"') {
                let text = first_literal(after);
                let marked = before.ends_with("@tr(") || before.ends_with("=> ") || text == "Türkçe";
                assert!(marked || !text.contains(|c| "çğıöşüÇĞİÖŞÜ".contains(c)), "not marked: {line}");
                rest = after.get(text.len() + 1..).unwrap_or_default();
            }
        }
    }

    /// Up to the quote that ends the text.
    fn first_literal(s: &str) -> &str {
        let mut last = ' ';
        let end = s.find(|c| {
            let is_end = c == '"' && last != '\\';
            last = c;
            is_end
        });
        &s[..end.unwrap_or(s.len())]
    }
}
