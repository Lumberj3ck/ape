//! Pictures from the vault, read and decoded in the background.

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use resvg::{tiny_skia, usvg};
use std::{io, thread};

/// How long a picture is kept after it was last shown.
const KEEP: Duration = Duration::from_secs(60);
/// Larger pictures are scaled down, to keep memory use reasonable.
const MAX_SIDE: u32 = 2048;

pub enum Picture {
    Loading,
    /// With its size, which can be smaller than the texture.
    Ready(TextureHandle, Vec2),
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
    matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg")
}

impl Images {
    /// `version` changes when the file does, which loads it again.
    pub fn get(&mut self, ctx: &egui::Context, path: &Path, version: i64) -> &Picture {
        while let Ok((path, result)) = self.receiver.try_recv() {
            let picture = match result {
                Ok(image) => {
                    let size = image.source_size;
                    Picture::Ready(ctx.load_texture(path.to_string_lossy(), image, TextureOptions::LINEAR), size)
                }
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

/// Draws an SVG picture. Files that it refers to are not read, since they could be anywhere.
fn draw(path: &Path) -> io::Result<ColorImage> {
    // Finding all fonts takes long, so it is done once, and only for pictures with text.
    static FONTS: std::sync::LazyLock<usvg::FontdbResolver> = std::sync::LazyLock::new(usvg::FontdbResolver::system);
    let image_href = usvg::ImageHrefResolver { resolve_string: Box::new(|_, _, _| None), ..Default::default() };
    let options = usvg::Options { max_depth: 200, ..Default::default() };
    let tree = usvg::Tree::from_data(&std::fs::read(path)?, &options, &usvg::Resolvers { image_href, font: &*FONTS }).map_err(io::Error::other)?;
    let size = tree.size();
    // Sharp on dense screens, too.
    let scale = (MAX_SIDE as f32 / size.width().max(size.height())).min(2.0);
    let side = |n: f32| (n * scale).round().clamp(1.0, MAX_SIDE as f32) as u32;
    let mut pixels = tiny_skia::Pixmap::new(side(size.width()), side(size.height())).ok_or(io::ErrorKind::InvalidData)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
    let mut image = ColorImage::from_rgba_premultiplied([pixels.width() as usize, pixels.height() as usize], pixels.data());
    image.source_size = egui::vec2(size.width(), size.height());
    Ok(image)
}

fn read(path: &Path) -> io::Result<ColorImage> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return draw(path);
    }
    let image = image::ImageReader::open(path)?.with_guessed_format()?.decode().map_err(io::Error::other)?;
    let full = egui::vec2(image.width() as f32, image.height() as f32);
    let image = if image.width().max(image.height()) > MAX_SIDE { image.thumbnail(MAX_SIDE, MAX_SIDE) } else { image };
    let image = image.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], &image).with_source_size(full))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings() {
        let d = tempfile::tempdir().unwrap();
        let try_it = |svg: &str| {
            let file = d.path().join("a.svg");
            std::fs::write(&file, svg).unwrap();
            read(&file)
        };
        let secret = d.path().join("b.png");
        image::RgbImage::from_pixel(4, 4, image::Rgb([255, 0, 0])).save(&secret).unwrap();
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="10" fill="blue"/><text x="1" y="9">A</text><image href="{}" x="10" width="10" height="10"/></svg>"#, secret.display());
        let image = try_it(&svg).unwrap();
        assert_eq!((image.size, image.source_size), ([40, 20], egui::vec2(20.0, 10.0)));
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(0, 0, 255));
        // Other files are not shown.
        assert_eq!(image.pixels[30], egui::Color32::TRANSPARENT);
        assert!(try_it("<svg").is_err());
        assert!(try_it(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{}", "<g>".repeat(50_000))).is_err());
    }
}
