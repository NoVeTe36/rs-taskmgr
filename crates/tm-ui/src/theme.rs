use gpui::{Rgba, WindowAppearance, rgb};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub background: Rgba,
    /// Behind headers and strips.
    pub panel: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub accent: Rgba,
    /// Behind a message about something wrong.
    pub warning: Rgba,
}

impl Theme {
    pub fn of(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self {
                background: rgb(0xffffff),
                panel: rgb(0xf3f3f3),
                border: rgb(0xe0e0e0),
                text: rgb(0x1b1b1b),
                muted: rgb(0x5c5c5c),
                hover: rgb(0xf0f0f0),
                selected: rgb(0xcce4f7),
                accent: rgb(0x005fb8),
                warning: rgb(0xfff4ce),
            },
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self {
                background: rgb(0x1e1e1e),
                panel: rgb(0x2a2a2a),
                border: rgb(0x3a3a3a),
                text: rgb(0xf2f2f2),
                muted: rgb(0xb4b4b4),
                hover: rgb(0x2f2f2f),
                selected: rgb(0x264f73),
                accent: rgb(0x60cdff),
                warning: rgb(0x433519),
            },
        }
    }
}
