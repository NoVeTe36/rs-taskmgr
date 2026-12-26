use gpui::{Rgba, WindowAppearance, rgb, rgba};
use tm_core::Series;

use crate::heat::LEVELS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Behind the top row, the tiles and the bottom row, unless Windows draws its own material there.
    pub window: Rgba,
    /// Behind the table and the tiles.
    pub background: Rgba,
    /// Behind the panel at the right, menus and strips.
    pub panel: Rgba,
    /// Behind text fields and groups of buttons.
    pub control: Rgba,
    /// The pressed button of a group.
    pub chosen: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub accent: Rgba,
    /// Text on `accent`.
    pub on_accent: Rgba,
    /// Behind a message about something wrong.
    pub warning: Rgba,
    /// Behind the lines of a chart.
    pub chart: Rgba,
    pub grid: Rgba,
    /// Behind the number of a processor, as high as it is busy.
    pub core: Rgba,
    /// Behind a number of the table, from little to much.
    pub heat: [Rgba; LEVELS],
    cpu: Rgba,
    memory: Rgba,
    disk: Rgba,
    network: Rgba,
    gpu: Rgba,
}

impl Theme {
    pub fn of(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self {
                window: rgb(0xf3f3f3),
                background: rgb(0xfbfbfb),
                panel: rgb(0xf3f3f3),
                control: rgb(0xededed),
                chosen: rgb(0xffffff),
                border: rgb(0xe0e0e0),
                text: rgb(0x1b1b1b),
                muted: rgb(0x5c5c5c),
                hover: rgba(0x0000000d),
                selected: rgba(0x0000001a),
                accent: rgb(0x005fb8),
                on_accent: rgb(0xffffff),
                warning: rgb(0xfff4ce),
                chart: rgb(0xffffff),
                grid: rgb(0xebebeb),
                core: rgb(0xa5d7f0),
                heat: [0x00000000, 0xe5f3fbff, 0xcbe8f7ff, 0xa5d7f0ff, 0x7cc3e8ff].map(rgba),
                cpu: rgb(0x0072b2),
                memory: rgb(0x7d3fc4),
                disk: rgb(0x2e7d32),
                network: rgb(0xb45309),
                gpu: rgb(0xc2255c),
            },
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self {
                window: rgb(0x202020),
                background: rgb(0x272727),
                panel: rgb(0x2d2d2d),
                control: rgb(0x323232),
                chosen: rgb(0x474747),
                border: rgb(0x3a3a3a),
                text: rgb(0xffffff),
                muted: rgb(0xc8c8c8),
                hover: rgba(0xffffff0f),
                selected: rgba(0xffffff1f),
                accent: rgb(0x4cc2ff),
                on_accent: rgb(0x10242f),
                warning: rgb(0x433519),
                chart: rgb(0x1f1f1f),
                grid: rgb(0x383838),
                core: rgb(0x21566f),
                heat: [0x00000000, 0x23333dff, 0x24424fff, 0x265468ff, 0x286a86ff].map(rgba),
                cpu: rgb(0x4cc2ff),
                memory: rgb(0xc39bff),
                disk: rgb(0x7bd88f),
                network: rgb(0xf2a65a),
                gpu: rgb(0xff8fb1),
            },
        }
    }

    /// Of a chart. The same for every disk, and for every graphics adapter.
    pub fn series(&self, series: Series) -> Rgba {
        match series {
            Series::Cpu => self.cpu,
            Series::Memory => self.memory,
            Series::Disk(_) | Series::BusiestDisk => self.disk,
            Series::Network => self.network,
            Series::Gpu(_) | Series::BusiestGpu => self.gpu,
        }
    }
}
