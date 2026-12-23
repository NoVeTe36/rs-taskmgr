//! The icons of the apps, read once each and kept while they are in use.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use async_channel::Receiver;
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use tm_collector::{Icon, OpenIcons};

/// More apps than run on most computers, in about 2 MB.
const LIMIT: usize = 512;

/// The folded path of a program: see [`Folded::app`](tm_core::Folded::app).
type App = Arc<OsStr>;

pub struct Icons {
    known: HashMap<App, Known>,
    /// Counts the uses, to tell which icon was not needed for longest.
    uses: u64,
    wanted: Sender<(App, Arc<OsStr>)>,
}

struct Known {
    /// `None` while the file is being read, and also if it has no icon.
    image: Option<Arc<RenderImage>>,
    last_use: u64,
}

/// An icon that was read, or that is not there.
pub type Found = (App, Option<Icon>);

impl Icons {
    /// Starts the thread that reads icons. It opens the source only for the first icon, and ends
    /// with this.
    pub fn start(open: OpenIcons) -> io::Result<(Self, Receiver<Found>)> {
        let (wanted, wishes) = mpsc::channel::<(App, Arc<OsStr>)>();
        let (send, found) = async_channel::unbounded();
        thread::Builder::new().name("icons".into()).spawn(move || {
            let Ok(first) = wishes.recv() else {
                return;
            };
            let Some(mut source) = open() else {
                return;
            };
            for (app, path) in std::iter::once(first).chain(wishes) {
                let icon = source.icon(&path);
                if send.try_send((app, icon)).is_err() {
                    return;
                }
            }
        })?;
        let icons = Self {
            known: HashMap::new(),
            uses: 0,
            wanted,
        };
        Ok((icons, found))
    }

    /// The icon, if it is here. Asks for it the first time, and never waits.
    pub fn get(&mut self, app: &App, path: &Arc<OsStr>) -> Option<Arc<RenderImage>> {
        self.uses += 1;
        if let Some(known) = self.known.get_mut(app) {
            known.last_use = self.uses;
            return known.image.clone();
        }
        // Fails only if the thread could not open its source. Then there are no icons.
        let _ = self.wanted.send((app.clone(), path.clone()));
        let known = Known {
            image: None,
            last_use: self.uses,
        };
        self.known.insert(app.clone(), known);
        None
    }

    /// Keeps an icon. Returns the ones that have to go for it, which the window still holds.
    #[must_use]
    pub fn keep(&mut self, (app, icon): Found) -> Vec<Arc<RenderImage>> {
        let image = icon.and_then(to_image);
        if let Some(known) = self.known.get_mut(&app) {
            known.image = image;
        }
        let mut gone = Vec::new();
        while self.known.len() > LIMIT {
            let oldest = self.known.iter().min_by_key(|(_, known)| known.last_use);
            let Some(app) = oldest.map(|(app, _)| app.clone()) else {
                break;
            };
            gone.extend(self.known.remove(&app).and_then(|known| known.image));
        }
        gone
    }
}

/// GPUI wants the colors in the order that Windows gives them, in spite of the name of the type.
fn to_image(icon: Icon) -> Option<Arc<RenderImage>> {
    let pixels = RgbaImage::from_raw(icon.size, icon.size, icon.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(number: usize) -> App {
        OsStr::new(&format!("{number}.exe")).into()
    }

    fn icon() -> Option<Icon> {
        Some(Icon {
            size: 1,
            bgra: vec![0; 4],
        })
    }

    #[test]
    fn cache_has_a_limit() {
        let (mut icons, _found) = Icons::start(Box::new(|| None)).unwrap();
        for number in 0..LIMIT {
            assert!(icons.get(&name(number), &name(number)).is_none());
            assert!(icons.keep((name(number), icon())).is_empty());
        }
        // The first one is in use again, so the second one is the oldest.
        let second = icons.known[&name(1)].image.clone();
        assert!(icons.get(&name(0), &name(0)).is_some());
        assert!(icons.get(&name(LIMIT), &name(LIMIT)).is_none());
        let gone = icons.keep((name(LIMIT), icon()));
        assert_eq!(gone, Vec::from_iter(second));
        assert_eq!(icons.known.len(), LIMIT);
        assert!(icons.known.contains_key(&name(0)));
        assert!(!icons.known.contains_key(&name(1)));
    }

    #[test]
    fn broken_picture_is_no_icon() {
        let broken = Icon {
            size: 32,
            bgra: vec![0; 4],
        };
        assert!(to_image(broken).is_none());
    }
}
