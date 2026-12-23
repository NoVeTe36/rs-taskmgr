use std::ffi::OsStr;
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization;

/// The name and the path of a process, ready to compare whatever the case.
///
/// Folding takes longer than everything else that is done to a row, so it is done once for each
/// process and not each time somebody types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folded {
    /// The name in lower case. Accents are always part of their letter (Unicode NFC).
    pub name: Arc<str>,
    /// Equal for processes of the same app: the path in lower case, or the name without a path.
    pub app: Arc<OsStr>,
}

impl Folded {
    #[must_use]
    pub fn new(name: &OsStr, image_path: Option<&OsStr>) -> Self {
        Self {
            name: fold(&name.to_string_lossy()).into(),
            app: lowercase(image_path.unwrap_or(name)),
        }
    }
}

/// Makes text comparable with [`Folded::name`].
pub(crate) fn fold(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

/// Text that is not valid Unicode stays as it is, so that two different paths never become one.
fn lowercase(text: &OsStr) -> Arc<OsStr> {
    match text.to_str() {
        Some(text) => OsStr::new(&text.to_lowercase()).into(),
        None => text.into(),
    }
}
