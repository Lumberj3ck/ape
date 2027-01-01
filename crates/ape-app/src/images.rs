//! Pictures from the vault and the web, and diagrams, made in the background.

use crate::theme::Look;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use resvg::{tiny_skia, usvg};
use std::{io, thread};

/// How long a picture is kept after it was last shown.
const KEEP: Duration = Duration::from_secs(60);
/// The same for those from the web, which would have to be loaded again.
const KEEP_LONGER: Duration = Duration::from_secs(1800);
/// The largest file that is loaded from the web, in bytes.
const LARGEST: u64 = 25 << 20;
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
    keep: Duration,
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
        let file = path.to_owned();
        self.make(ctx, path, version, KEEP, move || read(&file).map_err(|e| e.to_string()))
    }

    pub fn web(&mut self, ctx: &egui::Context, url: &str) -> &Picture {
        let address = url.to_owned();
        self.make(ctx, Path::new(url), 0, KEEP_LONGER, move || {
            let bytes = ape_sync::fetch(&address, LARGEST)?;
            decode(&bytes, false).map_err(|e| e.to_string())
        })
    }

    /// A Mermaid diagram.
    pub fn diagram(&mut self, ctx: &egui::Context, source: &str, look: &Look) -> &Picture {
        let mut hasher = DefaultHasher::new();
        (source, look.colors.panel, look.colors.accent).hash(&mut hasher);
        let (source, look) = (source.to_owned(), *look);
        self.make(ctx, Path::new(&format!("mermaid:{:x}", hasher.finish())), 0, KEEP, move || {
            let svg = mermaid_rs_renderer::render_strict(&source, options(&look)).map_err(|e| e.to_string())?;
            draw(svg.as_bytes()).map_err(|e| e.to_string())
        })
    }

    /// Whether something is still being made.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub fn busy(&self) -> bool {
        self.known.values().any(|k| matches!(k.picture, Picture::Loading))
    }

    fn make(&mut self, ctx: &egui::Context, path: &Path, version: i64, keep: Duration, make: impl FnOnce() -> Result<ColorImage, String> + Send + 'static) -> &Picture {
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
            self.known.retain(|_, k| now - k.shown < k.keep);
            self.known.insert(path.to_owned(), Known { version, keep, picture: Picture::Loading, shown: now });
            let (path, sender, ctx) = (path.to_owned(), self.sender.clone(), ctx.clone());
            thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|_| Err("it could not be drawn".into()));
                let _ = sender.send((path, result));
                ctx.request_repaint();
            });
        }
        let known = self.known.get_mut(path).unwrap();
        known.shown = now;
        &known.picture
    }
}

/// How diagrams look.
fn options(look: &Look) -> mermaid_rs_renderer::RenderOptions {
    let c = &look.colors;
    let dark = c.panel.r() < 128;
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let mut theme = if dark { mermaid_rs_renderer::Theme::dark() } else { mermaid_rs_renderer::Theme::modern() };
    theme.font_family = "Inter, sans-serif".into();
    theme.font_size = 14.0;
    theme.background = hex(c.panel);
    theme.edge_label_background = hex(c.panel);
    for (own, color) in [
        (&mut theme.primary_color, c.code), (&mut theme.primary_text_color, c.text), (&mut theme.primary_border_color, c.accent), (&mut theme.line_color, c.muted),
        (&mut theme.secondary_color, c.active), (&mut theme.tertiary_color, c.side), (&mut theme.cluster_background, c.side), (&mut theme.cluster_border, c.line),
        (&mut theme.text_color, c.text), (&mut theme.sequence_actor_fill, c.code), (&mut theme.sequence_actor_border, c.accent), (&mut theme.sequence_actor_line, c.dim),
        (&mut theme.sequence_note_fill, c.active), (&mut theme.sequence_note_border, c.dim), (&mut theme.sequence_activation_fill, c.active), (&mut theme.sequence_activation_border, c.dim),
        (&mut theme.pie_title_text_color, c.bright), (&mut theme.pie_legend_text_color, c.text), (&mut theme.pie_stroke_color, c.panel), (&mut theme.pie_outer_stroke_color, c.line),
    ] {
        *own = hex(color);
    }
    mermaid_rs_renderer::RenderOptions { theme, ..Default::default() }
}

/// Reads an SVG picture. Files that it refers to are not read, since they could be anywhere.
fn tree(svg: &[u8]) -> io::Result<usvg::Tree> {
    // Finding all fonts takes long, so it is done once, and only for pictures with text.
    static FONTS: std::sync::LazyLock<usvg::FontdbResolver> = std::sync::LazyLock::new(|| {
        usvg::FontdbResolver::new(|| {
            let mut all = usvg::fontdb::Database::new();
            all.load_system_fonts();
            if cfg!(target_os = "android") {
                all.load_fonts_dir("/system/fonts");
            }
            all.load_font_data(crate::theme::INTER.to_vec());
            all.load_font_data(crate::theme::INTER_BOLD.to_vec());
            all.set_sans_serif_family("Inter");
            all
        })
    });
    let image_href = usvg::ImageHrefResolver { resolve_string: Box::new(|_, _, _| None), ..Default::default() };
    let options = usvg::Options { max_depth: 200, ..Default::default() };
    usvg::Tree::from_data(svg, &options, &usvg::Resolvers { image_href, font: &*FONTS }).map_err(io::Error::other)
}

fn image(pixels: &tiny_skia::Pixmap) -> ColorImage {
    ColorImage::from_rgba_premultiplied([pixels.width() as usize, pixels.height() as usize], pixels.data())
}

fn draw(svg: &[u8]) -> io::Result<ColorImage> {
    let tree = tree(svg)?;
    let size = tree.size();
    // Sharp on dense screens, too.
    let scale = (MAX_SIDE as f32 / size.width().max(size.height())).min(2.0);
    let side = |n: f32| (n * scale).round().clamp(1.0, MAX_SIDE as f32) as u32;
    let mut pixels = tiny_skia::Pixmap::new(side(size.width()), side(size.height())).ok_or(io::ErrorKind::InvalidData)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
    let mut image = image(&pixels);
    image.source_size = egui::vec2(size.width(), size.height());
    Ok(image)
}

/// Draws an SVG picture as it is, moved down by a part of a pixel, on a surface of a given size.
pub fn render(svg: &[u8], size: [f32; 2], down: f32) -> io::Result<ColorImage> {
    let tree = tree(svg)?;
    let side = |n: f32| n.clamp(1.0, MAX_SIDE as f32 * 2.0) as u32;
    let mut pixels = tiny_skia::Pixmap::new(side(size[0]), side(size[1])).ok_or(io::ErrorKind::InvalidData)?;
    // Formulas are measured in points, of which there are three for four pixels.
    resvg::render(&tree, tiny_skia::Transform::from_scale(0.75, 0.75).post_translate(0.0, down), &mut pixels.as_mut());
    Ok(image(&pixels))
}

fn read(path: &Path) -> io::Result<ColorImage> {
    decode(&std::fs::read(path)?, path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")))
}

fn decode(bytes: &[u8], svg: bool) -> io::Result<ColorImage> {
    // The web does not say what a file is by its name.
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(600)]);
    if svg || start.contains("<svg") {
        return draw(bytes);
    }
    let image = image::ImageReader::new(io::Cursor::new(bytes)).with_guessed_format()?.decode().map_err(io::Error::other)?;
    let full = egui::vec2(image.width() as f32, image.height() as f32);
    let image = if image.width().max(image.height()) > MAX_SIDE { image.thumbnail(MAX_SIDE, MAX_SIDE) } else { image };
    let image = image.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], &image).with_source_size(full))
}

/// Notices when something else than text is pasted, which the toolkit says nothing about.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Default)]
pub struct Pasted {
    /// Whether the last V was typed, or pasted as text.
    told: bool,
    /// When the key that pastes together with it was held last.
    held: Option<f64>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Pasted {
    /// Returns the picture that was pasted in this frame, as a PNG file.
    pub fn picture(&mut self, ctx: &egui::Context) -> Option<Vec<u8>> {
        if !self.wanted(ctx) {
            return None;
        }
        let picture = arboard::Clipboard::new().ok()?.get_image().ok()?;
        let picture = image::RgbaImage::from_raw(picture.width as u32, picture.height as u32, picture.bytes.into_owned())?;
        let mut file = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut file, image::ImageFormat::Png).ok()?;
        Some(file.into_inner())
    }

    /// Letting go of a V that nothing was said about when it was pressed.
    fn wanted(&mut self, ctx: &egui::Context) -> bool {
        ctx.input(|i| {
            if i.modifiers.command {
                self.held = Some(i.time);
            }
            let mut wanted = false;
            for event in &i.events {
                match event {
                    egui::Event::Paste(_) | egui::Event::Key { key: egui::Key::V, pressed: true, .. } => self.told = true,
                    egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. } => {
                        // The other key can be gone before or after it, even in the same frame.
                        let held = modifiers.command || self.held.is_some_and(|t| i.time - t < 2.0);
                        wanted = !std::mem::take(&mut self.told) && held;
                    }
                    _ => {}
                }
            }
            wanted
        })
    }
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
        let look = Look { colors: crate::theme::DARK.colors, size: 15.0, width: 700.0, live: true, title: true, web: false, strict: false, font: Default::default() };
        let svg = mermaid_rs_renderer::render_strict("flowchart TD\n A[Start] --> B{Is it?}", options(&look)).unwrap();
        assert!(draw(svg.as_bytes()).unwrap().size[1] > 100);
        assert!(try_it(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{}", "<g>".repeat(50_000))).is_err());
    }
}
