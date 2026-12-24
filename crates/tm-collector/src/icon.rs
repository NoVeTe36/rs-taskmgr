use std::ffi::OsStr;

/// A square picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    /// Pixels in a row, and rows.
    pub size: u32,
    /// Blue, green, red and alpha of each pixel, from the top. The colors are not multiplied by
    /// the alpha.
    pub bgra: Vec<u8>,
}

/// Reads the icons of program files. Can be slow, above all for files on another computer.
pub trait IconSource {
    /// `None` if the file has no icon, or cannot be read.
    fn icon(&mut self, path: &OsStr) -> Option<Icon>;
}

/// Makes the source. Runs on the thread that then reads the icons, and only there.
pub type OpenIcons = Box<dyn FnOnce() -> Option<Box<dyn IconSource>> + Send>;
