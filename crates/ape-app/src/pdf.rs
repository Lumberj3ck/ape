//! Makes PDF files of notes. The reading view draws the note as on a screen, and what it draws is
//! written to pages, with letters as text.

use crate::addons::Addons;
use crate::kit::Links;
use crate::reader::{self, Env, Memory};
use crate::settings::{self, Settings};
use crate::theme::{self, Look};
use eframe::egui::epaint::{ClippedShape, ImageData, TextShape, TextureId};
use eframe::egui::{self, Color32, ColorImage, FontDefinitions, FontFamily, Pos2, Rect, Shape, pos2, vec2};
use krilla::action::LinkAction;
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{self, PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, FillRule, Stroke};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ape_core::{Block, Index, Inline, document_with};

/// A4, in points.
const PAGE: (f32, f32) = (595.28, 841.89);
const MARGIN: f32 = 56.0;
/// Text that suits a screen is too large for paper.
const SCALE: f32 = 0.71;
/// The size of the page inside its margins, as it is drawn.
const INSIDE: (f32, f32) = ((PAGE.0 - 2.0 * MARGIN) / SCALE, (PAGE.1 - 2.0 * MARGIN) / SCALE);
/// How much is drawn at once. Places far from the start would not be exact.
const PART: f32 = 12_000.0;
/// How sharp formulas are.
const DOTS: f32 = 4.0;
/// How long pictures from the web can take.
const PATIENCE: Duration = Duration::from_secs(40);

pub struct Job {
    pub note: String,
    pub text: String,
    pub root: PathBuf,
    pub index: Arc<Index>,
    pub settings: Settings,
    /// Add-ons that are on, and what they may do.
    pub addons: BTreeMap<String, Vec<String>>,
}

/// Something drawn, with how far down it starts.
struct Part {
    top: f32,
    shapes: Vec<ClippedShape>,
}

struct Heading {
    level: u8,
    text: String,
    at: f32,
}

#[derive(Default)]
struct Drawn {
    parts: Vec<Part>,
    /// What should not be cut in two, from where to where.
    solid: Vec<(f32, f32)>,
    headings: Vec<Heading>,
    links: Links,
    images: HashMap<TextureId, Image>,
    end: f32,
}

pub fn make(job: &Job) -> Result<Vec<u8>, String> {
    let drawn = draw(job);
    let pages = pages(drawn.end, &drawn.solid);
    let mut fonts = Fonts { all: theme::fonts(), known: HashMap::new(), faces: HashMap::new() };
    let mut document = krilla::Document::new();
    document.set_metadata(Metadata::new().title(name(&job.note).to_owned()).creator("Ape".to_owned()));
    let place = |at: Pos2, top: f32| pos2(MARGIN + at.x * SCALE, MARGIN + (at.y - top) * SCALE);
    for &(top, end) in &pages {
        let mut page = document.start_page_with(PageSettings::from_wh(PAGE.0, PAGE.1).ok_or("The size of the page is wrong")?);
        for (rect, url) in drawn.links.iter().filter(|(r, _)| (top..end).contains(&r.center().y)) {
            let (a, b) = (place(rect.min, top), place(rect.max, top));
            if let Some(area) = geom::Rect::from_ltrb(a.x, a.y, b.x, b.y) {
                let target = Target::Action(LinkAction::new(url.clone()).into());
                page.add_annotation(Annotation::new_link(LinkAnnotation::new(area, target), None));
            }
        }
        let mut surface = page.surface();
        surface.push_transform(&Transform::from_row(SCALE, 0.0, 0.0, SCALE, MARGIN, MARGIN));
        for part in &drawn.parts {
            // From where the page starts in this part.
            let (from, to) = (top - part.top, end - part.top);
            surface.push_transform(&Transform::from_translate(0.0, -from));
            let mut paper = Paper { surface: &mut surface, fonts: &mut fonts, images: &drawn.images, from, to };
            for s in &part.shapes {
                paper.clipped(s);
            }
            surface.pop();
        }
        surface.pop();
        surface.finish();
        page.finish();
    }
    document.set_outline(outline(&drawn.headings, |at| {
        let page = pages.iter().rposition(|p| p.0 <= at + 0.5).unwrap_or(0);
        let at = place(pos2(0.0, at), pages[page].0);
        XyzDestination::new(page, Point::from_xy(at.x, at.y))
    }));
    document.finish().map_err(|e| format!("{e:?}"))
}

fn name(note: &str) -> &str {
    let file = note.rsplit('/').next().unwrap_or(note);
    file.strip_suffix(".md").unwrap_or(file)
}

fn plain(text: &[Inline]) -> String {
    text.iter().filter_map(|t| if let Inline::Text { text, .. } = t { Some(text.as_str()) } else { None }).collect()
}

/// Draws a note below each other, as long as it is.
fn draw(job: &Job) -> Drawn {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    // Paper is white, whatever the window looks like.
    let settings = Settings { theme: settings::Theme::Light, light: theme::LIGHT.id.into(), text_size: 15.5, ..job.settings.clone() };
    theme::paint(&ctx, &settings);
    theme::apply(&ctx, settings.theme);
    let paper = egui::Id::new("paper");
    ctx.data_mut(|d| d.insert_temp(paper, Links::new()));
    let mut blocks = reader::joined(document_with(&job.text, settings.vault.strict));
    blocks.retain(|b| !matches!(b, Block::Properties(_)));
    let name = name(&job.note);
    if settings.title() && !matches!(blocks.first(), Some(Block::Heading { level: 1, text, .. }) if plain(text).trim().to_lowercase() == name.trim().to_lowercase()) {
        let text = Inline::Text { text: name.to_owned(), look: Default::default(), link: None };
        blocks.insert(0, Block::Heading { level: 1, text: vec![text], offset: 0 });
    }
    let mut addons = Addons::find(&job.root, &job.addons);
    let mut memory = Memory::default();
    let from = job.index.find(&job.note);
    let mut drawn = Drawn::default();
    let (mut first, mut time) = (0, 0.0);
    let started = Instant::now();
    while first < blocks.len() {
        // How many fit is known after drawing them.
        let mut last = blocks.len().min(first + 200);
        let mut calm = 0;
        loop {
            time += 0.05;
            let mut raw = egui::RawInput { time: Some(time), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(INSIDE.0, PART * 100.0))), max_texture_side: Some(8192), ..Default::default() };
            raw.viewports.entry(raw.viewport_id).or_default().native_pixels_per_point = Some(DOTS);
            let mut places = Vec::new();
            let mut output = ctx.run_ui(raw, |ui| {
                // The last pass counts.
                ctx.data_mut(|d| d.insert_temp(paper, Links::new()));
                let look = Look { width: f32::INFINITY, live: true, ..Look::new(&ctx, &settings) };
                let mut env = Env { addons: &mut addons, root: &job.root, index: &job.index, look: &look, vault: &settings.vault };
                places = reader::page(ui, &blocks, first..last, &mut env, &mut memory, from);
            });
            for (id, delta) in std::mem::take(&mut output.textures_delta.set) {
                // The first one has the letters.
                if id != TextureId::default() && delta.pos.is_none() {
                    let ImageData::Color(image) = &delta.image;
                    drawn.images.insert(id, picture(image));
                }
            }
            if let Some(n) = places.iter().position(|r| r.bottom() > PART).filter(|n| n + 1 < places.len()) {
                last = first + n + 1;
                continue;
            }
            // Pictures and searches come later, and some sizes are only known in the next frame.
            let waiting = memory.busy() || ctx.has_requested_repaint();
            calm = if waiting { 0 } else { calm + 1 };
            if calm < 2 && started.elapsed() < PATIENCE {
                if waiting {
                    std::thread::sleep(Duration::from_millis(10));
                }
                continue;
            }
            let top = drawn.end;
            for (block, place) in blocks[first..last].iter().zip(&places) {
                if let Block::Heading { level, text, .. } = block {
                    drawn.solid.push((top + place.top(), top + place.bottom() + 40.0));
                    let text = plain(text);
                    // Without the space above it.
                    drawn.headings.push(Heading { level: *level, text, at: top + place.bottom() - Look::new(&ctx, &settings).heading(*level) * theme::LINE });
                }
            }
            for s in &output.shapes {
                solid(&s.shape, top, &mut drawn.solid);
            }
            let links = ctx.data(|d| d.get_temp::<Links>(paper)).unwrap_or_default();
            drawn.links.extend(links.into_iter().map(|(r, url)| (r.translate(vec2(0.0, top)), url)));
            drawn.end = top + places.last().map_or(0.0, |r| r.bottom());
            drawn.parts.push(Part { top, shapes: output.shapes });
            break;
        }
        first = last;
    }
    drawn
}

/// Finds lines of text and pictures.
fn solid(shape: &Shape, top: f32, found: &mut Vec<(f32, f32)>) {
    let mut add = |r: Rect| found.push((top + r.top(), top + r.bottom()));
    match shape {
        Shape::Vec(all) => all.iter().for_each(|s| solid(s, top, found)),
        Shape::Text(text) => text.galley.rows.iter().for_each(|r| add(r.rect().translate(text.pos.to_vec2()))),
        Shape::Rect(r) if r.brush.is_some() || r.rect.height() < INSIDE.1 * 0.25 => add(r.rect),
        // Boxes that are cut keep some of what is in them on both sides.
        Shape::Rect(r) if r.fill.a() > 0 || r.stroke.width > 0.0 => {
            add(r.rect.with_max_y(r.rect.top() + 30.0));
            add(r.rect.with_min_y(r.rect.bottom() - 30.0));
        }
        Shape::Mesh(m) if m.texture_id != TextureId::default() => add(m.calc_bounds()),
        Shape::Circle(c) => add(c.visual_bounding_rect()),
        _ => {}
    }
}

/// Where pages start and end, so that they do not cut through lines and pictures.
fn pages(end: f32, solid: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut pages = Vec::new();
    let mut top = 0.0;
    while end - top > INSIDE.1 {
        let most = top + INSIDE.1;
        let mut cut = most;
        while let Some(higher) = solid.iter().filter(|s| s.0 < cut - 0.1 && cut + 0.1 < s.1).map(|s| s.0).reduce(f32::min) {
            cut = higher;
        }
        // Something as high as a page has to be cut after all.
        if cut < top + INSIDE.1 * 0.25 {
            cut = most;
        }
        pages.push((top, cut));
        top = cut;
    }
    pages.push((top, end.max(top + 1.0)));
    pages
}

fn outline(headings: &[Heading], place: impl Fn(f32) -> XyzDestination) -> Outline {
    /// Takes the headings that belong below a level.
    fn below(level: u8, left: &mut &[Heading], place: &dyn Fn(f32) -> XyzDestination) -> Vec<OutlineNode> {
        let mut nodes = Vec::new();
        while let Some((first, rest)) = left.split_first().filter(|(h, _)| h.level > level) {
            *left = rest;
            let mut node = OutlineNode::new(first.text.clone(), place(first.at));
            below(first.level, left, place).into_iter().for_each(|n| node.push_child(n));
            nodes.push(node);
        }
        nodes
    }
    let mut outline = Outline::new();
    below(0, &mut &headings[..], &place).into_iter().for_each(|n| outline.push_child(n));
    outline
}

/// Photos become much smaller as JPEG, which would blur drawings.
fn picture(image: &ColorImage) -> Image {
    let [w, h] = image.size;
    let opaque = image.pixels.iter().all(|p| p.a() == 255);
    let step = (image.pixels.len() / 20_000).max(1);
    let colors: std::collections::HashSet<_> = image.pixels.iter().step_by(step).collect();
    if opaque && colors.len() > 2_000 {
        let rgb: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
        let mut jpeg = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90);
        if image::ImageEncoder::write_image(encoder, &rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).is_ok()
            && let Ok(made) = Image::from_jpeg(jpeg.into(), true)
        {
            return made;
        }
    }
    Image::from_rgba8(image.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect(), w as u32, h as u32)
}

/// A font, how much its letters are scaled, and how far they are moved down.
type Face = (Font, f32, f32);

struct Fonts {
    all: FontDefinitions,
    /// By the family and the letter.
    known: HashMap<(FontFamily, char), Option<(String, u32)>>,
    faces: HashMap<String, Option<Face>>,
}

impl Fonts {
    /// The first font of a family that has a letter, as the toolkit chooses it.
    fn find(&mut self, family: &FontFamily, c: char) -> Option<(String, u32)> {
        let all = &self.all;
        self.known.entry((family.clone(), c)).or_insert_with(|| {
            all.families.get(family)?.iter().find_map(|name| {
                let data = all.font_data.get(name)?;
                let glyph = ttf_parser::Face::parse(&data.font, data.index).ok()?.glyph_index(c)?;
                Some((name.clone(), u32::from(glyph.0)))
            })
        }).clone()
    }

    /// How wide a letter is on its own, for letters of size 1.
    fn wide(&self, name: &str, glyph: u32) -> f32 {
        let face = self.all.font_data.get(name).and_then(|data| ttf_parser::Face::parse(&data.font, data.index).ok());
        face.map_or(0.0, |f| f32::from(f.glyph_hor_advance(ttf_parser::GlyphId(glyph as u16)).unwrap_or(0)) / f32::from(f.units_per_em()))
    }

    fn face(&mut self, name: &str) -> Option<Face> {
        let all = &self.all;
        self.faces.entry(name.to_owned()).or_insert_with(|| {
            let data = all.font_data.get(name)?;
            Some((Font::new(data.font.to_vec().into(), data.index)?, data.tweak.scale, data.tweak.y_offset_factor))
        }).clone()
    }
}

fn fill(color: Color32) -> Fill {
    let (rgb, opacity) = split(color);
    Fill { paint: rgb.into(), opacity, rule: FillRule::NonZero }
}

fn stroke(width: f32, color: Color32) -> Stroke {
    let (rgb, opacity) = split(color);
    Stroke { paint: rgb.into(), width, opacity, ..Default::default() }
}

fn split(color: Color32) -> (rgb::Color, NormalizedF32) {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    (rgb::Color::new(r, g, b), NormalizedF32::new(f32::from(a) / 255.0).unwrap_or(NormalizedF32::ONE))
}

fn path(points: &[Pos2], closed: bool) -> Option<geom::Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.x, first.y);
    rest.iter().for_each(|p| path.line_to(p.x, p.y));
    if closed {
        path.close();
    }
    path.finish()
}

/// A rectangle with round corners: those at the top left, top right, bottom right and bottom left.
fn round(r: Rect, corners: [f32; 4]) -> Option<geom::Path> {
    /// How far the handles of a curve are from its ends, for a quarter of a circle.
    const BEND: f32 = 0.5523;
    let [nw, ne, se, sw] = corners.map(|c| c.clamp(0.0, r.width().min(r.height()) / 2.0));
    let mut p = PathBuilder::new();
    p.move_to(r.left() + nw, r.top());
    for (corner, size, along, next) in [(r.right_top(), ne, vec2(1.0, 0.0), vec2(0.0, 1.0)), (r.right_bottom(), se, vec2(0.0, 1.0), vec2(-1.0, 0.0)), (r.left_bottom(), sw, vec2(-1.0, 0.0), vec2(0.0, -1.0)), (r.left_top(), nw, vec2(0.0, -1.0), vec2(1.0, 0.0))] {
        let (from, to) = (corner - along * size, corner + next * size);
        p.line_to(from.x, from.y);
        if size > 0.0 {
            let (a, b) = (from + along * size * BEND, to - next * size * BEND);
            p.cubic_to(a.x, a.y, b.x, b.y, to.x, to.y);
        }
    }
    p.close();
    p.finish()
}

/// Draws on the part of a page that is between two heights.
struct Paper<'a, 'b> {
    surface: &'a mut Surface<'b>,
    fonts: &'a mut Fonts,
    images: &'a HashMap<TextureId, Image>,
    from: f32,
    to: f32,
}

impl Paper<'_, '_> {
    fn clipped(&mut self, s: &ClippedShape) {
        let area = s.shape.visual_bounding_rect();
        // What only touches the edge would be a thin line there.
        if !area.is_finite() || area.bottom() < self.from + 0.2 || area.top() > self.to - 0.2 {
            return;
        }
        let seen = Rect::from_x_y_ranges(-MARGIN..=INSIDE.0 + MARGIN, self.from..=self.to).intersect(s.clip_rect);
        // Letters can reach out of their lines a little, which do not cross the edge.
        let whole = seen.expand(0.5).contains_rect(area);
        if !whole && !matches!(s.shape, Shape::Text(_)) || !s.clip_rect.expand(0.5).contains_rect(area) {
            let Some(clip) = round(seen, [0.0; 4]).filter(|_| seen.is_positive()) else { return };
            self.surface.push_clip_path(&clip, &FillRule::NonZero);
            self.shape(&s.shape);
            self.surface.pop();
        } else {
            self.shape(&s.shape);
        }
    }

    fn path(&mut self, path: Option<geom::Path>, inside: Color32, width: f32, line: Color32) {
        let Some(path) = path else { return };
        let (inside, line) = ((inside.a() > 0).then(|| fill(inside)), (width > 0.0 && line.a() > 0).then(|| stroke(width, line)));
        if inside.is_some() || line.is_some() {
            self.surface.set_fill(inside);
            self.surface.set_stroke(line);
            self.surface.draw_path(&path);
        }
    }

    fn shape(&mut self, shape: &Shape) {
        match shape {
            Shape::Vec(all) => {
                for s in all {
                    let area = s.visual_bounding_rect();
                    if area.bottom() >= self.from && area.top() <= self.to {
                        self.shape(s);
                    }
                }
            }
            Shape::LineSegment { points, stroke } => self.path(path(points, false), Color32::TRANSPARENT, stroke.width, stroke.color),
            Shape::Path(p) => {
                let egui::epaint::ColorMode::Solid(color) = p.stroke.color else { return };
                self.path(path(&p.points, p.closed), p.fill, p.stroke.width, color);
            }
            Shape::Circle(c) => self.path(round(Rect::from_center_size(c.center, vec2(c.radius, c.radius) * 2.0), [c.radius; 4]), c.fill, c.stroke.width, c.stroke.color),
            Shape::Ellipse(e) => {
                let points: Vec<_> = (0..48).map(|i| std::f32::consts::TAU * i as f32 / 48.0).map(|a| e.center + vec2(e.radius.x * a.cos(), e.radius.y * a.sin())).collect();
                self.path(path(&points, true), e.fill, e.stroke.width, e.stroke.color);
            }
            Shape::QuadraticBezier(b) => {
                let egui::epaint::ColorMode::Solid(color) = b.stroke.color else { return };
                self.path(path(&b.flatten(None), b.closed), b.fill, b.stroke.width, color);
            }
            Shape::CubicBezier(b) => {
                let egui::epaint::ColorMode::Solid(color) = b.stroke.color else { return };
                self.path(path(&b.flatten(None), b.closed), b.fill, b.stroke.width, color);
            }
            Shape::Rect(r) => {
                let k = r.corner_radius;
                let corners = [k.nw, k.ne, k.se, k.sw].map(f32::from);
                if let Some(image) = r.brush.as_ref().and_then(|b| self.images.get(&b.fill_texture_id)).cloned() {
                    if let Some(clip) = round(r.rect, corners) {
                        self.surface.push_clip_path(&clip, &FillRule::NonZero);
                        self.image(image, r.rect);
                        self.surface.pop();
                    }
                    return;
                }
                self.path(round(r.rect, corners), r.fill, 0.0, Color32::TRANSPARENT);
                if r.stroke.width > 0.0 {
                    let out = r.stroke.width * match r.stroke_kind {
                        egui::StrokeKind::Inside => -0.5,
                        egui::StrokeKind::Middle => 0.0,
                        egui::StrokeKind::Outside => 0.5,
                    };
                    self.path(round(r.rect.expand(out), corners.map(|c| if c > 0.0 { (c + out).max(0.0) } else { 0.0 })), Color32::TRANSPARENT, r.stroke.width, r.stroke.color);
                }
            }
            Shape::Mesh(m) => {
                if let Some(image) = self.images.get(&m.texture_id).cloned() {
                    self.image(image, m.calc_bounds());
                    return;
                }
                for t in m.indices.chunks_exact(3) {
                    let v = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
                    self.path(path(&v.map(|v| v.pos), true), v[0].color, 0.0, Color32::TRANSPARENT);
                }
            }
            Shape::Text(t) => self.text(t),
            Shape::Noop | Shape::Callback(_) => {}
        }
    }

    fn image(&mut self, image: Image, area: Rect) {
        if let Some(size) = Size::from_wh(area.width(), area.height()) {
            self.surface.push_transform(&Transform::from_translate(area.left(), area.top()));
            self.surface.draw_image(image, size);
            self.surface.pop();
        }
    }

    fn text(&mut self, t: &TextShape) {
        let sections = &t.galley.job.sections;
        let own = |color: Color32| if color == Color32::PLACEHOLDER { t.fallback_color } else { color }.gamma_multiply(t.opacity_factor);
        let (mut byte, mut section) = (0, 0);
        for row in &t.galley.rows {
            let middle = t.pos.y + row.rect().center().y;
            let seen = (self.from..self.to).contains(&middle);
            let origin = t.pos + row.pos.to_vec2();
            // Letters that look the same are written together.
            let mut run: Option<(usize, String, Run)> = None;
            for (n, g) in row.glyphs.iter().enumerate() {
                while sections.get(section).is_some_and(|s| s.byte_range.end.0 <= byte) {
                    section += 1;
                }
                byte += g.chr.len_utf8();
                let Some(format) = sections.get(section).map(|s| &s.format).filter(|_| seen) else { continue };
                let color = t.override_text_color.unwrap_or(own(format.color));
                let at = origin + g.pos.to_vec2();
                for (line, y) in [(format.strikethrough, at.y - format.font_id.size * 0.28), (format.underline, at.y + format.font_id.size * 0.12)] {
                    if line.width > 0.0 {
                        self.path(path(&[pos2(at.x, y), pos2(at.x + g.advance_width, y)], false), Color32::TRANSPARENT, line.width, own(line.color));
                    }
                }
                let found = if color.a() == 0 || format.font_id.size < 1.0 { None } else { self.fonts.find(&format.font_id.family, g.chr) };
                let Some((name, glyph)) = found else {
                    self.write(run.take());
                    continue;
                };
                if run.as_ref().is_none_or(|(s, old, r)| *s != section || *old != name || r.start.y != at.y) {
                    self.write(run.take());
                    let new = Run { start: at, size: format.font_id.size, color, slanted: format.italics, text: String::new(), glyphs: Vec::new() };
                    run = Some((section, name, new));
                }
                let (_, _, r) = run.as_mut().unwrap();
                let from = r.text.len();
                r.text.push(g.chr);
                let next = row.glyphs.get(n + 1).map_or(g.pos.x + g.advance_width, |next| next.pos.x);
                r.glyphs.push((glyph, from..r.text.len(), next - g.pos.x, g.advance_width == 0.0));
            }
            self.write(run);
            byte += usize::from(row.ends_with_newline);
        }
    }

    fn write(&mut self, run: Option<(usize, String, Run)>) {
        let Some((_, name, mut run)) = run else { return };
        let Some((font, scale, down)) = self.fonts.face(&name) else { return };
        let size = run.size * scale;
        // Joined letters, as in "fi", are one wide letter and others without a width. They are
        // written on their own, in the same space.
        let mut first = 0;
        while first < run.glyphs.len() {
            let more = run.glyphs[first + 1..].iter().take_while(|g| g.3).count();
            let joined = &mut run.glyphs[first..=first + more];
            if more > 0 {
                let own: Vec<f32> = joined.iter().map(|g| self.fonts.wide(&name, g.0)).collect();
                let (space, all) = (joined.iter().map(|g| g.2).sum::<f32>(), own.iter().sum::<f32>());
                if all > 0.0 {
                    joined.iter_mut().zip(own).for_each(|(g, w)| g.2 = space * w / all);
                }
            }
            first += more + 1;
        }
        let glyphs: Vec<_> = run.glyphs.into_iter().map(|(id, range, wide, _)| KrillaGlyph::new(GlyphId::new(id), wide / size, 0.0, 0.0, 0.0, range, None)).collect();
        let at = pos2(run.start.x, run.start.y + size * down);
        self.surface.set_stroke(None);
        self.surface.set_fill(Some(fill(run.color)));
        if run.slanted {
            // Around the line that the letters stand on.
            self.surface.push_transform(&Transform::from_row(1.0, 0.0, -0.2, 1.0, 0.2 * at.y, 0.0));
        }
        self.surface.draw_glyphs(Point::from_xy(at.x, at.y), &glyphs, font, &run.text, size, false);
        if run.slanted {
            self.surface.pop();
        }
    }
}

struct Run {
    start: Pos2,
    size: f32,
    color: Color32,
    slanted: bool,
    text: String,
    /// Glyphs, where they are in the text, how far the next one is, and whether it has no width.
    glyphs: Vec<(u32, std::ops::Range<usize>, f32, bool)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_do_not_cut_lines() {
        let h = INSIDE.1;
        assert_eq!(pages(h - 1.0, &[]).len(), 1);
        assert_eq!(pages(0.0, &[]), [(0.0, 1.0)]);
        // A line, and a heading that stays with it.
        let all = pages(h * 1.5, &[(h - 60.0, h - 5.0), (h - 10.0, h + 10.0)]);
        assert_eq!(all, [(0.0, h - 60.0), (h - 60.0, h * 1.5)]);
        // Higher than a page.
        assert_eq!(pages(h * 3.0, &[(10.0, h * 2.5)])[0], (0.0, h));
    }

    /// Writes to the folder in `APE_PDF`, if there is one, to look at it.
    #[test]
    fn everything_in_a_note_is_written() {
        let d = tempfile::tempdir().unwrap();
        let mut photo = image::RgbImage::new(900, 600);
        photo.enumerate_pixels_mut().for_each(|(x, y, p)| *p = image::Rgb([(x * 255 / 900) as u8, (y * 255 / 600) as u8, ((x * y) % 251) as u8]));
        photo.save(d.path().join("photo.png")).unwrap();
        std::fs::write(d.path().join("Other.md"), "# Other\n\nAn embedded sentence.\n").unwrap();
        let long = "A sentence that is repeated to fill the page with ordinary text, as notes do. ".repeat(9);
        let mut text = String::from("---\ntags: [hidden]\n---\n# Everything\n\nText with **strong**, *slanted*, ~~gone~~, ==marked==, `code`, a [web page](https://example.com/page), [[Other]] and #tag. Formula $a^2 + b^2 = c^2$ in a line.\n\n## Кириллица и ёлка\n\nСъешь ещё этих мягких французских булок, да выпей чаю. Größe, naïve, łódź.\n\n$$\\int_0^\\infty e^{-x^2} dx = \\frac{\\sqrt{\\pi}}{2}$$\n\n| Name | Amount | Note |\n| --- | ---: | :---: |\n| Apples | 12 | fresh |\n| Pears | 7 | from the garden |\n\n- [ ] Open\n- [x] Done\n  - Below\n\n1. One\n2. Two\n\n> A quotation\n\n> [!warning]- A folded callout\n> With its contents.\n\n![[photo.png|300]]\n\n![[Other]]\n\n```rust\nfn main() {\n    println!(\"a rather long line of code that has to be wrapped because paper cannot be scrolled to the side: {}\", 42);\n}\n```\n\n```mermaid\ngraph LR\n  A[Start] --> B{Choice}\n  B --> C[End]\n```\n\n");
        for n in 1..=8 {
            text += &format!("## Chapter {n}\n\n{long}\n\n### Part of chapter {n}\n\n{long}\n\n");
        }
        text += "The very last words.\n";
        std::fs::write(d.path().join("Everything.md"), &text).unwrap();
        let index = Arc::new(Index::scan(d.path(), None).unwrap());
        let job = Job { note: "Everything.md".into(), text, root: d.path().into(), index, settings: Settings::default(), addons: BTreeMap::new() };
        let made = make(&job).unwrap();
        assert!(made.starts_with(b"%PDF") && made.len() < 3_000_000, "{}", made.len());
        if let Ok(to) = std::env::var("APE_PDF") {
            std::fs::write(PathBuf::from(to).join("everything.pdf"), made).unwrap();
        }
    }
}
