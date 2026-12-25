//! Pictures from the vault, read and decoded in the background.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{io, thread};

/// How long a picture is kept after it was last shown.
const KEEP: Duration = Duration::from_secs(60);
/// Larger pictures are scaled down, to keep memory use reasonable.
const MAX_SIDE: u32 = 2048;

pub enum Picture {
    Loading,
    Ready(TextureHandle),
    Failed(String),
}

type Loaded = (PathBuf, Result<ColorImage, String>);

struct Known {
    version: i64,
    picture: Picture,
    shown: Instant,
}

pub struct Images {
    known: HashMap<PathBuf, Known>,
    sender: mpsc::Sender<Loaded>,
    receiver: mpsc::Receiver<Loaded>,
}

impl Default for Images {
    fn default() -> Images {
        let (sender, receiver) = mpsc::channel();
        Images { known: HashMap::new(), sender, receiver }
    }
}

pub fn is_picture(path: &str) -> bool {
    let extension = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
}

impl Images {
    /// `version` changes when the file does, which loads it again.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path, version: i64) -> &Picture {
        while let Ok((path, result)) = self.receiver.try_recv() {
            let picture = match result {
                Ok(image) => Picture::Ready(ctx.load_texture(path.to_string_lossy(), image, TextureOptions::LINEAR)),
                Err(e) => Picture::Failed(e),
            };
            if let Some(known) = self.known.get_mut(&path) {
                known.picture = picture;
            }
        }
        let now = Instant::now();
        if self.known.get(path).is_none_or(|k| k.version != version) {
            self.known.retain(|_, k| now - k.shown < KEEP);
            self.known.insert(path.to_owned(), Known { version, picture: Picture::Loading, shown: now });
            let (path, sender, ctx) = (path.to_owned(), self.sender.clone(), ctx.clone());
            thread::spawn(move || {
                let result = read(&path).map_err(|e| e.to_string());
                let _ = sender.send((path, result));
                ctx.request_repaint();
            });
        }
        let known = self.known.get_mut(path).unwrap();
        known.shown = now;
        &known.picture
    }
}

fn read(path: &Path) -> io::Result<ColorImage> {
    let image = image::ImageReader::open(path)?.with_guessed_format()?.decode().map_err(io::Error::other)?;
    let image = if image.width().max(image.height()) > MAX_SIDE { image.thumbnail(MAX_SIDE, MAX_SIDE) } else { image };
    let image = image.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], &image))
}
