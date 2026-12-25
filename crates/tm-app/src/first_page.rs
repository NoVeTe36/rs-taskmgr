//! `--page <word>`: where a window opens that takes the place of another one.
//!
//! Only that, in one of three words, is taken from the command line. Anything else is a normal start.

use std::ffi::{OsStr, OsString};

use tm_ui::Page;

const PAGE: &str = "--page";
const PAGES: [Page; 3] = [Page::Processes, Page::Performance, Page::Startup];

fn word(page: Page) -> &'static str {
    match page {
        Page::Processes => "processes",
        Page::Performance => "performance",
        Page::Startup => "startup",
    }
}

/// None of them needs quotes on a command line.
pub fn to_arguments(page: Page) -> [&'static str; 2] {
    [PAGE, word(page)]
}

/// `None` unless the arguments are as [`to_arguments`] writes them.
pub fn from_arguments(arguments: &[OsString]) -> Option<Page> {
    let known = |page: &Page| arguments == to_arguments(*page).map(OsStr::new);
    PAGES.into_iter().find(known)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<OsString> {
        text.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn page_round_trips() {
        for page in PAGES {
            let words = to_arguments(page);
            let is_plain = |word: &&str| !word.is_empty() && !word.contains([' ', '"', '\\']);
            assert!(words.iter().all(is_plain), "{words:?}");
            assert_eq!(from_arguments(&words.map(OsString::from)), Some(page));
        }
    }

    #[test]
    fn strange_arguments_are_a_normal_start() {
        for strange in [
            "",
            "--page",
            "startup",
            "--page Startup",
            "--page settings",
            "--page=startup",
            "startup --page",
            "--page startup --page",
            "--page startup performance",
            "--act end --process 8:9",
        ] {
            assert_eq!(from_arguments(&arguments(strange)), None, "{strange}");
        }
    }
}
